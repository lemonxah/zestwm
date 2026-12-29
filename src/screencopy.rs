use crate::extras::is_trusted;
use crate::capture::{DEPTH, Shot, draw};
use crate::monitors::{Monitor, Name};
use crate::render::Viewer;
use crate::state::State;
use smithay::backend::allocator::{Buffer as _, Fourcc};
use smithay::output::{Output, WeakOutput};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::{
    self, Flags, ZwlrScreencopyFrameV1,
};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_manager_v1::{
    self, ZwlrScreencopyManagerV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::utils::{Buffer, Logical, Physical, Rectangle, Size};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents;
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const VERSION: u32 = 3;
const STILL: Duration = Duration::from_millis(100);
const MOST: usize = 32;
const QUIET: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
struct Memory {
    device: u64,
    number: u64,
    offset: u32,
}

struct Taken {
    monitor: Name,
    memory: Option<Memory>,
    has_pointer: bool,
    drawn: u64,
    at: Instant,
}

#[derive(Clone, Default)]
struct Past(Arc<Mutex<Vec<Taken>>>);

pub struct Offer;
pub struct Manager(Past);
pub struct Picture {
    output: WeakOutput,
    shot: Option<Shot>,
    plane: Option<Fourcc>,
    has_pointer: bool,
    is_used: AtomicBool,
    past: Past,
}

pub(crate) struct Reel {
    past: Past,
    pub(crate) monitor: Name,
    pub(crate) client: Client,
    pub(crate) stream: Option<u64>,
    used: Instant,
}

pub(crate) struct Copy {
    frame: ZwlrScreencopyFrameV1,
    buffer: WlBuffer,
    needs_change: bool,
}

impl Past {
    fn any(&self, is_wanted: impl Fn(&Taken) -> bool) -> bool {
        let past = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        past.iter().any(is_wanted)
    }

    fn is_changed(&self, monitor: &Monitor) -> bool {
        !self.any(|last| last.monitor == monitor.name && last.drawn == monitor.drawn)
    }

    fn keep(&self, new: Taken) {
        let mut past = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        past.retain(|last| last.monitor != new.monitor || last.memory != new.memory);
        if past.len() >= MOST {
            past.remove(0);
        }
        past.push(new);
    }
}

impl Reel {
    fn is_of(&self, past: &Past, monitor: &str) -> bool {
        Arc::ptr_eq(&self.past.0, &past.0) && *self.monitor == *monitor
    }
}

impl Taken {
    fn is_still_good(&self, new: &Self) -> bool {
        self.memory.is_some()
            && self.monitor == new.monitor
            && self.memory == new.memory
            && self.has_pointer == new.has_pointer
            && self.drawn == new.drawn
            && self.at.elapsed() < STILL
    }
}

fn memory_of(buffer: &WlBuffer) -> Option<Memory> {
    let dmabuf = get_dmabuf(buffer).ok()?;
    let handle = dmabuf.handles().next()?.try_clone_to_owned().ok()?;
    let about = File::from(handle).metadata().ok()?;
    Some(Memory {
        device: about.dev(),
        number: about.ino(),
        offset: dmabuf.offsets().next()?,
    })
}

fn whole(monitor: &Monitor) -> Shot {
    let turn = monitor.output.current_transform();
    let size = turn.invert().transform_size(monitor.shown_size());
    Shot::whole(size, monitor.scale(), turn)
}

fn part(monitor: &Monitor, wanted: Rectangle<i32, Logical>) -> Option<Shot> {
    let shot = whole(monitor);
    let shown = monitor.shown_size();
    let inside = wanted.intersection(Rectangle::from_size(monitor.area.size))?;
    let area: Rectangle<i32, Physical> = inside.to_physical_precise_round(shot.scale);
    let area = area.intersection(Rectangle::from_size(shown))?;
    if area.is_empty() {
        return None;
    }
    let area = shot.turn.invert().transform_rect_in(area, &shown);
    let part = Rectangle::new(
        (area.loc.x, area.loc.y).into(),
        (area.size.w, area.size.h).into(),
    );
    Some(Shot { part, ..shot })
}

impl Picture {
    fn monitor<'a>(&self, state: &'a State) -> Option<&'a Monitor> {
        state.monitor_with(&self.output.upgrade()?)
    }

    fn shot_of(&self, monitor: &Monitor) -> Option<Shot> {
        let now = whole(monitor);
        self.shot.filter(|shot| {
            shot.size == now.size
                && shot.turn == now.turn
                && shot.scale.total_cmp(&now.scale).is_eq()
        })
    }

    fn fits(&self, buffer: &WlBuffer) -> bool {
        let Some(shot) = self.shot else {
            return true;
        };
        let size: Size<i32, Buffer> = shot.part.size;
        if let Ok(dmabuf) = get_dmabuf(buffer) {
            return self.plane == Some(dmabuf.format().code) && dmabuf.size() == size;
        }
        with_buffer_contents(buffer, |_, _, about| {
            about.format == Format::Xrgb8888
                && (about.width, about.height) == (size.w, size.h)
                && about.stride >= size.w * DEPTH
        })
        .unwrap_or(false)
    }
}

impl State {
    pub(crate) fn offer_copies(&self) {
        self.display
            .create_global::<Self, ZwlrScreencopyManagerV1, _>(VERSION, Offer);
    }

    fn fill_copy(&mut self, copy: &Copy, picture: &Picture, name: &Name, shot: &Shot) -> bool {
        let done = self.with_renderer(|state, renderer| {
            let monitor = state
                .monitor_named(name)
                .ok_or("there is nothing to capture")?;
            let elements = if picture.has_pointer {
                state.elements(renderer, monitor, Viewer::Picture)
            } else {
                state.scene(renderer, monitor, Viewer::Picture)
            };
            draw(renderer, &copy.buffer, &elements, shot)
        });
        if let Err(error) = &done {
            eprintln!("zestwm: {name}: no picture: {error}");
        }
        done.is_ok()
    }

    fn note_copy(&mut self, past: &Past, monitor: &Name, client: &Client) {
        let mut reels = self.captures.reels.iter();
        let Some(at) = reels.position(|reel| reel.is_of(past, monitor)) else {
            self.captures.reels.push(Reel {
                past: past.clone(),
                monitor: monitor.clone(),
                client: client.clone(),
                stream: None,
                used: Instant::now(),
            });
            return;
        };
        if self.captures.reels[at].stream.is_none() {
            self.captures.reels[at].stream = Some(self.captures.next_stream());
        }
        self.captures.reels[at].used = Instant::now();
    }

    fn drop_quiet_reels(&mut self) {
        let mut reels = std::mem::take(&mut self.captures.reels);
        reels.retain(|reel| {
            let mut pictures = self
                .captures
                .copies
                .iter()
                .filter_map(|copy| copy.frame.data());
            let is_waiting = pictures.any(|picture: &Picture| {
                let monitor = picture.monitor(self);
                monitor.is_some_and(|monitor| reel.is_of(&picture.past, &monitor.name))
            });
            let is_there = self.monitor_named(&reel.monitor).is_some();
            is_there && (is_waiting || reel.used.elapsed() < QUIET)
        });
        self.captures.reels = reels;
    }

    pub(crate) fn take_copies(&mut self) {
        self.drop_quiet_reels();
        for copy in std::mem::take(&mut self.captures.copies) {
            let Some(picture) = copy.frame.data::<Picture>() else {
                continue;
            };
            let known = picture
                .monitor(self)
                .and_then(|monitor| Some((monitor, picture.shot_of(monitor)?)));
            let Some((monitor, shot)) = known.filter(|_| copy.buffer.is_alive()) else {
                copy.frame.failed();
                continue;
            };
            if copy.needs_change && !picture.past.is_changed(monitor) {
                self.captures.copies.push(copy);
                continue;
            }
            let name = monitor.name.clone();
            let new = Taken {
                monitor: name.clone(),
                memory: memory_of(&copy.buffer),
                has_pointer: picture.has_pointer,
                drawn: monitor.drawn,
                at: Instant::now(),
            };
            if !picture.past.any(|last| last.is_still_good(&new)) {
                if !self.fill_copy(&copy, picture, &name, &shot) {
                    copy.frame.failed();
                    continue;
                }
                picture.past.keep(new);
            }
            let mut reels = self.captures.reels.iter_mut();
            if let Some(reel) = reels.find(|reel| reel.is_of(&picture.past, &name)) {
                reel.used = Instant::now();
            }
            let number = |value: i32| u32::try_from(value).unwrap_or_default();
            copy.frame.flags(Flags::empty());
            if copy.needs_change {
                let size = shot.part.size;
                copy.frame.damage(0, 0, number(size.w), number(size.h));
            }
            let now = Duration::from(self.clock.now());
            let seconds = now.as_secs();
            let half = |value: u64| u32::try_from(value & 0xffff_ffff).unwrap_or_default();
            copy.frame
                .ready(half(seconds >> 32), half(seconds), now.subsec_nanos());
        }
    }
}

impl GlobalDispatch2<ZwlrScreencopyManagerV1, State> for Offer {
    fn can_view(&self, client: &Client) -> bool {
        is_trusted(client)
    }

    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwlrScreencopyManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        data.init(manager, Manager(Past::default()));
    }
}

impl Dispatch2<ZwlrScreencopyManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use zwlr_screencopy_manager_v1::Request;
        let (id, pointer, output, wanted) = match request {
            Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (frame, overlay_cursor, output, None),
            Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => {
                let size = (width.max(0), height.max(0)).into();
                let wanted = Rectangle::new((x, y).into(), size);
                (frame, overlay_cursor, output, Some(wanted))
            }
            _ => return,
        };
        let output = Output::from_resource(&output);
        let monitor = output
            .as_ref()
            .and_then(|output| state.monitor_with(output));
        let shot = monitor.and_then(|monitor| match wanted {
            Some(wanted) => part(monitor, wanted),
            None => Some(whole(monitor)),
        });
        let planes = state.captures.planes.iter().filter(|_| wanted.is_none());
        let mut codes = planes
            .flat_map(|planes| &planes.formats)
            .map(|(code, _)| *code);
        let plane = codes.find(|code| *code == Fourcc::Xrgb8888);
        let picture = Picture {
            output: output.map(|output| output.downgrade()).unwrap_or_default(),
            shot,
            plane,
            has_pointer: pointer != 0,
            is_used: AtomicBool::new(false),
            past: self.0.clone(),
        };
        let frame = data.init(id, picture);
        let Some(shot) = shot else {
            frame.failed();
            return;
        };
        let number = |value: i32| u32::try_from(value).unwrap_or_default();
        let (width, height) = (number(shot.part.size.w), number(shot.part.size.h));
        frame.buffer(Format::Xrgb8888, width, height, width * number(DEPTH));
        if frame.version() >= 3 {
            if let Some(code) = plane {
                frame.linux_dmabuf(code as u32, width, height);
            }
            frame.buffer_done();
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, _: &ZwlrScreencopyManagerV1) {
        let reels = &mut state.captures.reels;
        reels.retain(|reel| !Arc::ptr_eq(&reel.past.0, &self.0.0));
    }
}

impl Dispatch2<ZwlrScreencopyFrameV1, State> for Picture {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        use zwlr_screencopy_frame_v1::{Error, Request};
        let (buffer, needs_change) = match request {
            Request::Copy { buffer } => (buffer, false),
            Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if self.is_used.swap(true, Ordering::AcqRel) {
            frame.post_error(Error::AlreadyUsed, "the frame was copied already");
            return;
        }
        if self.shot.is_none() {
            return;
        }
        if !self.fits(&buffer) {
            frame.post_error(Error::InvalidBuffer, "the buffer does not fit the frame");
            return;
        }
        if let Some(name) = self.monitor(state).map(|monitor| monitor.name.clone()) {
            state.note_copy(&self.past, &name, client);
        }
        state.captures.copies.push(Copy {
            frame: frame.clone(),
            buffer,
            needs_change,
        });
    }

    fn destroyed(&self, state: &mut State, _: ClientId, frame: &ZwlrScreencopyFrameV1) {
        state.captures.copies.retain(|copy| copy.frame != *frame);
    }
}
