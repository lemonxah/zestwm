use crate::client::{App, Desk, Seen, settle};
use rustix::fs::{MemfdFlags, memfd_create};
use smithay::backend::input::{InputTime, KeyState};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use wayland_client::protocol::wl_pointer::ButtonState;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::security_context::v1::client::wp_security_context_manager_v1::WpSecurityContextManagerV1;
use wayland_protocols::wp::security_context::v1::client::wp_security_context_v1::WpSecurityContextV1;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::{self, ZxdgExportedV2};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exporter_v2::ZxdgExporterV2;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_imported_v2::ZxdgImportedV2;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_importer_v2::ZxdgImporterV2;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

const XKB: u32 = 1;
const LEFT_BUTTON: u32 = 0x110;
const MARKED: &str = "xkb_keymap {\nxkb_keycodes \"own\" { minimum = 8; maximum = 20; <K1> = 9; };\nxkb_types \"own\" { include \"complete\" };\nxkb_compatibility \"own\" { include \"complete\" };\nxkb_symbols \"own\" { key <K1> {[ EuroSign ]}; };\n};\n";
const HIDDEN: [&str; 9] = [
    "zwlr_screencopy_manager_v1",
    "ext_image_copy_capture_manager_v1",
    "zwlr_layer_shell_v1",
    "ext_session_lock_manager_v1",
    "zwp_virtual_keyboard_manager_v1",
    "zwlr_virtual_pointer_manager_v1",
    "zwlr_foreign_toplevel_manager_v1",
    "zwlr_output_manager_v1",
    "wp_security_context_manager_v1",
];

#[test]
fn a_virtual_keyboard_types_with_its_own_layout() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut typist = App::new(&mut desk);
    app.open(&mut desk);
    let usual = app.seen.keymap.clone();
    assert!(!usual.is_empty());
    let manager: ZwpVirtualKeyboardManagerV1 = typist.bind(1);
    let seat: WlSeat = typist.bind(5);
    let keys = manager.create_virtual_keyboard(&seat, &typist.queue.handle(), ());
    let mut file = File::from(memfd_create("keymap", MemfdFlags::CLOEXEC).unwrap());
    file.write_all(MARKED.as_bytes()).unwrap();
    file.write_all(&[0]).unwrap();
    let length = u32::try_from(MARKED.len() + 1).unwrap();
    keys.keymap(XKB, file.as_fd(), length);
    keys.key(1, 1, 1);
    keys.key(2, 1, 0);
    typist.settle(&mut desk);
    app.settle(&mut desk);
    assert_eq!(app.seen.keys, [1, 1]);
    assert!(app.seen.keymap.contains("<K1>"), "{}", app.seen.keymap);
    let now = InputTime::now();
    desk.state.key(38_u32.into(), KeyState::Pressed, now);
    desk.state.key(38_u32.into(), KeyState::Released, now);
    app.settle(&mut desk);
    assert_eq!(app.seen.keymap, usual);
    assert_eq!(app.seen.keys, [1, 1, 30, 30]);
    keys.key(3, 1, 1);
    keys.destroy();
    typist.settle(&mut desk);
    app.settle(&mut desk);
    assert_eq!(app.seen.keys.len(), 6);
}

#[test]
fn a_virtual_pointer_points_and_clicks() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (_one, first) = app.open(&mut desk);
    app.open(&mut desk);
    let manager: ZwlrVirtualPointerManagerV1 = app.bind(1);
    let own = app.queue.handle();
    let pointer = manager.create_virtual_pointer(None, &own, ());
    let area = desk.area(&first);
    let screen = desk.state.active_monitor().area.size;
    let number = |length: i32| u32::try_from(length).unwrap();
    let (x, y) = (area.loc.x + 40, area.loc.y + 40);
    pointer.motion_absolute(1, number(x), number(y), number(screen.w), number(screen.h));
    pointer.frame();
    pointer.button(2, LEFT_BUTTON, ButtonState::Pressed);
    pointer.button(3, LEFT_BUTTON, ButtonState::Released);
    pointer.frame();
    app.settle(&mut desk);
    let at = desk.at();
    assert!(
        (at.x - f64::from(x)).abs() < 1.0 && (at.y - f64::from(y)).abs() < 1.0,
        "{at:?}"
    );
    assert_eq!(desk.focused(), first);
}

#[test]
fn a_program_in_a_sandbox_sees_less() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let path = std::env::temp_dir().join(format!("zestwm-sandbox-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let (_open, closed) = UnixStream::pair().unwrap();
    let manager: WpSecurityContextManagerV1 = app.bind(1);
    let context =
        manager.create_listener(listener.as_fd(), closed.as_fd(), &app.queue.handle(), ());
    context.set_sandbox_engine("test".into());
    context.set_app_id("inside".into());
    context.commit();
    app.settle(&mut desk);
    let connection = Connection::from_socket(UnixStream::connect(&path).unwrap()).unwrap();
    desk.turn();
    let mut queue = connection.new_event_queue();
    connection.display().get_registry(&queue.handle(), ());
    let mut seen = Seen::default();
    settle(&mut desk, &connection, &mut queue, &mut seen);
    let has = |seen: &Seen, wanted: &str| seen.globals.iter().any(|(_, name, _)| name == wanted);
    for wanted in ["wl_compositor", "xdg_wm_base", "zwp_text_input_manager_v3"] {
        assert!(has(&seen, wanted), "{wanted}");
    }
    for hidden in HIDDEN {
        assert!(has(&app.seen, hidden), "{hidden}");
        assert!(!has(&seen, hidden), "{hidden}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_dialog_belongs_to_a_window_of_another_program() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut portal = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let exporter: ZxdgExporterV2 = app.bind(1);
    exporter.export_toplevel(&opened.surface, &app.queue.handle(), ());
    app.settle(&mut desk);
    assert!(!app.seen.handle.is_empty());
    let importer: ZxdgImporterV2 = portal.bind(1);
    let imported = importer.import_toplevel(app.seen.handle.clone(), &portal.queue.handle(), ());
    let (dialog, _) = portal.open(&mut desk);
    imported.set_parent_of(&dialog.surface);
    portal.settle(&mut desk);
    let child = desk.state.panes.iter().max_by_key(|pane| pane.id).unwrap();
    let parent = child.window.toplevel().unwrap().parent();
    assert_eq!(parent, zestwm::windows::surface_of(&window));
}

impl Dispatch<ZxdgExportedV2, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            seen.handle = handle;
        }
    }
}

delegate_noop!(Seen: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Seen: ignore ZwpVirtualKeyboardV1);
delegate_noop!(Seen: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Seen: ignore ZwlrVirtualPointerV1);
delegate_noop!(Seen: ignore WpSecurityContextManagerV1);
delegate_noop!(Seen: ignore WpSecurityContextV1);
delegate_noop!(Seen: ignore ZxdgExporterV2);
delegate_noop!(Seen: ignore ZxdgImporterV2);
delegate_noop!(Seen: ignore ZxdgImportedV2);
