use crate::session::{Session, until};
use crate::window::Window;
use crate::{ORANGE, PLAIN, TEAL};
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, ExtForeignToplevelListV1,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};

#[derive(Default)]
struct Told {
    windows: Vec<(ExtForeignToplevelHandleV1, String)>,
    size: (u32, u32),
    is_ready: bool,
    is_failed: bool,
}

struct Camera {
    globals: GlobalList,
    queue: EventQueue<Told>,
    told: Told,
}

struct Photo {
    size: (u32, u32),
    bytes: Vec<u8>,
}

impl Photo {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let at = usize::try_from((y * self.size.0 + x) * 4).unwrap();
        [self.bytes[at + 2], self.bytes[at + 1], self.bytes[at]]
    }
}

impl Camera {
    fn new(session: &Session) -> Self {
        let stream = UnixStream::connect(session.folder.join(&session.display)).unwrap();
        let connection = Connection::from_socket(stream).unwrap();
        let (globals, mut queue) = registry_queue_init::<Told>(&connection).unwrap();
        let own = queue.handle();
        let _: ExtForeignToplevelListV1 = globals.bind(&own, 1..=1, ()).unwrap();
        let mut told = Told::default();
        for _ in 0..2 {
            queue.roundtrip(&mut told).unwrap();
        }
        Self {
            globals,
            queue,
            told,
        }
    }

    fn photo(&mut self, identifier: &str, options: Options) -> Photo {
        let own = self.queue.handle();
        let shm: WlShm = self.globals.bind(&own, 1..=1, ()).unwrap();
        let sources: ExtForeignToplevelImageCaptureSourceManagerV1 =
            self.globals.bind(&own, 1..=1, ()).unwrap();
        let captures: ExtImageCopyCaptureManagerV1 = self.globals.bind(&own, 1..=1, ()).unwrap();
        let mut windows = self.told.windows.iter();
        let (window, _) = windows.find(|(_, known)| known == identifier).unwrap();
        let source = sources.create_source(window, &own, ());
        let session = captures.create_session(&source, options, &own, ());
        self.queue.roundtrip(&mut self.told).unwrap();
        let (width, height) = self.told.size;
        let length = u64::from(width * height * 4);
        let file = memfd_create("photo", MemfdFlags::CLOEXEC).unwrap();
        ftruncate(&file, length).unwrap();
        let pool = shm.create_pool(file.as_fd(), length.try_into().unwrap(), &own, ());
        let [across, up] = [width, height].map(u32::cast_signed);
        let buffer = pool.create_buffer(0, across, up, across * 4, Format::Xrgb8888, &own, ());
        let frame = session.create_frame(&own, ());
        frame.attach_buffer(&buffer);
        frame.damage_buffer(0, 0, across, up);
        self.told.is_ready = false;
        frame.capture();
        until("the picture of the window", || {
            self.queue.roundtrip(&mut self.told).unwrap();
            assert!(!self.told.is_failed);
            self.told.is_ready.then_some(())
        });
        frame.destroy();
        session.destroy();
        let mut bytes = vec![0; length.try_into().unwrap()];
        File::from(file).read_exact_at(&mut bytes, 0).unwrap();
        Photo {
            size: (width, height),
            bytes,
        }
    }
}

#[test]
fn a_captured_window_has_the_pointer_only_when_it_is_over_it() {
    let Some(session) = Session::start(&["800x600"], PLAIN) else {
        return;
    };
    let mut first = Window::open(&session.folder, &session.display, ORANGE);
    let mut second = Window::open(&session.folder, &session.display, TEAL);
    until("two windows", || {
        first.settle();
        second.settle();
        let picture = session.picture("HEADLESS-1");
        (picture.at(200, 150) == ORANGE && picture.at(600, 150) == TEAL).then_some(())
    });
    let clients = session.ask("clients");
    let left = clients
        .as_array()
        .unwrap()
        .iter()
        .find(|window| window["x"] == 0)
        .unwrap();
    let left = left["identifier"].as_str().unwrap();
    let mut camera = Camera::new(&session);
    let mut spots = |options: Options| {
        let photo = camera.photo(left, options);
        let (width, height) = photo.size;
        let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let other: Vec<(u32, u32)> = all.filter(|(x, y)| photo.at(*x, *y) != ORANGE).collect();
        other
    };
    session.ask("input point 100 300");
    assert!(spots(Options::empty()).is_empty());
    let pointer = spots(Options::PaintCursors);
    assert!(!pointer.is_empty());
    let is_near = |(x, y): &(u32, u32)| x.abs_diff(100) < 64 && y.abs_diff(300) < 64;
    assert!(pointer.iter().all(is_near));
    session.ask("input point 600 300");
    assert!(spots(Options::PaintCursors).is_empty());
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Told {
    fn event(
        told: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            told.windows.push((toplevel, String::new()));
        }
    }

    event_created_child!(Told, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Told {
    fn event(
        told: &mut Self,
        window: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } = event
            && let Some((_, known)) = told.windows.iter_mut().find(|(known, _)| known == window)
        {
            *known = identifier;
        }
    }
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
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_frame_v1::Event::Ready => told.is_ready = true,
            ext_image_copy_capture_frame_v1::Event::Failed { .. } => told.is_failed = true,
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

delegate_noop!(Told: ignore WlShm);
delegate_noop!(Told: ignore WlShmPool);
delegate_noop!(Told: ignore WlBuffer);
delegate_noop!(Told: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Told: ExtImageCaptureSourceV1);
delegate_noop!(Told: ExtImageCopyCaptureManagerV1);
