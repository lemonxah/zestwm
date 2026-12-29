use crate::client::{App, Desk, Seen};
use wayland_client::protocol::wl_output::Transform;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_group_handle_v1::{
    self, ExtWorkspaceGroupHandleV1,
};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::{
    self, ExtWorkspaceHandleV1,
};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::{
    self, ExtWorkspaceManagerV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, ZwlrForeignToplevelManagerV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1;
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_v1::{
    self, ZwlrOutputConfigurationV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_head_v1::{
    self, ZwlrOutputHeadV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_manager_v1::{
    self, ZwlrOutputManagerV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_mode_v1::ZwlrOutputModeV1;
use zestwm::displays::{Screen, Shape};

const ACTIVATED: u32 = 2;
const FULLSCREEN: u32 = 3;

#[derive(Default)]
pub struct Lists {
    windows: Vec<Row>,
    spaces: Vec<Space>,
    groups: Vec<ExtWorkspaceGroupHandleV1>,
    heads: Vec<Head>,
    serial: u32,
    answers: Vec<bool>,
}

struct Row {
    handle: ZwlrForeignToplevelHandleV1,
    title: String,
    marks: Vec<u32>,
    outputs: usize,
    is_closed: bool,
}

struct Space {
    handle: ExtWorkspaceHandleV1,
    name: String,
    is_active: bool,
    is_gone: bool,
    group: Option<ExtWorkspaceGroupHandleV1>,
}

struct Head {
    handle: ZwlrOutputHeadV1,
    name: String,
    is_on: bool,
    place: (i32, i32),
    scale: f64,
    transform: Option<Transform>,
}

fn row<'a>(app: &'a App, title: &str) -> &'a Row {
    let mut rows = app.seen.lists.windows.iter();
    rows.find(|row| row.title == title).unwrap()
}

fn space<'a>(app: &'a App, name: &str) -> &'a Space {
    let mut spaces = app.seen.lists.spaces.iter();
    spaces
        .find(|space| space.name == name && !space.is_gone)
        .unwrap()
}

fn head<'a>(app: &'a App, name: &str) -> &'a Head {
    let mut heads = app.seen.lists.heads.iter();
    heads.find(|head| head.name == name).unwrap()
}

#[test]
fn a_taskbar_sees_and_changes_windows() {
    let mut desk = Desk::new();
    let mut bar = App::new(&mut desk);
    let mut app = App::new(&mut desk);
    let manager: ZwlrForeignToplevelManagerV1 = bar.bind(3);
    let (one, first) = app.open(&mut desk);
    one.toplevel.set_title("one".into());
    let (two, second) = app.open(&mut desk);
    two.toplevel.set_title("two".into());
    app.settle(&mut desk);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert!(row(&bar, "one").marks.is_empty());
    assert_eq!(row(&bar, "two").marks, [ACTIVATED]);
    assert_eq!(row(&bar, "two").outputs, 1);
    let seat: WlSeat = bar.bind(5);
    row(&bar, "one").handle.activate(&seat);
    row(&bar, "one").handle.set_fullscreen(None);
    bar.settle(&mut desk);
    assert_eq!(desk.focused(), first);
    assert!(desk.is_fullscreen(&first));
    desk.state.refresh();
    bar.settle(&mut desk);
    assert_eq!(row(&bar, "one").marks, [ACTIVATED, FULLSCREEN]);
    row(&bar, "one").handle.unset_fullscreen();
    row(&bar, "two").handle.close();
    bar.settle(&mut desk);
    app.settle(&mut desk);
    assert!(!desk.is_fullscreen(&first));
    assert_eq!(app.seen.asked_to_close, [two.id]);
    assert!(desk.state.pane(&second).is_some());
    two.close();
    app.settle(&mut desk);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert!(row(&bar, "two").is_closed);
    row(&bar, "one").handle.destroy();
    bar.settle(&mut desk);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert_eq!(bar.seen.lists.windows.len(), 2);
    manager.stop();
    bar.settle(&mut desk);
}

#[test]
fn a_pager_sees_and_changes_workspaces() {
    let mut desk = Desk::new();
    let mut bar = App::new(&mut desk);
    let manager: ExtWorkspaceManagerV1 = bar.bind(1);
    bar.settle(&mut desk);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert!(space(&bar, "1").is_active);
    let mut app = App::new(&mut desk);
    let (_opened, window) = app.open(&mut desk);
    desk.state.move_to_space(&window, 4);
    desk.state.go_to_space(1);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert!(!space(&bar, "4").is_active);
    assert!(space(&bar, "4").group.is_some());
    space(&bar, "4").handle.activate();
    bar.settle(&mut desk);
    assert_eq!(desk.state.active_monitor().space, 1);
    manager.commit();
    bar.settle(&mut desk);
    assert_eq!(desk.state.active_monitor().space, 4);
    desk.state.refresh();
    bar.settle(&mut desk);
    assert!(space(&bar, "4").is_active);
}

fn screen(name: &str) -> Screen {
    let shape = |width, height, refresh, is_preferred| Shape {
        width,
        height,
        refresh,
        is_preferred,
    };
    Screen {
        name: name.into(),
        make: "Maker".into(),
        model: "Model".into(),
        modes: vec![
            shape(1920, 1080, 60_000, true),
            shape(1280, 720, 60_000, false),
        ],
        can_vrr: false,
        can_tear: false,
        can_hdr: false,
    }
}

fn plan(app: &App, manager: &ZwlrOutputManagerV1, serial: u32) -> ZwlrOutputConfigurationV1 {
    manager.create_configuration(serial, &app.queue.handle(), ())
}

#[test]
fn a_program_changes_the_screens() {
    let mut desk = Desk::new();
    desk.state
        .displays
        .set_screens(vec![screen("DP-1"), screen("DP-2")]);
    let mut app = App::new(&mut desk);
    let own = app.queue.handle();
    let manager: ZwlrOutputManagerV1 = app.bind(4);
    app.settle(&mut desk);
    assert_eq!(head(&app, "DP-1").place, (0, 0));
    assert_eq!(head(&app, "DP-2").place, (1920, 0));
    let serial = app.seen.lists.serial;
    let wanted = plan(&app, &manager, serial);
    let one = wanted.enable_head(&head(&app, "DP-1").handle, &own, ());
    one.set_position(0, 1080);
    one.set_scale(1.5);
    let two = wanted.enable_head(&head(&app, "DP-2").handle, &own, ());
    two.set_position(0, 0);
    two.set_custom_mode(1280, 720, 0);
    two.set_transform(Transform::_90);
    wanted.apply();
    app.settle(&mut desk);
    desk.state.refresh();
    app.settle(&mut desk);
    assert_eq!(app.seen.lists.answers, [true]);
    assert_ne!(app.seen.lists.serial, serial);
    let (one, two) = (head(&app, "DP-1"), head(&app, "DP-2"));
    assert!((one.scale - 1.5).abs() < 0.01);
    assert_eq!(two.transform, Some(Transform::_90));
    assert_eq!((one.place.1, two.place.1), (1280, 0));
    let late = plan(&app, &manager, serial);
    late.disable_head(&head(&app, "DP-1").handle);
    late.apply();
    let serial = app.seen.lists.serial;
    let nothing = plan(&app, &manager, serial);
    nothing.disable_head(&head(&app, "DP-1").handle);
    nothing.disable_head(&head(&app, "DP-2").handle);
    nothing.test();
    let off = plan(&app, &manager, serial);
    off.disable_head(&head(&app, "DP-1").handle);
    off.apply();
    app.settle(&mut desk);
    desk.state.refresh();
    app.settle(&mut desk);
    assert_eq!(app.seen.lists.answers, [true, false, false, true]);
    assert!(!head(&app, "DP-1").is_on);
    assert!(head(&app, "DP-2").is_on);
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            seen.lists.windows.push(Row {
                handle: toplevel,
                title: String::new(),
                marks: Vec::new(),
                outputs: 0,
                is_closed: false,
            });
        }
    }

    event_created_child!(Seen, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let mut rows = seen.lists.windows.iter_mut();
        let Some(row) = rows.find(|row| row.handle == *handle) else {
            return;
        };
        match event {
            Event::Title { title } => row.title = title,
            Event::State { state } => {
                let words = state.as_chunks().0.iter();
                row.marks = words.map(|word| u32::from_ne_bytes(*word)).collect();
            }
            Event::OutputEnter { .. } => row.outputs += 1,
            Event::OutputLeave { .. } => row.outputs -= 1,
            Event::Closed => row.is_closed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtWorkspaceManagerV1,
        event: ext_workspace_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_workspace_manager_v1::Event;
        match event {
            Event::WorkspaceGroup { workspace_group } => seen.lists.groups.push(workspace_group),
            Event::Workspace { workspace } => seen.lists.spaces.push(Space {
                handle: workspace,
                name: String::new(),
                is_active: false,
                is_gone: false,
                group: None,
            }),
            _ => {}
        }
    }

    event_created_child!(Seen, ExtWorkspaceManagerV1, [
        ext_workspace_manager_v1::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        ext_workspace_manager_v1::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        group: &ExtWorkspaceGroupHandleV1,
        event: ext_workspace_group_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_workspace_group_handle_v1::Event;
        let (workspace, home) = match event {
            Event::WorkspaceEnter { workspace } => (workspace, Some(group.clone())),
            Event::WorkspaceLeave { workspace } => (workspace, None),
            _ => return,
        };
        let mut spaces = seen.lists.spaces.iter_mut();
        spaces
            .find(|space| space.handle == workspace)
            .unwrap()
            .group = home;
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        handle: &ExtWorkspaceHandleV1,
        event: ext_workspace_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_workspace_handle_v1::{Event, State};
        let mut spaces = seen.lists.spaces.iter_mut();
        let space = spaces.find(|space| space.handle == *handle).unwrap();
        match event {
            Event::Name { name } => space.name = name,
            Event::State { state } => space.is_active = state == WEnum::Value(State::Active),
            Event::Removed => space.is_gone = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_manager_v1::Event::Head { head } => seen.lists.heads.push(Head {
                handle: head,
                name: String::new(),
                is_on: false,
                place: (0, 0),
                scale: 0.0,
                transform: None,
            }),
            zwlr_output_manager_v1::Event::Done { serial } => seen.lists.serial = serial,
            _ => {}
        }
    }

    event_created_child!(Seen, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        handle: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_output_head_v1::Event;
        let mut heads = seen.lists.heads.iter_mut();
        let head = heads.find(|head| head.handle == *handle).unwrap();
        match event {
            Event::Name { name } => head.name = name,
            Event::Enabled { enabled } => head.is_on = enabled != 0,
            Event::Position { x, y } => head.place = (x, y),
            Event::Scale { scale } => head.scale = scale,
            Event::Transform { transform } => head.transform = transform.into_result().ok(),
            _ => {}
        }
    }

    event_created_child!(Seen, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let is_done = matches!(event, zwlr_output_configuration_v1::Event::Succeeded);
        seen.lists.answers.push(is_done);
    }
}

delegate_noop!(Seen: ignore ZwlrOutputModeV1);
delegate_noop!(Seen: ignore ZwlrOutputConfigurationHeadV1);
