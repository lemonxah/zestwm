use crate::{Changes, Description, PATH};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use zbus::Connection;
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::message::Header;
use zbus::names::OwnedUniqueName;
use zbus::object_server::SignalEmitter;

pub type Answer = Box<dyn FnOnce() -> Result<Value, String> + Send>;

pub trait Provider: Send + 'static {
    fn describe(&mut self) -> Description;

    fn apply(&mut self, changes: Changes) -> Result<(), String>;

    fn run(&mut self, id: &str) -> Result<(), String> {
        Err(format!("{id} is not known"))
    }

    fn ask(&mut self, question: Value) -> Result<Answer, String> {
        Err(format!("{question} is not known"))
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

#[derive(Clone)]
struct Use {
    started: Instant,
    last: Arc<AtomicU64>,
    callers: Arc<Mutex<HashSet<OwnedUniqueName>>>,
}

struct Settings {
    provider: Arc<Mutex<dyn Provider>>,
    used: Use,
}

impl Use {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            last: Arc::default(),
            callers: Arc::default(),
        }
    }

    fn touch(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        self.last.store(now, Ordering::Relaxed);
    }

    fn quiet(&self) -> Duration {
        let last = Duration::from_millis(self.last.load(Ordering::Relaxed));
        self.started.elapsed().saturating_sub(last)
    }

    async fn has_callers(&self, bus: &Connection) -> bool {
        let Ok(names) = DBusProxy::new(bus).await else {
            return false;
        };
        let mut callers = self.callers.lock().await;
        for caller in callers.clone() {
            let name = caller.clone().into_inner();
            if !names.name_has_owner(name.into()).await.unwrap_or(false) {
                callers.remove(&caller);
            }
        }
        !callers.is_empty()
    }
}

impl Settings {
    async fn with<T: Send + 'static>(
        &self,
        header: &Header<'_>,
        work: impl FnOnce(&mut dyn Provider) -> T + Send + 'static,
    ) -> zbus::fdo::Result<T> {
        self.used.touch();
        if let Some(caller) = header.sender() {
            let caller = caller.to_owned().into();
            self.used.callers.lock().await.insert(caller);
        }
        let mut provider = self.provider.clone().lock_owned().await;
        let done = tokio::task::spawn_blocking(move || work(&mut *provider)).await;
        self.used.touch();
        done.map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }
}

#[zbus::interface(name = "org.zest.Settings1")]
impl Settings {
    async fn describe(&self, #[zbus(header)] header: Header<'_>) -> zbus::fdo::Result<String> {
        let description = self.with(&header, |provider| provider.describe()).await?;
        serde_json::to_string(&description)
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }

    async fn apply(
        &self,
        changes: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let changes = serde_json::from_str(&changes)
            .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
        self.with(&header, move |provider| provider.apply(changes))
            .await?
            .map_err(zbus::fdo::Error::Failed)?;
        Ok(Self::changed(&emitter).await?)
    }

    async fn run(
        &self,
        id: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.with(&header, move |provider| provider.run(&id))
            .await?
            .map_err(zbus::fdo::Error::Failed)?;
        Ok(Self::changed(&emitter).await?)
    }

    async fn ask(
        &self,
        question: String,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<String> {
        let question = serde_json::from_str(&question)
            .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
        let answer = self
            .with(&header, move |provider| provider.ask(question))
            .await?
            .map_err(zbus::fdo::Error::Failed)?;
        let answer = tokio::task::spawn_blocking(answer).await;
        self.used.touch();
        let answer = answer.map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        let answer = answer.map_err(zbus::fdo::Error::Failed)?;
        Ok(answer.to_string())
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

pub async fn serve(bus: &Connection, name: &str, provider: impl Provider) -> zbus::Result<()> {
    let flags = RequestNameFlags::empty();
    serve_with(bus, name, provider, flags).await.map(|_| ())
}

async fn serve_with(
    bus: &Connection,
    name: &str,
    mut provider: impl Provider,
    flags: RequestNameFlags,
) -> zbus::Result<Use> {
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    provider.connect(Tell(tell));
    let own = bus.clone();
    tokio::spawn(async move {
        while told.recv().await.is_some() {
            let _ = tell_changed(&own).await;
        }
    });
    let used = Use::new();
    let settings = Settings {
        provider: Arc::new(Mutex::new(provider)),
        used: used.clone(),
    };
    bus.object_server().at(PATH, settings).await?;
    bus.request_name_with_flags(name.to_owned(), flags).await?;
    Ok(used)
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
    serve_on_until_idle(&bus, name, provider, idle).await
}

pub async fn serve_on_until_idle(
    bus: &Connection,
    name: &str,
    provider: impl Provider,
    idle: Duration,
) -> zbus::Result<()> {
    let used = serve_with(bus, name, provider, RequestNameFlags::default()).await?;
    loop {
        match idle.checked_sub(used.quiet()) {
            Some(left) if !left.is_zero() => tokio::time::sleep(left).await,
            _ if used.has_callers(bus).await => tokio::time::sleep(idle).await,
            _ => return Ok(()),
        }
    }
}
