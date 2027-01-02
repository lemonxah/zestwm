use crate::client::{App, Desk, ask};
use smithay::backend::input::{InputTime, KeyState};
use smithay::backend::renderer::element::Id;
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timer_v1::WpCommitTimerV1;
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timing_manager_v1::WpCommitTimingManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_manager_v1::WpFifoManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_v1::WpFifoV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibitor_v1::{
    self, ZwpKeyboardShortcutsInhibitorV1,
};
use wayland_protocols::wp::pointer_warp::v1::client::wp_pointer_warp_v1::WpPointerWarpV1;
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1;
use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_manager_v1::WpTearingControlManagerV1;
use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_v1::{
    PresentationHint, WpTearingControlV1,
};
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_manager_v1::{
    self, XdgToplevelIconManagerV1,
};
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_v1::XdgToplevelIconV1;
use wayland_protocols::xdg::toplevel_tag::v1::client::xdg_toplevel_tag_manager_v1::XdgToplevelTagManagerV1;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{self, ZwpTextInputV3};
use crate::client::Seen;
use zestwm::windows::surface_of;

const SUPER: u32 = 133;
const TWO: u32 = 11;
const ESCAPE: u32 = 9;

fn strike(desk: &mut Desk, codes: &[u32]) {
    let now = InputTime::now();
    for code in codes {
        desk.state.key((*code).into(), KeyState::Pressed, now);
    }
    for code in codes.iter().rev() {
        desk.state.key((*code).into(), KeyState::Released, now);
    }
}

fn space(desk: &Desk) -> u32 {
    desk.state.active_monitor().space
}

#[test]
fn a_program_takes_all_shortcuts_until_they_are_taken_back() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: ZwpKeyboardShortcutsInhibitManagerV1 = app.bind(1);
    let seat: WlSeat = app.bind(5);
    manager.inhibit_shortcuts(&opened.surface, &seat, &own, ());
    app.settle(&mut desk);
    assert_eq!(app.seen.is_inhibited, [true]);
    strike(&mut desk, &[SUPER, TWO]);
    assert_eq!(space(&desk), 1);
    strike(&mut desk, &[SUPER, ESCAPE]);
    app.settle(&mut desk);
    assert_eq!(app.seen.is_inhibited, [true, false]);
    strike(&mut desk, &[SUPER, TWO]);
    assert_eq!(space(&desk), 2);
}

#[test]
fn shortcuts_are_kept_from_programs_when_the_settings_say_so() {
    let mut desk = Desk::new();
    desk.configure("[keyboard]\nprograms-take-shortcuts = false");
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: ZwpKeyboardShortcutsInhibitManagerV1 = app.bind(1);
    let seat: WlSeat = app.bind(5);
    manager.inhibit_shortcuts(&opened.surface, &seat, &own, ());
    app.settle(&mut desk);
    strike(&mut desk, &[SUPER, TWO]);
    assert_eq!(space(&desk), 2);
}

#[test]
fn pictures_wait_for_the_one_before() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: WpFifoManagerV1 = app.bind(1);
    let fifo = manager.get_fifo(&opened.surface, &own, ());
    fifo.set_barrier();
    opened.surface.commit();
    fifo.wait_barrier();
    opened.toplevel.set_title("late".into());
    app.draw(&mut desk, &opened, (70, 50));
    assert_ne!(desk.drawn(&window), (70, 50));
    desk.show_frame();
    app.settle(&mut desk);
    assert_eq!(desk.drawn(&window), (70, 50));
}

#[test]
fn a_hidden_picture_does_not_wait_for_ever() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: WpFifoManagerV1 = app.bind(1);
    let fifo = manager.get_fifo(&opened.surface, &own, ());
    desk.state.go_to_space(2);
    fifo.set_barrier();
    opened.surface.commit();
    fifo.wait_barrier();
    app.draw(&mut desk, &opened, (70, 50));
    assert_ne!(desk.drawn(&window), (70, 50));
    assert!(desk.runs_for(Duration::from_millis(1200)));
    assert_eq!(desk.drawn(&window), (70, 50));
}

#[test]
fn a_hidden_window_is_asked_for_pictures_only_at_the_end() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    desk.state.go_to_space(2);
    app.settle(&mut desk);
    let own = app.queue.handle();
    opened.surface.frame(&own, ());
    opened.surface.commit();
    app.settle(&mut desk);
    assert!(desk.runs_for(Duration::from_millis(1200)));
    app.settle(&mut desk);
    assert_eq!(app.seen.frames, 0);
    desk.state.go_to_space(1);
    desk.show_frame();
    app.settle(&mut desk);
    assert_eq!(app.seen.frames, 1);

    desk.state.go_to_space(2);
    app.settle(&mut desk);
    opened.surface.frame(&own, ());
    opened.surface.commit();
    app.settle(&mut desk);
    ask(&mut desk, "shutdown").unwrap();
    assert!(desk.runs_for(Duration::from_millis(1200)));
    app.settle(&mut desk);
    assert_eq!(app.seen.frames, 2);
}

#[test]
fn a_picture_is_shown_at_its_time() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: WpCommitTimingManagerV1 = app.bind(1);
    let timer = manager.get_timer(&opened.surface, &own, ());
    let started = Instant::now();
    let at = Duration::from(desk.state.clock.now()) + Duration::from_millis(150);
    timer.set_timestamp(0, u32::try_from(at.as_secs()).unwrap(), at.subsec_nanos());
    app.draw(&mut desk, &opened, (70, 50));
    assert_ne!(desk.drawn(&window), (70, 50));
    while desk.drawn(&window) != (70, 50) {
        assert!(started.elapsed() < Duration::from_secs(5));
        desk.runs_for(Duration::from_millis(10));
    }
    let waited = started.elapsed();
    assert!(waited > Duration::from_millis(120), "{waited:?}");
}

#[test]
fn a_picture_is_let_on_for_the_refresh_it_is_meant_for() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let manager: WpCommitTimingManagerV1 = app.bind(1);
    let timer = manager.get_timer(&opened.surface, &own, ());
    let name = desk.state.active_monitor().name.clone();
    let at = Duration::from(desk.state.clock.now()) + Duration::from_secs(60);
    timer.set_timestamp(0, u32::try_from(at.as_secs()).unwrap(), at.subsec_nanos());
    app.draw(&mut desk, &opened, (70, 50));
    let before = at - Duration::from_millis(8);
    desk.state.let_due_on(&name, before);
    app.settle(&mut desk);
    assert_ne!(desk.drawn(&window), (70, 50));
    desk.state.let_due_on(&name, at);
    app.settle(&mut desk);
    assert_eq!(desk.drawn(&window), (70, 50));
}

#[test]
fn a_picture_with_a_time_does_not_replace_one_that_was_not_shown() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let timing: WpCommitTimingManagerV1 = app.bind(1);
    let timer = timing.get_timer(&opened.surface, &own, ());
    let manager: WpFifoManagerV1 = app.bind(1);
    let fifo = manager.get_fifo(&opened.surface, &own, ());
    fifo.set_barrier();
    opened.surface.commit();
    fifo.wait_barrier();
    let at = Duration::from(desk.state.clock.now()) + Duration::from_millis(40);
    timer.set_timestamp(0, u32::try_from(at.as_secs()).unwrap(), at.subsec_nanos());
    app.draw(&mut desk, &opened, (70, 50));
    desk.runs_for(Duration::from_millis(120));
    assert_ne!(desk.drawn(&window), (70, 50));
    desk.show_frame();
    app.settle(&mut desk);
    assert_eq!(desk.drawn(&window), (70, 50));
}

#[test]
fn a_program_moves_the_pointer_inside_its_window() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let place = desk.area(&window).loc;
    desk.point(300.0, 300.0);
    app.settle(&mut desk);
    let warp: WpPointerWarpV1 = app.bind(1);
    let pointer = app.pointer.clone();
    warp.warp_pointer(&opened.surface, &pointer, 40.0, 30.0, app.seen.entered_with);
    app.settle(&mut desk);
    let wanted = (f64::from(place.x) + 42.0, f64::from(place.y) + 32.0);
    assert_eq!(desk.at(), wanted.into());
    warp.warp_pointer(
        &opened.surface,
        &pointer,
        9000.0,
        30.0,
        app.seen.entered_with,
    );
    app.settle(&mut desk);
    assert_eq!(desk.at(), wanted.into());
}

#[test]
fn a_window_tells_its_icon_and_tag_and_has_one_pixel() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let own = app.queue.handle();
    let icons: XdgToplevelIconManagerV1 = app.bind(1);
    let icon = icons.create_icon(&own, ());
    icon.set_name("firefox".into());
    icons.set_icon(&opened.toplevel, Some(&icon));
    let tags: XdgToplevelTagManagerV1 = app.bind(1);
    tags.set_toplevel_tag(&opened.toplevel, "main".into());
    let pixels: WpSinglePixelBufferManagerV1 = app.bind(1);
    let buffer = pixels.create_u32_rgba_buffer(u32::MAX, 0, 0, u32::MAX, &own, ());
    opened.surface.attach(Some(&buffer), 0, 0);
    opened.surface.damage_buffer(0, 0, 1, 1);
    opened.surface.commit();
    app.settle(&mut desk);
    let told = ask(&mut desk, "clients").unwrap();
    assert_eq!(
        (told[0]["icon"].as_str(), told[0]["tag"].as_str()),
        (Some("firefox"), Some("main"))
    );
    assert_eq!(desk.drawn(&window), (1, 1));
}

#[test]
fn an_icon_whose_picture_is_gone_too_early_does_not_end_the_program() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let own = app.queue.handle();
    let icons: XdgToplevelIconManagerV1 = app.bind(1);
    for size in [(32, 32), (48, 32)] {
        let icon = icons.create_icon(&own, ());
        let picture = app.buffer(size);
        icon.add_buffer(&picture, 1);
        icons.set_icon(&opened.toplevel, Some(&icon));
        picture.destroy();
        icon.destroy();
        app.settle(&mut desk);
    }
    let icon = icons.create_icon(&own, ());
    icon.set_name("battle.net".into());
    icons.set_icon(&opened.toplevel, Some(&icon));
    icon.destroy();
    app.settle(&mut desk);
    let name = |desk: &mut Desk| ask(desk, "clients").unwrap()[0]["icon"].clone();
    assert!(name(&mut desk).is_null());
    opened.surface.commit();
    app.settle(&mut desk);
    assert_eq!(name(&mut desk), "battle.net");
    icons.set_icon(&opened.toplevel, None);
    opened.surface.commit();
    app.settle(&mut desk);
    assert!(name(&mut desk).is_null());
}

#[test]
fn an_input_method_writes_into_the_window_with_focus() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let mut writer = App::new(&mut desk);
    let seat: WlSeat = writer.bind(5);
    let methods: ZwpInputMethodManagerV2 = writer.bind(1);
    let method = methods.get_input_method(&seat, &writer.queue.handle(), ());
    writer.settle(&mut desk);
    let texts: ZwpTextInputManagerV3 = app.bind(1);
    let text = texts.get_text_input(&app.bind(5), &app.queue.handle(), ());
    app.open(&mut desk);
    assert!(app.seen.can_write);
    text.enable();
    text.commit();
    app.settle(&mut desk);
    writer.settle(&mut desk);
    assert_eq!(writer.seen.is_method_active, Some(true));
    method.commit_string("日本".into());
    method.commit(1);
    writer.settle(&mut desk);
    app.settle(&mut desk);
    assert_eq!(app.seen.written, "日本");
}

#[test]
fn a_fullscreen_program_asks_for_pictures_at_once() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let manager: WpTearingControlManagerV1 = app.bind(1);
    let own = app.queue.handle();
    let control = manager.get_tearing_control(&opened.surface, &own, ());
    let id = Id::from_wayland_resource(&surface_of(&window).unwrap());
    let tears = |desk: &Desk| desk.state.may_tear(1, &id);
    desk.state.set_fullscreen(&window, true);
    control.set_presentation_hint(PresentationHint::Async);
    app.settle(&mut desk);
    assert!(!tears(&desk));
    opened.surface.commit();
    app.settle(&mut desk);
    assert!(tears(&desk));
    desk.state.set_fullscreen(&window, false);
    assert!(!tears(&desk));
    desk.state.set_fullscreen(&window, true);
    assert!(tears(&desk));
    control.destroy();
    opened.surface.commit();
    app.settle(&mut desk);
    assert!(!tears(&desk));
    manager.get_tearing_control(&opened.surface, &own, ());
    app.settle(&mut desk);
    manager.get_tearing_control(&opened.surface, &own, ());
    app.connection.flush().unwrap();
    desk.turn();
    if let Some(waiting) = app.queue.prepare_read() {
        let _ = waiting.read();
    }
    let error = app.connection.protocol_error().unwrap();
    assert_eq!(error.object_interface, "wp_tearing_control_manager_v1");
}

#[test]
fn a_rule_decides_about_pictures_at_once() {
    for (tearing, asks) in [(true, false), (false, true)] {
        let mut desk = Desk::new();
        desk.configure(&format!("[[window]]\ntitle = \"*\"\ntearing = {tearing}"));
        let mut app = App::new(&mut desk);
        let (opened, window) = app.open(&mut desk);
        if asks {
            let manager: WpTearingControlManagerV1 = app.bind(1);
            let control = manager.get_tearing_control(&opened.surface, &app.queue.handle(), ());
            control.set_presentation_hint(PresentationHint::Async);
            opened.surface.commit();
            app.settle(&mut desk);
        }
        desk.state.set_fullscreen(&window, true);
        let id = Id::from_wayland_resource(&surface_of(&window).unwrap());
        assert_eq!(desk.state.may_tear(1, &id), tearing);
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let is_active = matches!(event, zwp_keyboard_shortcuts_inhibitor_v1::Event::Active);
        seen.is_inhibited.push(is_active);
    }
}

impl Dispatch<XdgToplevelIconManagerV1, ()> for Seen {
    fn event(
        _: &mut Self,
        _: &XdgToplevelIconManagerV1,
        _: xdg_toplevel_icon_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_text_input_v3::Event::Enter { .. } => seen.can_write = true,
            zwp_text_input_v3::Event::Leave { .. } => seen.can_write = false,
            zwp_text_input_v3::Event::CommitString { text: Some(text) } => {
                seen.written.push_str(&text);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_v2::Event::Activate => seen.is_method_active = Some(true),
            zwp_input_method_v2::Event::Deactivate => seen.is_method_active = Some(false),
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore ZwpKeyboardShortcutsInhibitManagerV1);
delegate_noop!(Seen: ignore WpFifoManagerV1);
delegate_noop!(Seen: ignore WpTearingControlManagerV1);
delegate_noop!(Seen: ignore WpTearingControlV1);
delegate_noop!(Seen: ignore WpFifoV1);
delegate_noop!(Seen: ignore WpCommitTimingManagerV1);
delegate_noop!(Seen: ignore WpCommitTimerV1);
delegate_noop!(Seen: ignore WpPointerWarpV1);
delegate_noop!(Seen: ignore WpSinglePixelBufferManagerV1);
delegate_noop!(Seen: ignore XdgToplevelIconV1);
delegate_noop!(Seen: ignore XdgToplevelTagManagerV1);
delegate_noop!(Seen: ignore ZwpTextInputManagerV3);
delegate_noop!(Seen: ignore ZwpInputMethodManagerV2);
