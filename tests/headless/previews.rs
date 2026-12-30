use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use protocol::zest_preview_manager_v1::ZestPreviewManagerV1;
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

#[allow(
    dead_code,
    missing_docs,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    unsafe_code,
    unused_imports,
    unused_unsafe,
    unused_variables,
    clippy::all
)]
mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols::ext::image_capture_source::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/zest-preview-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocols/zest-preview-v1.xml");
}

#[derive(Default)]
struct Told {
    size: (u32, u32),
    is_ready: bool,
    is_failed: bool,
    is_placed: bool,
    is_closed: bool,
}

pub struct Dialog {
    globals: GlobalList,
    queue: EventQueue<Told>,
    told: Told,
}

struct Film {
    session: ExtImageCopyCaptureSessionV1,
    buffer: WlBuffer,
    file: File,
    size: (u32, u32),
}

impl Dialog {
    pub fn new(session: &Session) -> Self {
        let stream = UnixStream::connect(session.folder.join(&session.display)).unwrap();
        let connection = Connection::from_socket(stream).unwrap();
        let (globals, queue) = registry_queue_init::<Told>(&connection).unwrap();
        Self {
            globals,
            queue,
            told: Told::default(),
        }
    }

    fn settle(&mut self) {
        self.queue.roundtrip(&mut self.told).unwrap();
    }

    fn buffer(&self, (width, height): (u32, u32), colour: [u8; 3]) -> (WlBuffer, File) {
        let own = self.queue.handle();
        let shm: WlShm = self.globals.bind(&own, 1..=1, ()).unwrap();
        let length = u64::from(width * height * 4);
        let file = File::from(memfd_create("picture", MemfdFlags::CLOEXEC).unwrap());
        ftruncate(&file, length).unwrap();
        let [red, green, blue] = colour;
        let pixels = [blue, green, red, 255].repeat((width * height) as usize);
        file.write_all_at(&pixels, 0).unwrap();
        let pool = shm.create_pool(file.as_fd(), length.try_into().unwrap(), &own, ());
        let [across, up] = [width, height].map(u32::cast_signed);
        let buffer = pool.create_buffer(0, across, up, across * 4, Format::Xrgb8888, &own, ());
        (buffer, file)
    }

    pub fn show_panel(&mut self, size: (u32, u32), colour: [u8; 3], layer: Layer) {
        self.show_panel_with(size, colour, layer, KeyboardInteractivity::None, 0);
    }

    pub fn is_told_to_close(&mut self) -> bool {
        self.settle();
        self.told.is_closed
    }

    pub fn show_panel_with(
        &mut self,
        size: (u32, u32),
        colour: [u8; 3],
        layer: Layer,
        keys: KeyboardInteractivity,
        reserved: i32,
    ) {
        let own = self.queue.handle();
        let compositor: WlCompositor = self.globals.bind(&own, 1..=4, ()).unwrap();
        let shell: ZwlrLayerShellV1 = self.globals.bind(&own, 1..=4, ()).unwrap();
        let surface = compositor.create_surface(&own, ());
        let name = "dialog".to_owned();
        let panel = shell.get_layer_surface(&surface, None, layer, name, &own, ());
        panel.set_size(size.0, size.1);
        panel.set_anchor(Anchor::Top);
        panel.set_keyboard_interactivity(keys);
        panel.set_exclusive_zone(reserved);
        surface.commit();
        until("the place of the panel", || {
            self.settle();
            self.told.is_placed.then_some(())
        });
        let (buffer, _) = self.buffer(size, colour);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, size.0.cast_signed(), size.1.cast_signed());
        surface.commit();
        self.settle();
    }

    fn preview(&mut self, within: (u32, u32)) -> Film {
        let own = self.queue.handle();
        let screen: WlOutput = self.globals.bind(&own, 1..=4, ()).unwrap();
        let sources: ExtOutputImageCaptureSourceManagerV1 =
            self.globals.bind(&own, 1..=1, ()).unwrap();
        let previews: ZestPreviewManagerV1 = self.globals.bind(&own, 1..=1, ()).unwrap();
        let captures: ExtImageCopyCaptureManagerV1 = self.globals.bind(&own, 1..=1, ()).unwrap();
        let whole = sources.create_source(&screen, &own, ());
        let small = previews.create_source(&whole, within.0, within.1, &own, ());
        whole.destroy();
        let session = captures.create_session(&small, Options::empty(), &own, ());
        self.settle();
        let size = self.told.size;
        let (buffer, file) = self.buffer(size, [0, 0, 0]);
        Film {
            session,
            buffer,
            file,
            size,
        }
    }

    fn ask(&mut self, film: &Film) {
        let frame = film.session.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(&film.buffer);
        let (width, height) = film.size;
        frame.damage_buffer(0, 0, width.cast_signed(), height.cast_signed());
        self.told.is_ready = false;
        frame.capture();
        self.settle();
    }

    fn wait(&mut self, film: &Film) -> Vec<[u8; 3]> {
        until("the preview", || {
            self.settle();
            assert!(!self.told.is_failed);
            self.told.is_ready.then_some(())
        });
        let mut bytes = vec![0; (film.size.0 * film.size.1 * 4) as usize];
        film.file.read_exact_at(&mut bytes, 0).unwrap();
        let pixels = bytes.as_chunks::<4>().0.iter();
        pixels
            .map(|[blue, green, red, _]| [*red, *green, *blue])
            .collect()
    }
}

#[test]
fn a_preview_is_small_and_does_not_show_the_dialog_that_asks() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let mut first = Window::open(&session.folder, &session.display, ORANGE);
    let mut dialog = Dialog::new(&session);
    dialog.show_panel((600, 300), TEAL, Layer::Overlay);
    until("the window and the panel", || {
        first.settle();
        dialog.settle();
        let picture = session.picture("HEADLESS-1");
        (picture.at(400, 100) == TEAL && picture.at(400, 500) == ORANGE).then_some(())
    });
    let film = dialog.preview((200, 200));
    assert_eq!(film.size, (200, 150));
    dialog.ask(&film);
    assert!(dialog.wait(&film).iter().all(|pixel| *pixel == ORANGE));

    dialog.ask(&film);
    let mut second = Window::open(&session.folder, &session.display, TEAL);
    let half = until("the second window in the preview", || {
        second.settle();
        let pixels = dialog.wait(&film);
        let is_split = pixels[75 * 200 + 50] == ORANGE && pixels[75 * 200 + 150] == TEAL;
        if !is_split {
            dialog.ask(&film);
        }
        is_split.then_some(pixels)
    });
    let count = |colour: [u8; 3]| half.iter().filter(|pixel| **pixel == colour).count();
    assert!(count(ORANGE) > 13_000 && count(TEAL) > 13_000);
    assert_eq!(session.ask("captures"), serde_json::json!([]));
}

#[test]
fn the_shortcut_that_closes_is_for_a_panel_before_the_window_behind_it() {
    let cases = [
        (KeyboardInteractivity::Exclusive, 0, 500, true, false),
        (KeyboardInteractivity::OnDemand, 0, 500, true, false),
        (KeyboardInteractivity::OnDemand, 0, 100, true, true),
        (KeyboardInteractivity::OnDemand, 0, 500, false, true),
        (KeyboardInteractivity::OnDemand, 40, 20, false, true),
        (KeyboardInteractivity::None, 0, 100, false, true),
    ];
    for (keys, reserved, down, closes_panel, takes_focus_back) in cases {
        let Some(session) = Session::start(&["800x600"], PLAIN) else {
            return;
        };
        let mut window = Window::open(&session.folder, &session.display, ORANGE);
        let mut panel = Dialog::new(&session);
        session.ask("input point 400 500");
        panel.show_panel_with((600, 300), TEAL, Layer::Overlay, keys, reserved);
        if takes_focus_back {
            let id = session.ask("clients")[0]["id"].clone();
            session.ask(&format!("dispatch focus {id}"));
        }
        session.ask(&format!("input point 400 {down}"));
        session.ask("input key Super+Q");
        window.settle();
        let told = (panel.is_told_to_close(), window.seen.is_asked_to_close);
        assert_eq!(
            told,
            (closes_panel, !closes_panel),
            "{keys:?} {reserved} {down}"
        );
    }
}

#[test]
fn a_preview_waits_until_something_changes() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let mut dialog = Dialog::new(&session);
    let film = dialog.preview((4000, 4000));
    assert_eq!(film.size, (800, 600));
    dialog.ask(&film);
    dialog.wait(&film);
    dialog.ask(&film);
    std::thread::sleep(std::time::Duration::from_millis(300));
    dialog.settle();
    assert!(!dialog.told.is_ready);
    let mut window = Window::open(&session.folder, &session.display, ORANGE);
    window.settle();
    dialog.wait(&film);
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Told {
    fn event(
        told: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_image_copy_capture_session_v1::Event::BufferSize { width, height } = event {
            told.size = (width, height);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Told {
    fn event(
        told: &mut Self,
        frame: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_frame_v1::Event::Ready => told.is_ready = true,
            ext_image_copy_capture_frame_v1::Event::Failed { .. } => told.is_failed = true,
            _ => return,
        }
        frame.destroy();
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Told {
    fn event(
        told: &mut Self,
        panel: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                panel.ack_configure(serial);
                told.is_placed = true;
            }
            zwlr_layer_surface_v1::Event::Closed => told.is_closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Told {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Told: WlCompositor);
delegate_noop!(Told: ignore WlSurface);
delegate_noop!(Told: ignore WlOutput);
delegate_noop!(Told: ignore WlShm);
delegate_noop!(Told: ignore WlShmPool);
delegate_noop!(Told: ignore WlBuffer);
delegate_noop!(Told: ZwlrLayerShellV1);
delegate_noop!(Told: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Told: ExtImageCaptureSourceV1);
delegate_noop!(Told: ExtImageCopyCaptureManagerV1);
delegate_noop!(Told: ZestPreviewManagerV1);
