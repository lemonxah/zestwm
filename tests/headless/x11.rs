use crate::PLAIN;
use crate::session::{Session, until};
use std::process::Command;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateGCAux, CreateWindowAux, Rectangle, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

fn connect(session: &Session) -> Option<(RustConnection, Window)> {
    let version = Command::new("Xwayland").arg("-version").output();
    if version.is_err() {
        eprintln!("not tested: Xwayland is not installed");
        return None;
    }
    let file = session.folder.join("display");
    let name = until("the X11 display", || {
        session.ask(&format!("dispatch exec echo $DISPLAY > {}", file.display()));
        let name = std::fs::read_to_string(&file).ok()?;
        name.starts_with(':').then(|| name.trim().to_owned())
    });
    let (server, screen) = x11rb::connect(Some(&name)).unwrap();
    let root = server.setup().roots[screen].root;
    Some((server, root))
}

fn striped(server: &RustConnection, root: Window) -> Window {
    let window = server.generate_id().unwrap();
    let look = CreateWindowAux::new().background_pixel(0x00ff_ffff);
    let kind = WindowClass::INPUT_OUTPUT;
    let made = server.create_window(0, window, root, 0, 0, 400, 300, 0, kind, 0, &look);
    made.unwrap().check().unwrap();
    server.map_window(window).unwrap().check().unwrap();
    window
}

fn draw(server: &RustConnection, window: Window) {
    let pen = server.generate_id().unwrap();
    let look = CreateGCAux::new().foreground(0);
    server.create_gc(pen, window, &look).unwrap();
    let lines: Vec<Rectangle> = (0..300)
        .map(|at| Rectangle {
            x: at * 2,
            y: 0,
            width: 1,
            height: 1200,
        })
        .collect();
    server
        .poly_fill_rectangle(window, pen, &lines)
        .unwrap()
        .check()
        .unwrap();
}

fn size(server: &RustConnection, window: Window) -> (u16, u16) {
    let known = server.get_geometry(window).unwrap().reply().unwrap();
    (known.width, known.height)
}

fn resources(server: &RustConnection, root: Window) -> String {
    let (name, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    let known = server.get_property(false, root, name, kind, 0, 1000);
    String::from_utf8(known.unwrap().reply().unwrap().value).unwrap()
}

#[test]
fn x11_programs_draw_with_all_pixels_of_a_scaled_screen() {
    let config = format!("{PLAIN}[displays.HEADLESS-1]\nscale = 2.0\n");
    let Some(session) = Session::start(&["1200x800", "800x600"], &config) else {
        return;
    };
    let Some((server, root)) = connect(&session) else {
        return;
    };
    until("the text size", || {
        let known = resources(&server, root);
        (known.contains("Xft.dpi:\t192\n") && known.contains("Xcursor.size:\t48\n")).then_some(())
    });
    session.ask("input point 100 100");
    let window = striped(&server, root);
    until("the window", || {
        (size(&server, window) == (1200, 800)).then_some(())
    });
    let clients = session.ask("clients");
    assert_eq!([&clients[0]["width"], &clients[0]["height"]], [600, 400]);
    until("sharp lines", || {
        draw(&server, window);
        let picture = session.picture("HEADLESS-1");
        let row: Vec<[u8; 3]> = (300..308).map(|x| picture.at(x, 200)).collect();
        (row.as_chunks::<2>().0 == [[BLACK, WHITE]; 4]).then_some(())
    });
    session.ask("input point 150 100");
    until("the pointer", || {
        let at = server.query_pointer(window).unwrap().reply().unwrap();
        ((at.win_x, at.win_y) == (300, 200)).then_some(())
    });
    session.ask("keyword x11.sharp false");
    until("the usual size", || {
        (size(&server, window) == (600, 400)).then_some(())
    });
    until("the usual text size", || {
        (!resources(&server, root).contains("Xft.dpi")).then_some(())
    });
    session.ask("keyword x11.sharp true");
    until("all pixels again", || {
        (size(&server, window) == (1200, 800)).then_some(())
    });
    session.ask("keyword displays.HEADLESS-1.scale 1.25");
    until("another scale", || {
        (size(&server, window) == (1200, 800)
            && resources(&server, root).contains("Xft.dpi:\t120\n"))
        .then_some(())
    });
}
