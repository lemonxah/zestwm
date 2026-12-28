use crate::{Changes, Description, PATH};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use zbus::Connection;
use zbus::object_server::SignalEmitter;

pub trait Provider: Send + 'static {
    fn describe(&mut self) -> Description;

    fn apply(&mut self, changes: Changes) -> Result<(), String>;

    fn run(&mut self, id: &str) -> Result<(), String> {
        Err(format!("{id} is not known"))
    }

    fn connect(&mut self, _tell: Tell) {}
}

#[derive(Clone)]
pub struct Tell(tokio::sync::mpsc::UnboundedSender<()>);

impl Tell {
    pub fn tell(&self) {
        let _ = self.0.send(());
    }
}

struct Settings {
    provider: Arc<Mutex<dyn Provider>>,
    started: Instant,
    last: Arc<AtomicU64>,
}

impl Settings {
    fn touch(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        self.last.store(now, Ordering::Relaxed);
    }

    async fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut dyn Provider) -> T + Send + 'static,
    ) -> zbus::fdo::Result<T> {
        self.touch();
        let mut provider = self.provider.clone().lock_owned().await;
        let done = tokio::task::spawn_blocking(move || work(&mut *provider)).await;
        self.touch();
        done.map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }
}

#[zbus::interface(name = "org.zest.Settings1")]
impl Settings {
    async fn describe(&self) -> zbus::fdo::Result<String> {
        let description = self.with(|provider| provider.describe()).await?;
        serde_json::to_string(&description)
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }

    async fn apply(
        &self,
        changes: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let changes = serde_json::from_str(&changes)
            .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
        self.with(move |provider| provider.apply(changes))
            .await?
            .map_err(zbus::fdo::Error::Failed)?;
        Ok(Self::changed(&emitter).await?)
    }

    async fn run(
        &self,
        id: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.with(move |provider| provider.run(&id))
            .await?
            .map_err(zbus::fdo::Error::Failed)?;
        Ok(Self::changed(&emitter).await?)
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

pub async fn serve(bus: &Connection, name: &str, provider: impl Provider) -> zbus::Result<()> {
    serve_with(bus, name, provider).await.map(|_| ())
}

async fn serve_with(
    bus: &Connection,
    name: &str,
    mut provider: impl Provider,
) -> zbus::Result<(Instant, Arc<AtomicU64>)> {
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    provider.connect(Tell(tell));
    let own = bus.clone();
    tokio::spawn(async move {
        while told.recv().await.is_some() {
            let _ = tell_changed(&own).await;
        }
    });
    let (started, last) = (Instant::now(), Arc::new(AtomicU64::new(0)));
    let settings = Settings {
        provider: Arc::new(Mutex::new(provider)),
        started,
        last: last.clone(),
    };
    bus.object_server().at(PATH, settings).await?;
    bus.request_name(name.to_owned()).await?;
    Ok((started, last))
}

pub async fn tell_changed(bus: &Connection) -> zbus::Result<()> {
    Settings::changed(&SignalEmitter::new(bus, PATH)?).await
}

pub async fn serve_until_idle(
    name: &str,
    provider: impl Provider,
    idle: Duration,
) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let (started, last) = serve_with(&bus, name, provider).await?;
    loop {
        let quiet = started
            .elapsed()
            .saturating_sub(Duration::from_millis(last.load(Ordering::Relaxed)));
        match idle.checked_sub(quiet) {
            Some(left) if !left.is_zero() => tokio::time::sleep(left).await,
            _ => return Ok(()),
        }
    }
}
