use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN};
use futures_util::future::join;
use std::time::Duration;
use zbus::fdo::DBusProxy;
use zbus::{Connection, Proxy, connection};
use zestshell_settings_protocol::{INTERFACE, PATH, Pressed, Record};

const NAME: &str = "org.zest.Wm";

async fn connect(session: &Session) -> Connection {
    let builder = connection::Builder::address(session.bus.as_str());
    let bus = builder.build().await.unwrap();
    let names = DBusProxy::new(&bus).await.unwrap();
    while !names
        .name_has_owner(NAME.try_into().unwrap())
        .await
        .unwrap()
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    bus
}

async fn ask(settings: &Proxy<'_>, record: Record) -> Option<Pressed> {
    let question = record.question().to_string();
    let answer: String = settings.call("Ask", &question).await.unwrap();
    serde_json::from_str(&answer).unwrap()
}

async fn press(settings: &Proxy<'_>, session: &Session, keys: &[&str]) {
    let _: String = settings.call("Describe", &()).await.unwrap();
    session.ask("clients");
    for keys in keys {
        session.ask(&format!("input key {keys}"));
    }
}

async fn check(session: &Session, window: &mut Window) {
    let bus = connect(session).await;
    let settings = Proxy::new(&bus, NAME, PATH, INTERFACE).await.unwrap();
    for (keys, wanted) in [
        ("Super+Q", Some("Super+Q")),
        ("Ctrl+Shift+Print", Some("Ctrl+Shift+Print")),
        ("F5", Some("F5")),
        ("Escape", None),
    ] {
        let keys = [keys];
        let pressing = press(&settings, session, &keys);
        let (pressed, ()) = join(ask(&settings, Record::Start), pressing).await;
        assert_eq!(pressed.unwrap().keys.as_deref(), wanted);
        window.settle();
        assert!(!window.seen.is_asked_to_close);
    }
    let stop = async {
        press(&settings, session, &[]).await;
        ask(&settings, Record::Stop).await
    };
    let (pressed, stopped) = join(ask(&settings, Record::Start), stop).await;
    assert_eq!(pressed, Some(Pressed::default()));
    assert_eq!(stopped, None);
}

#[test]
fn recorded_keys_are_told_and_do_nothing_else() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    if session.bus.is_empty() {
        eprintln!("this test needs dbus-daemon");
        return;
    }
    let mut window = Window::open(&session.folder, &session.display, ORANGE);
    until("the window", || {
        window.settle();
        (session.picture("HEADLESS-1").at(200, 150) == ORANGE).then_some(())
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let longest = Duration::from_secs(20);
            let checked = tokio::time::timeout(longest, check(&session, &mut window));
            checked.await.unwrap();
        });
    session.ask("input key Super+Q");
    until("the question to close", || {
        window.settle();
        window.seen.is_asked_to_close.then_some(())
    });
}
