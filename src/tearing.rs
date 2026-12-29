use crate::graphics::Feedback;
use crate::render::Element;
use crate::state::State;
use crate::text;
use crate::windows::surface_of;
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::drm::gbm::{GbmFramebuffer, framebuffer_from_wayland_buffer};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd};
use smithay::backend::renderer::element::{
    Element as Drawable, Id, RenderElement, RenderElementPresentationState, RenderElementState,
    RenderElementStates, UnderlyingStorage,
};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::Buffer;
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{AtomicCommitFlags, Device as _, plane, property};
use smithay::reexports::wayland_protocols::wp::tearing_control::v1::server::wp_tearing_control_manager_v1::{
    self, WpTearingControlManagerV1,
};
use smithay::reexports::wayland_protocols::wp::tearing_control::v1::server::wp_tearing_control_v1::{
    self, PresentationHint, WpTearingControlV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, New, Resource, WEnum, Weak,
};
use smithay::utils::{Physical, Rectangle, Size, Transform};
use smithay::wayland::compositor::{
    Cacheable, SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::collections::HashMap;
use std::os::fd::AsFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

const VERSION: u32 = 1;
const PICTURE: &str = "FB_ID";
const FLIPS_AT_ONCE: u64 = 0x15;

pub(crate) struct Offer;
pub(crate) struct Manager;
pub(crate) struct Control(Weak<WlSurface>);

#[derive(Default)]
struct HasControl(AtomicBool);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Hint {
    is_async: bool,
}

impl Cacheable for Hint {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

struct Held {
    _picture: Rc<GbmFramebuffer>,
    _buffer: Buffer,
    feedback: Feedback,
}

pub(crate) struct Direct {
    plane: plane::Handle,
    property: property::Handle,
    shown: Option<Held>,
    coming: Option<Held>,
    known: Vec<(Weak<WlBuffer>, Rc<GbmFramebuffer>)>,
    is_leaving: bool,
}

pub(crate) fn can_tear(device: &DrmDevice) -> bool {
    device.is_atomic()
        && drm_ffi::get_capability(device.as_fd(), FLIPS_AT_ONCE).is_ok_and(|told| told.value == 1)
}

fn wants_tearing(states: &SurfaceData) -> bool {
    states.cached_state.has::<Hint>() && states.cached_state.get::<Hint>().current().is_async
}

pub(crate) fn whole_picture(
    renderer: &mut GlesRenderer,
    elements: &[Element],
    size: Size<i32, Physical>,
    scale: f64,
) -> Option<(Id, Buffer)> {
    let (first, rest) = elements.split_first()?;
    let (whole, source) = (Rectangle::from_size(size), first.src());
    let regions = first.opaque_regions(scale.into());
    let covers = rest.is_empty() || regions.iter().any(|region| region.contains_rect(whole));
    let fits = covers
        && first.geometry(scale.into()) == whole
        && (source.loc.x, source.loc.y) == (0.0, 0.0)
        && (source.size.w, source.size.h) == (size.w.into(), size.h.into())
        && first.transform() == Transform::Normal
        && first.alpha() >= 1.0;
    let Some(UnderlyingStorage::Wayland(buffer)) = first.underlying_storage(renderer) else {
        return None;
    };
    fits.then(|| (first.id().clone(), buffer.clone()))
}

pub(crate) fn told(id: Id, size: Size<i32, Physical>) -> RenderElementStates {
    let state = RenderElementState {
        visible_area: usize::try_from(size.w * size.h).unwrap_or_default(),
        presentation_state: RenderElementPresentationState::ZeroCopy,
        needs_capture: false,
    };
    RenderElementStates {
        states: HashMap::from([(id, state)]),
    }
}

impl Direct {
    pub fn on(device: &DrmDevice, plane: plane::Handle) -> Option<Self> {
        let mut names = device.get_properties(plane).ok()?.into_iter();
        let (property, _) = names.find(|(id, _)| {
            let info = device.get_property(*id);
            info.is_ok_and(|info| info.name().to_str() == Ok(PICTURE))
        })?;
        Some(Self {
            plane,
            property,
            shown: None,
            coming: None,
            known: Vec::new(),
            is_leaving: false,
        })
    }

    fn picture_of(
        &mut self,
        memory: &GbmDevice<DrmDeviceFd>,
        device: &DrmDevice,
        buffer: &Buffer,
    ) -> Result<Rc<GbmFramebuffer>, String> {
        self.known.retain(|(known, _)| known.is_alive());
        let known = self.known.iter().find(|(known, _)| *known == **buffer);
        if let Some((_, picture)) = known {
            return Ok(picture.clone());
        }
        let picture = framebuffer_from_wayland_buffer(device.device_fd(), memory, buffer, true)
            .map_err(text)?
            .ok_or("the picture is not in the memory of the graphics card")?;
        let picture = Rc::new(picture);
        self.known.push((buffer.downgrade(), picture.clone()));
        Ok(picture)
    }

    pub fn show(
        &mut self,
        memory: &GbmDevice<DrmDeviceFd>,
        device: &DrmDevice,
        buffer: Buffer,
        feedback: Feedback,
    ) -> Result<(), String> {
        let picture = self.picture_of(memory, device, &buffer)?;
        let mut request = AtomicModeReq::new();
        let handle = *(*picture).as_ref();
        let value = property::Value::Framebuffer(Some(handle));
        request.add_property(self.plane, self.property, value);
        let mut flags = AtomicCommitFlags::PAGE_FLIP_EVENT | AtomicCommitFlags::NONBLOCK;
        if self.shown.is_some() {
            flags |= AtomicCommitFlags::PAGE_FLIP_ASYNC;
        }
        device.atomic_commit(flags, request).map_err(text)?;
        self.coming = Some(Held {
            _picture: picture,
            _buffer: buffer,
            feedback,
        });
        Ok(())
    }

    pub fn is_shown(&mut self) -> Option<Feedback> {
        let mut coming = self.coming.take_if(|_| !self.is_leaving)?;
        let feedback = coming.feedback.take();
        self.shown = Some(coming);
        Some(feedback)
    }

    pub fn tears(&self) -> bool {
        self.shown.is_some() && !self.is_leaving
    }

    pub fn leave(&mut self) {
        self.is_leaving = true;
    }

    pub fn is_leaving(&self) -> bool {
        self.is_leaving
    }
}

impl State {
    pub fn may_tear(&self, space: u32, id: &Id) -> bool {
        let Some(pane) = self.fullscreen_in(space).filter(|_| !self.is_locked()) else {
            return false;
        };
        let Some(root) = surface_of(&pane.window) else {
            return false;
        };
        let mut is_asked = false;
        with_surface_tree_downward(
            &root,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, states, ()| {
                is_asked |= Id::from_wayland_resource(surface) == *id
                    && pane.rule.tearing.unwrap_or_else(|| wants_tearing(states));
            },
            |_, _, ()| true,
        );
        is_asked
    }

    pub(crate) fn offer_tearing(&self) {
        self.display
            .create_global::<Self, WpTearingControlManagerV1, _>(VERSION, Offer);
    }
}

impl GlobalDispatch2<WpTearingControlManagerV1, State> for Offer {
    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WpTearingControlManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        data.init(manager, Manager);
    }
}

impl Dispatch2<WpTearingControlManagerV1, State> for Manager {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        manager: &WpTearingControlManagerV1,
        request: wp_tearing_control_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        let wp_tearing_control_manager_v1::Request::GetTearingControl { id, surface } = request
        else {
            return;
        };
        let has_one = with_states(&surface, |states| {
            let own = states
                .data_map
                .get_or_insert_threadsafe(HasControl::default);
            own.0.swap(true, Ordering::Relaxed)
        });
        data.init(id, Control(surface.downgrade()));
        if has_one {
            manager.post_error(
                wp_tearing_control_manager_v1::Error::TearingControlExists,
                "the surface already has a tearing control",
            );
        }
    }
}

impl Control {
    fn ask(&self, is_async: bool) {
        if let Ok(surface) = self.0.upgrade() {
            with_states(&surface, |states| {
                states.cached_state.get::<Hint>().pending().is_async = is_async;
            });
        }
    }
}

impl Dispatch2<WpTearingControlV1, State> for Control {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &WpTearingControlV1,
        request: wp_tearing_control_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if let wp_tearing_control_v1::Request::SetPresentationHint { hint } = request {
            self.ask(hint == WEnum::Value(PresentationHint::Async));
        }
    }

    fn destroyed(&self, _: &mut State, _: ClientId, _: &WpTearingControlV1) {
        self.ask(false);
        if let Ok(surface) = self.0.upgrade() {
            with_states(&surface, |states| {
                if let Some(own) = states.data_map.get::<HasControl>() {
                    own.0.store(false, Ordering::Relaxed);
                }
            });
        }
    }
}
