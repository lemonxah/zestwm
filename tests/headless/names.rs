use crate::PLAIN;
use crate::session::Session;
use std::path::Path;
use std::time::Duration;
use zbus::connection;
use zbus::fdo::DBusProxy;

const NAME: &str = "org.zest.Wm";
const STEP: Duration = Duration::from_millis(20);

async fn waiting(names: &DBusProxy<'_>) -> Vec<String> {
    let queue = names.list_queued_owners(NAME.try_into().unwrap()).await;
    let queue = queue.unwrap_or_default().into_iter();
    queue.map(|name| name.to_string()).collect()
}

async fn owners(names: &DBusProxy<'_>, count: usize) -> Vec<String> {
    loop {
        let owners = waiting(names).await;
        if owners.len() == count {
            return owners;
        }
        tokio::time::sleep(STEP).await;
    }
}

async fn check(first: &Session) {
    let bus = connection::Builder::address(first.bus.as_str());
    let bus = bus.build().await.unwrap();
    let names = DBusProxy::new(&bus).await.unwrap();
    let own = owners(&names, 1).await;
    let beside = || {
        let bus = ("DBUS_SESSION_BUS_ADDRESS", Path::new(&first.bus));
        Session::start_with(&["800x600"], PLAIN, &[bus]).unwrap()
    };
    let second = beside();
    assert_eq!(owners(&names, 2).await[0], own[0]);
    drop(second);
    assert_eq!(owners(&names, 1).await, own);

    let _third = beside();
    let both = owners(&names, 2).await;
    let _ = first.try_ask(&["dispatch", "exit"]);
    assert_eq!(owners(&names, 1).await[..], both[1..]);
}

#[test]
fn a_second_session_does_not_take_the_settings_of_the_first() {
    let Some(first) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    if first.bus.is_empty() {
        eprintln!("this test needs dbus-daemon");
        return;
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let longest = Duration::from_secs(20);
            tokio::time::timeout(longest, check(&first)).await.unwrap();
        });
}
