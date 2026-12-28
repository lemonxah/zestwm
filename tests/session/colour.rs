use crate::client::{App, Colours, Desk, Seen};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Error, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::{
    self, WpImageDescriptionCreatorParamsV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::{
    self, WpImageDescriptionInfoV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{
    self, WpImageDescriptionV1,
};

fn manager(app: &App) -> WpColorManagerV1 {
    let own = app.queue.handle();
    let registry: WlRegistry = app.connection.display().get_registry(&own, ());
    let wanted = WpColorManagerV1::interface().name;
    let mut globals = app.seen.globals.iter();
    let (name, ..) = globals
        .find(|(_, interface, _)| interface == wanted)
        .unwrap();
    registry.bind(*name, 2, &own, ())
}

fn problem(desk: &mut Desk, app: &mut App) -> u32 {
    for _ in 0..6 {
        let _ = app.connection.flush();
        desk.turn();
        if let Some(guard) = app.connection.prepare_read() {
            let _ = guard.read();
        }
        let _ = app.queue.dispatch_pending(&mut app.seen);
    }
    app.connection.protocol_error().unwrap().code
}

fn hdr10(app: &App, manager: &WpColorManagerV1) -> WpImageDescriptionV1 {
    let own = app.queue.handle();
    let creator = manager.create_parametric_creator(&own, ());
    creator.set_tf_named(TransferFunction::St2084Pq);
    creator.set_primaries_named(Primaries::Bt2020);
    creator.set_mastering_luminance(50, 1000);
    creator.create(&own, ())
}

#[test]
fn a_window_learns_the_colours_of_its_screen() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, _) = app.open(&mut desk);
    let own = app.queue.handle();
    let feedback = manager(&app).get_surface_feedback(&opened.surface, &own, ());
    let preferred = feedback.get_preferred(&own, ());
    app.settle(&mut desk);
    assert!(app.seen.colours.is_ready);
    preferred.get_information(&own, ());
    app.settle(&mut desk);
    let told = &app.seen.colours;
    assert!(told.is_told);
    assert_eq!(told.curve, Some(TransferFunction::Gamma22));
    assert_eq!((told.primaries, told.white), (Some(Primaries::Srgb), 80));
}

#[test]
fn hdr_colours_are_taken_once_for_each_window() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let (opened, window) = app.open(&mut desk);
    let area = desk.area(&window);
    let own = app.queue.handle();
    let manager = manager(&app);
    let wanted = hdr10(&app, &manager);
    app.settle(&mut desk);
    assert!(app.seen.colours.is_ready);
    let colours = manager.get_surface(&opened.surface, &own, ());
    colours.set_image_description(&wanted, RenderIntent::Perceptual);
    wanted.destroy();
    app.redraw(&mut desk, &opened);
    assert_eq!(desk.area(&window), area);
    colours.destroy();
    let again = manager.get_surface(&opened.surface, &own, ());
    app.settle(&mut desk);
    assert!(again.is_alive());
    manager.get_surface(&opened.surface, &own, ());
    let code = problem(&mut desk, &mut app);
    assert_eq!(code, u32::from(Error::SurfaceExists));
}

#[test]
fn colours_that_are_not_complete_are_refused() {
    let mut desk = Desk::new();
    let mut app = App::new(&mut desk);
    let own = app.queue.handle();
    let creator = manager(&app).create_parametric_creator(&own, ());
    creator.set_tf_named(TransferFunction::St2084Pq);
    creator.create(&own, ());
    let code = problem(&mut desk, &mut app);
    let wanted = wp_image_description_creator_params_v1::Error::IncompleteSet;
    assert_eq!(code, u32::from(wanted));
    let mut app = App::new(&mut desk);
    let own = app.queue.handle();
    let manager = manager(&app);
    hdr10(&app, &manager).get_information(&own, ());
    let code = problem(&mut desk, &mut app);
    let wanted = wp_image_description_v1::Error::NoInformation;
    assert_eq!(code, u32::from(wanted));
}

impl Dispatch<WpImageDescriptionV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WpImageDescriptionV1,
        event: wp_image_description_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_image_description_v1::Event::Ready2 { identity_lo, .. } = event {
            assert!(identity_lo > 0);
            seen.colours = Colours {
                is_ready: true,
                ..Colours::default()
            };
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WpImageDescriptionInfoV1,
        event: wp_image_description_info_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wp_image_description_info_v1::Event;
        let told = &mut seen.colours;
        match event {
            Event::TfNamed { tf } => told.curve = tf.into_result().ok(),
            Event::PrimariesNamed { primaries } => told.primaries = primaries.into_result().ok(),
            Event::Luminances { reference_lum, .. } => told.white = reference_lum,
            Event::Done => told.is_told = true,
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore WpColorManagerV1);
delegate_noop!(Seen: ignore WpColorManagementSurfaceFeedbackV1);
delegate_noop!(Seen: WpColorManagementSurfaceV1);
delegate_noop!(Seen: WpImageDescriptionCreatorParamsV1);
