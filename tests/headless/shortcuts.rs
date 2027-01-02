use crate::session::{Session, until};
use crate::window::Window;
use futures_util::StreamExt;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, ObjectPath, OwnedVariant, Proxy, Variant, connection};

const BACK: &str = "org.freedesktop.impl.portal.desktop.zestwm";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.impl.portal.GlobalShortcuts";
const OWN: &str = "org.freedesktop.impl.portal.Session";
const OPENED: &str = "/org/freedesktop/portal/desktop/session/test/one";
const REQUEST: &str = "/org/freedesktop/portal/desktop/request/test/one";
const KEY: u32 = 67;

type Values = HashMap<String, OwnedVariant>;
type Answer = (u32, HashMap<String, OwnedVariant>);

#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<(String, String)>>>);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notes {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app: String,
        _replaces: u32,
        _icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        _hints: Values,
        _expires: i32,
    ) -> u32 {
        self.0.lock().unwrap().push((summary, body));
        7
    }

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}

fn path(text: &str) -> ObjectPath<'_> {
    text.try_into().unwrap()
}

async fn connect(session: &Session) -> Connection {
    let builder = connection::Builder::address(session.bus.as_str());
    builder.build().await.unwrap()
}

async fn wait_for_name(bus: &Connection, name: &str) {
    let names = zbus::fdo::DBusProxy::new(bus).await.unwrap();
    while !names
        .name_has_owner(name.try_into().unwrap())
        .await
        .unwrap()
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

type Wanted = (&'static str, &'static str, &'static str);

const TALK: Wanted = ("talk", "Push to talk", "CTRL+F9");
const CLOSE: Wanted = ("close", "Close all", "LOGO+q");
const SAY: Wanted = ("say", "Say it", "SHIFT+g");

async fn register(shortcuts: &Proxy<'_>, wanted: &[Wanted]) -> Answer {
    let nothing: HashMap<&str, Variant<'_>> = HashMap::new();
    let created: Answer = shortcuts
        .call(
            "CreateSession",
            &(path(REQUEST), path(OPENED), "org.test.App", &nothing),
        )
        .await
        .unwrap();
    assert_eq!(created.0, 0);
    let about = |(id, label, keys): &Wanted| {
        let about = HashMap::from([
            ("description", Variant::from(*label)),
            ("preferred_trigger", Variant::from(*keys)),
        ]);
        (*id, about)
    };
    let wanted: Vec<_> = wanted.iter().map(about).collect();
    let words = (path(REQUEST), path(OPENED), wanted, "", &nothing);
    shortcuts.call("BindShortcuts", &words).await.unwrap()
}

async fn note(notes: &Notes, place: usize) -> (String, String) {
    loop {
        if let Some(note) = notes.0.lock().unwrap().get(place) {
            return note.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn check(session: &Session) {
    let bus = connect(session).await;
    let notes = Notes::default();
    let notes_path = "/org/freedesktop/Notifications";
    bus.object_server()
        .at(notes_path, notes.clone())
        .await
        .unwrap();
    bus.request_name("org.freedesktop.Notifications")
        .await
        .unwrap();
    wait_for_name(&bus, BACK).await;
    let shortcuts = Proxy::new(&bus, BACK, PATH, SHORTCUTS).await.unwrap();
    assert_eq!(shortcuts.get_property::<u32>("version").await.unwrap(), 2);
    let mut signals = shortcuts.receive_all_signals().await.unwrap();
    assert_eq!(register(&shortcuts, &[TALK, CLOSE, SAY]).await.0, 0);
    let (title, text) = note(&notes, 0).await;
    assert_eq!(title, "org.test.App asks for global shortcuts");
    let lines = [
        "Ctrl+F9: Push to talk",
        "Close all gets no key: Super+q is in use",
        "Say it gets no key: Shift+g is for typing",
    ];
    assert_eq!(text, lines.join("\n"));
    let listed = session.ask("app-shortcuts");
    assert_eq!(listed[0]["id"], json!("close"));
    assert_eq!(listed[2]["keys"], json!(null));

    let mut window = Window::open(&session.folder, &session.display, [9, 9, 9]);
    session.ask("input key Ctrl+F9");
    window.settle();
    assert!(window.seen.keys.contains(&(KEY, true)));
    window.seen.keys.clear();

    let emitter = SignalEmitter::new(&bus, notes_path).unwrap();
    Notes::action_invoked(&emitter, 7, "allow").await.unwrap();
    let changed = signals.next().await.unwrap();
    let name = |message: &zbus::Message| message.header().member().unwrap().to_string();
    assert_eq!(name(&changed), "ShortcutsChanged");
    assert!(
        session
            .config()
            .contains("\"org.test.App:talk\" = \"Ctrl+F9\"")
    );

    session.ask("input key Ctrl+F9");
    for wanted in ["Activated", "Deactivated"] {
        let signal = signals.next().await.unwrap();
        assert_eq!(name(&signal), wanted);
        let body = signal.body();
        let (_, id, _, _): (ObjectPath<'_>, String, u64, Values) = body.deserialize().unwrap();
        assert_eq!(id, "talk");
    }
    window.settle();
    assert!(window.seen.keys.iter().all(|(key, _)| *key != KEY));

    let own = Proxy::new(&bus, BACK, OPENED, OWN).await.unwrap();
    own.call::<_, _, ()>("Close", &()).await.unwrap();
    until("a closed session", || {
        let listed = session.ask("app-shortcuts");
        listed.as_array().unwrap().is_empty().then_some(())
    });
    session.ask("input key Ctrl+F9");
    window.settle();
    assert!(window.seen.keys.contains(&(KEY, true)));
    let is_saved = || session.config().contains("org.test.App:talk");
    assert!(is_saved());

    register(&shortcuts, &[CLOSE]).await;
    until("a dropped shortcut that is not saved", || {
        (!is_saved()).then_some(())
    });
    let own = Proxy::new(&bus, BACK, OPENED, OWN).await.unwrap();
    own.call::<_, _, ()>("Close", &()).await.unwrap();
    register(&shortcuts, &[("talk", "Push to talk", "CTRL+F8"), CLOSE]).await;
    assert_eq!(note(&notes, 1).await.1, "Ctrl+F8: Push to talk");
    let listed = session.ask("app-shortcuts");
    assert_eq!(listed[1]["keys"], json!(null));
}

#[test]
fn programs_register_global_shortcuts() {
    let Some(session) = Session::start(&["800x600"], "") else {
        return;
    };
    if session.bus.is_empty() {
        eprintln!("this test needs dbus-daemon");
        return;
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let longest = std::time::Duration::from_secs(20);
            tokio::time::timeout(longest, check(&session))
                .await
                .unwrap();
        });
}
