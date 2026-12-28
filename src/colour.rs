use crate::effects::Light;
use crate::hdr::{BRIGHTEST, BT709, BT2020, Content, Curve, Glow, Primaries, USUAL_WHITE};
use crate::monitors::Monitor;
use crate::state::{State, root};
use smithay::backend::renderer::element::Id;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_color_management_output_v1::{
    self, WpColorManagementOutputV1,
};
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_color_management_surface_feedback_v1::{
    self, WpColorManagementSurfaceFeedbackV1,
};
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_color_management_surface_v1::{
    self, WpColorManagementSurfaceV1,
};
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::{
    self, Feature, Primaries as Named, RenderIntent, TransferFunction, WpColorManagerV1,
};
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_creator_icc_v1::WpImageDescriptionCreatorIccV1;
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_creator_params_v1::{
    self, WpImageDescriptionCreatorParamsV1,
};
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_info_v1::WpImageDescriptionInfoV1;
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_reference_v1::WpImageDescriptionReferenceV1;
use smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_v1::{
    self, Cause, WpImageDescriptionV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, New, Resource, WEnum, Weak,
};
use smithay::wayland::compositor::{Cacheable, SurfaceData, TraversalAction, with_states, with_surface_tree_downward};
use smithay::utils::IsAlive;
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

const VERSION: u32 = 2;
const MILLION: f64 = 1_000_000.0;
const FEATURES: [Feature; 7] = [
    Feature::Parametric,
    Feature::SetPrimaries,
    Feature::SetTfPower,
    Feature::SetLuminances,
    Feature::SetMasteringDisplayPrimaries,
    Feature::ExtendedTargetVolume,
    Feature::WindowsScrgb,
];
const CURVES: [TransferFunction; 5] = [
    TransferFunction::Bt1886,
    TransferFunction::Gamma22,
    TransferFunction::ExtLinear,
    TransferFunction::Srgb,
    TransferFunction::St2084Pq,
];
const D65: [f64; 2] = [0.3127, 0.329];
const COLOURS: [(Named, Primaries); 7] = [
    (Named::Srgb, BT709),
    (Named::Bt2020, BT2020),
    (
        Named::DisplayP3,
        [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], D65],
    ),
    (
        Named::DciP3,
        [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.314, 0.351]],
    ),
    (
        Named::AdobeRgb,
        [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06], D65],
    ),
    (Named::Pal, [[0.64, 0.33], [0.29, 0.6], [0.15, 0.06], D65]),
    (
        Named::Ntsc,
        [[0.63, 0.34], [0.31, 0.595], [0.155, 0.07], D65],
    ),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Transfer {
    Named(TransferFunction),
    Power(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    darkest: f64,
    brightest: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Description {
    transfer: Transfer,
    named: Option<Named>,
    primaries: Primaries,
    range: Range,
    white: f64,
    target: Primaries,
    target_range: Range,
    brightest_pixel: Option<u32>,
    brightest_frame: Option<u32>,
    is_windows: bool,
}

#[derive(Default)]
struct Wanted {
    transfer: Option<Transfer>,
    primaries: Option<(Option<Named>, Primaries)>,
    range: Option<(Range, f64)>,
    target: Option<Primaries>,
    target_range: Option<Range>,
    brightest_pixel: Option<u32>,
    brightest_frame: Option<u32>,
}

#[derive(Clone, Default)]
pub(crate) struct Tint(Option<Arc<Description>>);

#[derive(Default)]
struct HasTint(AtomicBool);

pub struct Manager;
pub struct OfOutput(Option<Output>);
pub struct OfSurface(Weak<WlSurface>);
pub struct Feedback(Weak<WlSurface>);
pub struct Creator(Mutex<Wanted>);
pub struct Made {
    description: Option<Arc<Description>>,
    is_told: bool,
}

#[derive(Default)]
pub(crate) struct Colours {
    count: u64,
    known: Vec<(Arc<Description>, u64)>,
    outputs: Vec<(WpColorManagementOutputV1, Output, u64)>,
    surfaces: Vec<(WpColorManagementSurfaceFeedbackV1, Weak<WlSurface>, u64)>,
}

impl Cacheable for Tint {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

fn millionths(primaries: Primaries) -> [i32; 8] {
    #[allow(clippy::cast_possible_truncation)]
    std::array::from_fn(|at| (primaries[at / 2][at % 2] * MILLION).round() as i32)
}

fn read(numbers: [i32; 8]) -> Primaries {
    std::array::from_fn(|at| {
        [
            f64::from(numbers[at * 2]) / MILLION,
            f64::from(numbers[at * 2 + 1]) / MILLION,
        ]
    })
}

fn is_real(primaries: &Primaries) -> bool {
    let [red, green, blue, white] = primaries;
    let area = (green[0] - red[0]) * (blue[1] - red[1]) - (green[1] - red[1]) * (blue[0] - red[0]);
    area.abs() > 1e-4 && white[1] > 1e-3
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(number: f64) -> u32 {
    number.round() as u32
}

fn halves(number: u64) -> (u32, u32) {
    let [high, low] = [number >> 32, number & 0xffff_ffff];
    (
        u32::try_from(high).unwrap_or_default(),
        u32::try_from(low).unwrap_or_default(),
    )
}

impl Transfer {
    fn usual(self) -> (Range, f64) {
        let (darkest, brightest, white) = match self {
            Self::Named(TransferFunction::St2084Pq) => (0.005, BRIGHTEST, USUAL_WHITE),
            Self::Named(TransferFunction::Bt1886) => (0.01, 100.0, 100.0),
            _ => (0.2, 80.0, 80.0),
        };
        (Range { darkest, brightest }, white)
    }

    fn curve(self) -> Curve {
        match self {
            Self::Named(TransferFunction::St2084Pq) => Curve::Pq,
            Self::Named(TransferFunction::ExtLinear) => Curve::Linear,
            Self::Named(TransferFunction::Bt1886) => Curve::Power(2.4),
            Self::Named(_) => Curve::Power(2.2),
            Self::Power(power) => Curve::Power(f64::from(power) / 10_000.0),
        }
    }
}

impl Wanted {
    fn finish(self) -> Option<Description> {
        let transfer = self.transfer?;
        let (named, primaries) = self.primaries?;
        let (mut range, white) = self.range.unwrap_or_else(|| transfer.usual());
        if transfer.curve() == Curve::Pq {
            range.brightest = range.darkest + BRIGHTEST;
        }
        Some(Description {
            transfer,
            named,
            primaries,
            range,
            white,
            target: self.target.unwrap_or(primaries),
            target_range: self.target_range.unwrap_or(range),
            brightest_pixel: self.brightest_pixel,
            brightest_frame: self.brightest_frame,
            is_windows: false,
        })
    }
}

impl Description {
    fn plain() -> Self {
        let transfer = Transfer::Named(TransferFunction::Gamma22);
        let (range, white) = transfer.usual();
        Self {
            transfer,
            named: Some(Named::Srgb),
            primaries: BT709,
            range,
            white,
            target: BT709,
            target_range: range,
            brightest_pixel: None,
            brightest_frame: None,
            is_windows: false,
        }
    }

    fn windows() -> Self {
        Self {
            transfer: Transfer::Named(TransferFunction::ExtLinear),
            white: USUAL_WHITE,
            target: BT2020,
            target_range: Range {
                darkest: 0.0,
                brightest: BRIGHTEST,
            },
            is_windows: true,
            ..Self::plain()
        }
    }

    fn of(glow: Glow) -> Self {
        let panel = glow.panel;
        let range = Range {
            darkest: 0.0,
            brightest: BRIGHTEST,
        };
        Self {
            transfer: Transfer::Named(TransferFunction::St2084Pq),
            named: Some(Named::Bt2020),
            primaries: BT2020,
            range,
            white: glow.white,
            target: panel.primaries,
            target_range: Range {
                darkest: panel.darkest,
                brightest: panel.peak,
            },
            brightest_pixel: Some(whole(panel.peak)),
            brightest_frame: Some(whole(panel.average)),
            is_windows: false,
        }
    }

    fn content(&self) -> Option<Content> {
        let curve = self.transfer.curve();
        let is_plain = self.primaries == BT709
            && curve == Curve::Power(2.2)
            && (self.range.brightest - self.white).abs() < 1.0;
        if is_plain {
            return None;
        }
        let peak = self
            .brightest_pixel
            .filter(|peak| *peak > 0)
            .map_or(self.target_range.brightest, f64::from);
        Some(Content {
            curve,
            primaries: self.primaries,
            unit: if curve == Curve::Pq {
                BRIGHTEST
            } else {
                self.range.brightest
            },
            white: self.white,
            peak,
            is_absolute: curve == Curve::Pq || self.is_windows,
        })
    }

    fn tell(&self, info: &WpImageDescriptionInfoV1) {
        let [rx, ry, gx, gy, bx, by, wx, wy] = millionths(self.primaries);
        info.primaries(rx, ry, gx, gy, bx, by, wx, wy);
        if let Some(named) = self.named {
            info.primaries_named(named);
        }
        match self.transfer {
            Transfer::Named(name) => info.tf_named(name),
            Transfer::Power(power) => info.tf_power(power),
        }
        let dark = |range: Range| whole(range.darkest * 10_000.0);
        info.luminances(
            dark(self.range),
            whole(self.range.brightest),
            whole(self.white),
        );
        let [rx, ry, gx, gy, bx, by, wx, wy] = millionths(self.target);
        info.target_primaries(rx, ry, gx, gy, bx, by, wx, wy);
        info.target_luminance(dark(self.target_range), whole(self.target_range.brightest));
        if let Some(peak) = self.brightest_pixel {
            info.target_max_cll(peak);
        }
        if let Some(peak) = self.brightest_frame {
            info.target_max_fall(peak);
        }
        info.done();
    }
}

fn content_of(states: &SurfaceData) -> Option<Content> {
    let mut tint = states.cached_state.get::<Tint>();
    tint.current().0.as_ref()?.content()
}

pub(crate) fn lights_of(
    surface: &WlSurface,
    glow: Option<Glow>,
    is_kept: bool,
) -> Vec<(Id, Light)> {
    let mut lights = Vec::new();
    let mut add = |surface: &WlSurface, states: &SurfaceData| {
        if let Some(content) = content_of(states) {
            let light = content.light(glow, is_kept);
            lights.push((Id::from_wayland_resource(surface), light));
        }
    };
    if surface.alive() {
        with_surface_tree_downward(
            surface,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, states, ()| add(surface, states),
            |_, _, ()| true,
        );
    } else {
        with_states(surface, |states| add(surface, states));
    }
    lights
}

impl Colours {
    fn identity(&mut self, wanted: Description) -> (Arc<Description>, u64) {
        if let Some((known, number)) = self.known.iter().find(|(known, _)| **known == wanted) {
            return (known.clone(), *number);
        }
        self.count += 1;
        let new = Arc::new(wanted);
        self.known.push((new.clone(), self.count));
        (new, self.count)
    }
}

impl State {
    pub(crate) fn offer_colours(&self) {
        self.display
            .create_global::<Self, WpColorManagerV1, _>(VERSION, Manager);
    }

    fn colours_of(monitor: &Monitor) -> Description {
        monitor
            .glow
            .map_or_else(Description::plain, Description::of)
    }

    fn wanted_by(&mut self, surface: &Weak<WlSurface>) -> (Arc<Description>, u64) {
        let root = surface.upgrade().ok().map(|surface| root(&surface));
        let own = root.and_then(|root| {
            if let Some(pane) = self.pane_of(&root) {
                return Some(self.monitor_of(pane.space));
            }
            let (_, name) = self.panel_of(&root)?;
            self.monitor_named(&name)
        });
        let wanted = Self::colours_of(own.unwrap_or_else(|| self.active_monitor()));
        self.colours.identity(wanted)
    }

    fn colours_on(&mut self, output: &Output) -> Option<(Arc<Description>, u64)> {
        let wanted = Self::colours_of(self.monitor_with(output)?);
        Some(self.colours.identity(wanted))
    }

    pub(crate) fn set_glow(&mut self, name: &str, glow: Option<Glow>) {
        let Some(monitor) = self.monitor_mut(name).filter(|own| own.glow != glow) else {
            return;
        };
        monitor.glow = glow;
        self.tell_colours();
    }

    pub(crate) fn tell_colours(&mut self) {
        if self.colours.surfaces.is_empty() && self.colours.outputs.is_empty() {
            return;
        }
        for at in 0..self.colours.outputs.len() {
            let output = self.colours.outputs[at].1.clone();
            let Some((_, number)) = self.colours_on(&output) else {
                continue;
            };
            let (object, _, told) = &mut self.colours.outputs[at];
            if std::mem::replace(told, number) != number {
                object.image_description_changed();
            }
        }
        for at in 0..self.colours.surfaces.len() {
            let surface = self.colours.surfaces[at].1.clone();
            let (_, number) = self.wanted_by(&surface);
            let (object, _, told) = &mut self.colours.surfaces[at];
            if std::mem::replace(told, number) != number {
                let (high, low) = halves(number);
                if object.version() >= 2 {
                    object.preferred_changed2(high, low);
                } else {
                    object.preferred_changed(low);
                }
            }
        }
    }

    fn give(
        &mut self,
        id: New<WpImageDescriptionV1>,
        wanted: Option<(Arc<Description>, u64)>,
        is_told: bool,
        data: &mut DataInit<'_, Self>,
    ) {
        let (description, number) = wanted.unzip();
        let made = data.init(
            id,
            Made {
                description,
                is_told,
            },
        );
        match number.map(halves) {
            Some((high, low)) if made.version() >= 2 => made.ready2(high, low),
            Some((_, low)) => made.ready(low),
            None => made.failed(Cause::NoOutput, "the screen is gone".into()),
        }
    }

    fn give_new(
        &mut self,
        id: New<WpImageDescriptionV1>,
        description: Description,
        data: &mut DataInit<'_, Self>,
    ) {
        self.colours.count += 1;
        let number = self.colours.count;
        self.give(id, Some((Arc::new(description), number)), false, data);
    }
}

impl GlobalDispatch2<WpColorManagerV1, State> for Manager {
    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WpColorManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        let manager = data.init(manager, Self);
        manager.supported_intent(RenderIntent::Perceptual);
        manager.supported_intent(RenderIntent::Relative);
        for feature in FEATURES {
            manager.supported_feature(feature);
        }
        for curve in CURVES {
            manager.supported_tf_named(curve);
        }
        if manager.version() >= 2 {
            manager.supported_tf_named(TransferFunction::CompoundPower24);
        }
        for (name, _) in COLOURS {
            manager.supported_primaries_named(name);
        }
        manager.done();
    }
}

impl Dispatch2<WpColorManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        manager: &WpColorManagerV1,
        request: wp_color_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use wp_color_manager_v1::Request;
        match request {
            Request::GetOutput { id, output } => {
                let output = Output::from_resource(&output);
                let object = data.init(id, OfOutput(output.clone()));
                if let Some(output) = output {
                    let number = state.colours_on(&output).map_or(0, |(_, number)| number);
                    state.colours.outputs.push((object, output, number));
                }
            }
            Request::GetSurface { id, surface } => {
                let is_taken = with_states(&surface, |states| {
                    let mark = states.data_map.get_or_insert_threadsafe(HasTint::default);
                    mark.0.swap(true, Ordering::AcqRel)
                });
                if is_taken {
                    manager.post_error(
                        wp_color_manager_v1::Error::SurfaceExists,
                        "the surface has colour management already",
                    );
                    return;
                }
                data.init(id, OfSurface(surface.downgrade()));
            }
            Request::GetSurfaceFeedback { id, surface } => {
                let surface = surface.downgrade();
                let object = data.init(id, Feedback(surface.clone()));
                let (_, number) = state.wanted_by(&surface);
                state.colours.surfaces.push((object, surface, number));
            }
            Request::CreateIccCreator { obj } => {
                data.init(obj, Manager);
                manager.post_error(
                    wp_color_manager_v1::Error::UnsupportedFeature,
                    "ICC profiles are not supported",
                );
            }
            Request::CreateParametricCreator { obj } => {
                data.init(obj, Creator(Mutex::default()));
            }
            Request::CreateWindowsScrgb { image_description } => {
                state.give_new(image_description, Description::windows(), data);
            }
            Request::GetImageDescription {
                image_description, ..
            } => state.give(image_description, None, false, data),
            _ => {}
        }
    }
}

impl Dispatch2<WpImageDescriptionCreatorIccV1, State> for Manager {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &WpImageDescriptionCreatorIccV1,
        _: <WpImageDescriptionCreatorIccV1 as Resource>::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<WpImageDescriptionReferenceV1, State> for Manager {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &WpImageDescriptionReferenceV1,
        _: <WpImageDescriptionReferenceV1 as Resource>::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<WpImageDescriptionInfoV1, State> for Manager {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &WpImageDescriptionInfoV1,
        _: <WpImageDescriptionInfoV1 as Resource>::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<WpColorManagementOutputV1, State> for OfOutput {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &WpColorManagementOutputV1,
        request: wp_color_management_output_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        if let wp_color_management_output_v1::Request::GetImageDescription { image_description } =
            request
        {
            let output = self.0.as_ref();
            let known = output.and_then(|output| state.colours_on(output));
            state.give(image_description, known, true, data);
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, object: &WpColorManagementOutputV1) {
        let outputs = &mut state.colours.outputs;
        outputs.retain(|(known, ..)| known != object);
    }
}

impl OfSurface {
    fn set(&self, tint: Option<Arc<Description>>) -> bool {
        let Ok(surface) = self.0.upgrade() else {
            return false;
        };
        with_states(&surface, |states| {
            states.cached_state.get::<Tint>().pending().0 = tint;
        });
        true
    }
}

impl Dispatch2<WpColorManagementSurfaceV1, State> for OfSurface {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        object: &WpColorManagementSurfaceV1,
        request: wp_color_management_surface_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        use wp_color_management_surface_v1::{Error, Request};
        let is_there = match request {
            Request::SetImageDescription {
                image_description,
                render_intent,
            } => {
                let intents = [RenderIntent::Perceptual, RenderIntent::Relative];
                if !intents.map(WEnum::Value).contains(&render_intent) {
                    object.post_error(Error::RenderIntent, "this rendering intent is not offered");
                    return;
                }
                let made = image_description.data::<Made>();
                let Some(known) = made.and_then(|made| made.description.clone()) else {
                    object.post_error(Error::ImageDescription, "the description is not ready");
                    return;
                };
                self.set(Some(known))
            }
            Request::UnsetImageDescription => self.set(None),
            Request::Destroy => {
                self.set(None);
                if let Ok(surface) = self.0.upgrade() {
                    with_states(&surface, |states| {
                        if let Some(mark) = states.data_map.get::<HasTint>() {
                            mark.0.store(false, Ordering::Release);
                        }
                    });
                }
                true
            }
            _ => true,
        };
        if !is_there {
            object.post_error(Error::Inert, "the surface is gone");
        }
    }
}

impl Dispatch2<WpColorManagementSurfaceFeedbackV1, State> for Feedback {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        object: &WpColorManagementSurfaceFeedbackV1,
        request: wp_color_management_surface_feedback_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use wp_color_management_surface_feedback_v1::{Error, Request};
        let id = match request {
            Request::GetPreferred { image_description }
            | Request::GetPreferredParametric { image_description } => image_description,
            _ => return,
        };
        let known = state.wanted_by(&self.0);
        state.give(id, Some(known), true, data);
        if self.0.upgrade().is_err() {
            object.post_error(Error::Inert, "the surface is gone");
        }
    }

    fn destroyed(
        &self,
        state: &mut State,
        _: ClientId,
        object: &WpColorManagementSurfaceFeedbackV1,
    ) {
        let surfaces = &mut state.colours.surfaces;
        surfaces.retain(|(known, ..)| known != object);
    }
}

fn put<T>(place: &mut Option<T>, value: T) -> bool {
    let is_new = place.is_none();
    place.get_or_insert(value);
    is_new
}

impl Dispatch2<WpImageDescriptionCreatorParamsV1, State> for Creator {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        object: &WpImageDescriptionCreatorParamsV1,
        request: wp_image_description_creator_params_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use wp_image_description_creator_params_v1::{Error, Request};
        let mut wanted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = match request {
            Request::Create { image_description } => {
                let done = std::mem::take(&mut *wanted).finish();
                let is_whole = done.is_some();
                match done {
                    Some(done) if is_real(&done.primaries) => {
                        state.give_new(image_description, done, data);
                    }
                    _ => {
                        let made = Made {
                            description: None,
                            is_told: false,
                        };
                        let made = data.init(image_description, made);
                        made.failed(Cause::Unsupported, "these colours do not exist".into());
                    }
                }
                if !is_whole {
                    let what = "a transfer function and primaries are needed";
                    object.post_error(Error::IncompleteSet, what);
                }
                return;
            }
            Request::SetTfNamed { tf } => {
                let known = |known: &TransferFunction| WEnum::Value(*known) == tf;
                let more = [TransferFunction::CompoundPower24];
                let Some(tf) = CURVES.into_iter().chain(more).find(known) else {
                    object.post_error(Error::InvalidTf, "this transfer function is not offered");
                    return;
                };
                put(&mut wanted.transfer, Transfer::Named(tf))
            }
            Request::SetTfPower { eexp } => {
                if !(10_000..=100_000).contains(&eexp) {
                    object.post_error(Error::InvalidTf, "the power is not between 1 and 10");
                    return;
                }
                put(&mut wanted.transfer, Transfer::Power(eexp))
            }
            Request::SetPrimariesNamed { primaries } => {
                let mut known = COLOURS.into_iter();
                let Some((name, own)) = known.find(|(name, _)| WEnum::Value(*name) == primaries)
                else {
                    let what = "these primaries are not offered";
                    object.post_error(Error::InvalidPrimariesNamed, what);
                    return;
                };
                put(&mut wanted.primaries, (Some(name), own))
            }
            Request::SetPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => {
                let own = read([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]);
                put(&mut wanted.primaries, (None, own))
            }
            Request::SetLuminances {
                min_lum,
                max_lum,
                reference_lum,
            } => {
                let range = Range {
                    darkest: f64::from(min_lum) / 10_000.0,
                    brightest: max_lum.into(),
                };
                let is_pq = wanted.transfer == Some(Transfer::Named(TransferFunction::St2084Pq));
                let white = f64::from(reference_lum);
                if white <= range.darkest || (!is_pq && range.brightest <= range.darkest) {
                    object.post_error(Error::InvalidLuminance, "the brightest is not brighter");
                    return;
                }
                put(&mut wanted.range, (range, white))
            }
            Request::SetMasteringDisplayPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => {
                let own = read([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]);
                put(&mut wanted.target, own)
            }
            Request::SetMasteringLuminance { min_lum, max_lum } => {
                let range = Range {
                    darkest: f64::from(min_lum) / 10_000.0,
                    brightest: max_lum.into(),
                };
                if range.brightest <= range.darkest {
                    object.post_error(Error::InvalidLuminance, "the brightest is not brighter");
                    return;
                }
                put(&mut wanted.target_range, range)
            }
            Request::SetMaxCll { max_cll } => put(&mut wanted.brightest_pixel, max_cll),
            Request::SetMaxFall { max_fall } => put(&mut wanted.brightest_frame, max_fall),
            _ => true,
        };
        if !is_new {
            object.post_error(Error::AlreadySet, "this is set already");
        }
    }
}

impl Dispatch2<WpImageDescriptionV1, State> for Made {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        object: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        use wp_image_description_v1::{Error, Request};
        let Request::GetInformation { information } = request else {
            return;
        };
        let information = data.init(information, Manager);
        match &self.description {
            Some(description) if self.is_told => {
                let description = description.clone();
                state
                    .handle
                    .insert_idle(move |_| description.tell(&information));
            }
            Some(_) => object.post_error(Error::NoInformation, "there is no information"),
            None => object.post_error(Error::NotReady, "the description is not ready"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_colours_are_left_alone() {
        assert_eq!(Description::plain().content(), None);
        let wanted = Wanted {
            transfer: Some(Transfer::Named(TransferFunction::Srgb)),
            primaries: Some((Some(Named::Srgb), BT709)),
            ..Wanted::default()
        };
        assert_eq!(wanted.finish().unwrap().content(), None);
        assert!(Wanted::default().finish().is_none());
    }

    #[test]
    fn hdr_content_keeps_its_brightness() {
        let wanted = Wanted {
            transfer: Some(Transfer::Named(TransferFunction::St2084Pq)),
            primaries: Some((Some(Named::Bt2020), BT2020)),
            target_range: Some(Range {
                darkest: 0.01,
                brightest: 1000.0,
            }),
            ..Wanted::default()
        };
        let content = wanted.finish().unwrap().content().unwrap();
        assert_eq!(content.curve, Curve::Pq);
        assert!(content.is_absolute);
        assert!((content.peak - 1000.0).abs() < 1e-9);
        assert!((content.unit - BRIGHTEST).abs() < 1e-9);
        let windows = Description::windows().content().unwrap();
        assert!((windows.unit - 80.0).abs() < 1e-9 && windows.is_absolute);
    }

    #[test]
    fn colours_survive_the_protocol() {
        assert_eq!(read(millionths(BT2020)), BT2020);
        assert_eq!(halves(0x1_0000_0002), (1, 2));
        assert!(is_real(&BT709));
        assert!(!is_real(&[[0.3, 0.3]; 4]));
    }
}
