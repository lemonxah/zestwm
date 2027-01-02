use crate::config::{self, Change, Config};
use crate::registered::{Asked, Offers, Registered, TABLE, Told, full_name, title_of};
use crate::settings::Message;
use futures_util::StreamExt;
use smithay::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::sync::mpsc::UnboundedReceiver;
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::object_server::SignalEmitter;
use zbus::{
    Connection, DeserializeDict, ObjectServer, OwnedObjectPath, OwnedVariant, Proxy, SerializeDict,
    Type, Variant,
};

const NAME: &str = "org.freedesktop.impl.portal.desktop.zestwm";
const PATH: &str = "/org/freedesktop/portal/desktop";
const FRONT: &str = "org.freedesktop.portal.Desktop";
const NOTES: &str = "org.freedesktop.Notifications";
const NOTES_PATH: &str = "/org/freedesktop/Notifications";
const DONE: u32 = 0;
const FAILED: u32 = 2;

type Options = HashMap<String, OwnedVariant>;

#[derive(DeserializeDict, Type)]
#[zbus(signature = "dict")]
struct Wanted {
    description: Option<String>,
    preferred_trigger: Option<String>,
}

#[derive(SerializeDict, Type)]
#[zbus(signature = "dict")]
struct Given {
    description: String,
    trigger_description: String,
}

#[derive(SerializeDict, Type, Default)]
#[zbus(signature = "dict")]
struct Answer {
    shortcuts: Option<Vec<(String, Given)>>,
}

#[derive(SerializeDict, Type)]
#[zbus(signature = "dict")]
struct Pass {
    activation_token: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Portal {
    pub registered: Registered,
    pub file: PathBuf,
    pub sender: Sender<Message>,
}

struct Open {
    handle: OwnedObjectPath,
    portal: Portal,
}

fn id_of(app: &str, asked: &Asked) -> String {
    format!("{TABLE}{}", full_name(app, &asked.id))
}

impl Portal {
    fn send(&self, message: Message) {
        let _ = self.sender.send(message);
    }

    fn given(&self, handle: &str) -> Vec<(String, Given)> {
        let sessions = self.registered.sessions();
        let own = sessions
            .into_iter()
            .filter(|session| session.handle == handle);
        own.flat_map(|session| {
            let app = session.app;
            session.asked.into_iter().map(move |asked| {
                let given = Given {
                    description: asked.label,
                    trigger_description: self.registered.keys_of(&app, &asked.id),
                };
                (asked.id, given)
            })
        })
        .collect()
    }

    fn config(&self) -> Result<Config, String> {
        Config::read(&config::written(&self.file).map_err(crate::text)?)
    }

    fn save(&self, changes: &[Change]) -> Result<(), String> {
        let before = config::written(&self.file).map_err(crate::text)?;
        let after = config::changed(&before, changes)?;
        if after != before {
            config::save(&self.file, &after).map_err(crate::text)?;
            self.send(Message::Reload);
        }
        Ok(())
    }

    fn forget_dropped(&self, handle: &str) {
        let dropped = self.registered.dropped(handle).into_iter();
        let changes: Vec<Change> = dropped
            .map(|name| (format!("{TABLE}{name}"), None))
            .collect();
        if let Err(error) = self.save(&changes) {
            eprintln!("zestwm: a shortcut that a program dropped is still saved: {error}");
        }
    }

    async fn ask(self, bus: Connection, app: String, offers: Offers) -> zbus::Result<()> {
        let notes = Proxy::new(&bus, NOTES, NOTES_PATH, NOTES).await?;
        let mut signals = notes.receive_all_signals().await?;
        let free = offers.free.iter();
        let declined = offers.declined.iter();
        let lines: Vec<String> = free
            .map(|(asked, keys)| format!("{keys}: {}", asked.label))
            .chain(declined.map(|(asked, why)| format!("{} gets no key: {why}", asked.label)))
            .collect();
        let title = format!("{} asks for global shortcuts", title_of(&app));
        let actions = [
            ("allow", "Allow"),
            ("choose", "Choose keys"),
            ("refuse", "Refuse"),
        ];
        let can_allow = !offers.free.is_empty();
        let actions: Vec<&str> = actions
            .into_iter()
            .filter(|(action, _)| can_allow || *action != "allow")
            .flat_map(|(action, label)| [action, label])
            .collect();
        let about: HashMap<&str, Variant<'_>> =
            HashMap::from([("desktop-entry", Variant::from(app.as_str()))]);
        let note = (
            "zestwm",
            0_u32,
            "preferences-desktop-keyboard-shortcuts",
            title,
            lines.join("\n"),
            &actions[..],
            about,
            0_i32,
        );
        let number: u32 = notes.call("Notify", &note).await?;
        while let Some(signal) = signals.next().await {
            let header = signal.header();
            let kind = header.member().map(|member| member.as_str().to_owned());
            match kind.as_deref() {
                Some("ActionInvoked") => {
                    let (which, action): (u32, String) = signal.body().deserialize()?;
                    if which == number {
                        self.answered(&app, &offers, &action);
                        return Ok(());
                    }
                }
                Some("NotificationClosed") => {
                    let (which, _): (u32, u32) = signal.body().deserialize()?;
                    if which == number {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn allowed(&self, app: &str, offers: &Offers) -> Vec<Change> {
        let free = offers.free.iter();
        free.filter(|(asked, _)| self.registered.is_offered(app, asked))
            .map(|(asked, keys)| (id_of(app, asked), Some(keys.into())))
            .collect()
    }

    fn refused(&self, app: &str, offers: &Offers) -> Result<Vec<Change>, String> {
        let config = self.config()?;
        let has_keys = |asked: &Asked| {
            let keys = config.app_shortcuts.get(&full_name(app, &asked.id));
            keys.is_some_and(|keys| !keys.is_empty())
        };
        let all = offers.free.iter().chain(&offers.declined);
        let refused = all
            .filter(|(asked, _)| self.registered.is_offered(app, asked) && !has_keys(asked))
            .map(|(asked, _)| (id_of(app, asked), Some("".into())));
        Ok(refused.collect())
    }

    fn answered(&self, app: &str, offers: &Offers, action: &str) {
        let saved = match action {
            "allow" => self.save(&self.allowed(app, offers)),
            "refuse" => self
                .refused(app, offers)
                .and_then(|refused| self.save(&refused)),
            "choose" => {
                self.send(Message::Show);
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = saved {
            eprintln!("zestwm: the shortcuts of {app} are not saved: {error}");
        }
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl Open {
    async fn close(&self, #[zbus(object_server)] server: &ObjectServer) -> zbus::fdo::Result<()> {
        self.portal.registered.close(self.handle.as_str());
        self.portal.send(Message::Registered);
        server.remove::<Self, _>(self.handle.as_ref()).await?;
        Ok(())
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl Portal {
    async fn create_session(
        &self,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        _options: Options,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<(u32, Answer)> {
        let open = Open {
            handle: session_handle.clone(),
            portal: self.clone(),
        };
        if server.at(session_handle.as_ref(), open).await?.is_some() {
            return Ok((FAILED, Answer::default()));
        }
        self.registered.open(session_handle.as_str(), &app_id);
        Ok((DONE, Answer::default()))
    }

    async fn bind_shortcuts(
        &self,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        shortcuts: Vec<(String, Wanted)>,
        _parent_window: String,
        _options: Options,
        #[zbus(connection)] bus: &Connection,
    ) -> (u32, Answer) {
        let handle = session_handle.as_str();
        let asked = shortcuts.into_iter().map(|(id, wanted)| Asked {
            label: wanted.description.unwrap_or_else(|| id.clone()),
            suggested: wanted.preferred_trigger.unwrap_or_default(),
            id,
        });
        if !self.registered.bind(handle, asked.collect()) {
            return (FAILED, Answer::default());
        }
        self.forget_dropped(handle);
        self.send(Message::Registered);
        let offers = self
            .config()
            .map(|config| self.registered.offers(handle, &config));
        let mut sessions = self.registered.sessions().into_iter();
        let own = sessions.find(|session| session.handle == handle);
        if let Some((offers, own)) = offers.ok().filter(|own| !own.is_empty()).zip(own) {
            let asking = self.clone().ask(bus.clone(), own.app, offers);
            tokio::spawn(async move {
                if let Err(error) = asking.await {
                    eprintln!("zestwm: nobody was asked about global shortcuts: {error}");
                }
            });
        }
        let shortcuts = Some(self.given(handle));
        (DONE, Answer { shortcuts })
    }

    fn list_shortcuts(
        &self,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
    ) -> (u32, Answer) {
        let shortcuts = Some(self.given(session_handle.as_str()));
        (DONE, Answer { shortcuts })
    }

    fn configure_shortcuts(
        &self,
        _session_handle: OwnedObjectPath,
        _parent_window: String,
        _options: Options,
    ) {
        self.send(Message::Show);
    }

    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session_handle: OwnedObjectPath,
        shortcut_id: &str,
        timestamp: u64,
        options: Pass,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: OwnedObjectPath,
        shortcut_id: &str,
        timestamp: u64,
        options: Pass,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: OwnedObjectPath,
        shortcuts: Vec<(String, Given)>,
    ) -> zbus::Result<()>;

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
}

async fn forward(
    portal: Portal,
    bus: Connection,
    mut told: UnboundedReceiver<Told>,
) -> zbus::Result<()> {
    let emitter = SignalEmitter::new(&bus, PATH)?;
    let path = |handle: String| OwnedObjectPath::try_from(handle);
    while let Some(told) = told.recv().await {
        match told {
            Told::Pressed(handle, id, time, token) => {
                let pass = Pass {
                    activation_token: Some(token),
                };
                Portal::activated(&emitter, path(handle)?, &id, time, pass).await?;
            }
            Told::Released(handle, id, time) => {
                let pass = Pass {
                    activation_token: None,
                };
                Portal::deactivated(&emitter, path(handle)?, &id, time, pass).await?;
            }
            Told::Changed => {
                for session in portal.registered.sessions() {
                    let given = portal.given(&session.handle);
                    Portal::shortcuts_changed(&emitter, path(session.handle)?, given).await?;
                }
            }
        }
    }
    Ok(())
}

async fn drop_lost_sessions(portal: Portal, bus: Connection) -> zbus::Result<()> {
    let names = DBusProxy::new(&bus).await?;
    let mut owners = names
        .receive_name_owner_changed_with_args(&[(0, FRONT)])
        .await?;
    while owners.next().await.is_some() {
        for handle in portal.registered.close_all() {
            let path = OwnedObjectPath::try_from(handle)?;
            bus.object_server().remove::<Open, _>(path.as_ref()).await?;
        }
        portal.send(Message::Registered);
    }
    Ok(())
}

pub(crate) async fn offer(portal: Portal, bus: &Connection) -> zbus::Result<()> {
    let (tell, told) = tokio::sync::mpsc::unbounded_channel();
    portal.registered.connect(tell);
    bus.object_server().at(PATH, portal.clone()).await?;
    let told = forward(portal.clone(), bus.clone(), told);
    let lost = drop_lost_sessions(portal, bus.clone());
    tokio::spawn(async move {
        if let Err(error) = told.await {
            eprintln!("zestwm: global shortcuts stopped: {error}");
        }
    });
    tokio::spawn(async move {
        if let Err(error) = lost.await {
            eprintln!("zestwm: closed portals are not noticed: {error}");
        }
    });
    let flags = RequestNameFlags::REPLACE_EXISTING | RequestNameFlags::DO_NOT_QUEUE;
    bus.request_name_with_flags(NAME, flags).await?;
    Ok(())
}
