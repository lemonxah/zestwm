use crate::monitors::Name;
use crate::state::State;
use crate::text;
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::DrmDevice;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::output::Output;
use smithay::reexports::drm::control::{Device as _, crtc, property};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_manager_v1::{
    self, ZwlrGammaControlManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::rc::Rc;

const VERSION: u32 = 1;
const COLOURS: usize = 3;
const DRAWN_SIZE: usize = 1024;
const LUT: &str = "GAMMA_LUT";
const LUT_SIZE: &str = "GAMMA_LUT_SIZE";
const SMALLEST_NORMAL: f32 = 1.0 / 16_384.0;
const SMALLEST_STEPS: f32 = 16_777_216.0;

#[derive(Debug, PartialEq)]
pub(crate) struct Ramp(Vec<u16>);

#[derive(Debug, PartialEq)]
enum Refusal {
    WrongSize,
    Unreadable(String),
}

struct Owner {
    control: ZwlrGammaControlV1,
    monitor: Name,
    size: usize,
    ramp: Option<Rc<Ramp>>,
}

#[derive(Default)]
pub(crate) struct Gamma(Vec<Owner>);

pub(crate) struct Table {
    crtc: crtc::Handle,
    property: property::Handle,
    size: usize,
    set: Option<Rc<Ramp>>,
}

pub struct Offer;
pub struct Manager;
pub struct Control;

impl Ramp {
    fn read(file: OwnedFd, size: usize) -> Result<Self, Refusal> {
        let unreadable = |error: std::io::Error| Refusal::Unreadable(error.to_string());
        let file = File::from(file);
        let about = file.metadata().map_err(unreadable)?;
        if !about.is_file() {
            return Err(Refusal::Unreadable("it is not a regular file".into()));
        }
        let mut bytes = vec![0; size * COLOURS * size_of::<u16>()];
        if usize::try_from(about.len()) != Ok(bytes.len()) {
            return Err(Refusal::WrongSize);
        }
        file.read_exact_at(&mut bytes, 0).map_err(unreadable)?;
        let numbers = bytes.as_chunks().0.iter();
        Ok(Self(
            numbers.map(|part| u16::from_ne_bytes(*part)).collect(),
        ))
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn steps(&self, count: usize) -> impl Iterator<Item = [u16; COLOURS]> {
        let known = self.0.len() / COLOURS;
        (0..count).map(move |step| {
            let at = step as f64 * (known - 1) as f64 / (count - 1).max(1) as f64;
            let (low, part) = (at as usize, at.fract());
            let high = (low + 1).min(known - 1);
            std::array::from_fn(|colour| {
                let value = |at: usize| f64::from(self.0[colour * known + at]);
                (value(low) + (value(high) - value(low)) * part).round() as u16
            })
        })
    }

    pub fn texture(&self, renderer: &mut GlesRenderer) -> Result<GlesTexture, String> {
        let bytes: Vec<u8> = self
            .steps(DRAWN_SIZE)
            .flat_map(|[red, green, blue]| [red, green, blue, u16::MAX])
            .flat_map(|value| half(f32::from(value) / f32::from(u16::MAX)).to_ne_bytes())
            .collect();
        let size = (i32::try_from(DRAWN_SIZE).map_err(text)?, 1).into();
        renderer
            .import_memory(&bytes, Fourcc::Abgr16161616f, size, false)
            .map_err(text)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn half(value: f32) -> u16 {
    if value < SMALLEST_NORMAL {
        return (value * SMALLEST_STEPS).round() as u16;
    }
    (((value.to_bits() + 0x1000) >> 13) - (112 << 10)) as u16
}

fn same(one: Option<&Rc<Ramp>>, other: Option<&Rc<Ramp>>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => Rc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

impl Table {
    pub fn of(device: &DrmDevice, crtc: crtc::Handle) -> Option<Self> {
        let (mut found, mut size) = (None, 0);
        for (id, value) in device.get_properties(crtc).ok()? {
            let Ok(info) = device.get_property(id) else {
                continue;
            };
            match info.name().to_str() {
                Ok(LUT) => found = Some(id),
                Ok(LUT_SIZE) => size = usize::try_from(value).ok()?,
                _ => {}
            }
        }
        Some(Self {
            crtc,
            property: found.filter(|_| size > 1)?,
            size,
            set: None,
        })
    }

    pub fn set(&mut self, device: &DrmDevice, ramp: Option<&Rc<Ramp>>) -> Result<(), String> {
        if same(self.set.as_ref(), ramp) {
            return Ok(());
        }
        let blob = match ramp {
            Some(ramp) => {
                let mut bytes: Vec<u8> = ramp
                    .steps(self.size)
                    .flat_map(|[red, green, blue]| [red, green, blue, 0])
                    .flat_map(u16::to_ne_bytes)
                    .collect();
                let blob = drm_ffi::mode::create_property_blob(device.as_fd(), &mut bytes);
                Some(u64::from(blob.map_err(text)?.blob_id))
            }
            None => None,
        };
        let done = device.set_property(self.crtc, self.property, blob.unwrap_or(0));
        if let Some(blob) = blob {
            let _ = device.destroy_property_blob(blob);
        }
        done.map_err(text)?;
        self.set = ramp.cloned();
        Ok(())
    }

    pub fn forget(&mut self) {
        self.set = None;
    }
}

impl Gamma {
    fn on(&self, monitor: &str) -> Option<&Owner> {
        self.0.iter().find(|owner| *owner.monitor == *monitor)
    }

    fn of(&mut self, control: &ZwlrGammaControlV1) -> Option<&mut Owner> {
        self.0.iter_mut().find(|owner| owner.control == *control)
    }
}

impl State {
    pub(crate) fn offer_gamma(&self) {
        self.display
            .create_global::<Self, ZwlrGammaControlManagerV1, _>(VERSION, Offer);
    }

    pub(crate) fn ramp_on(&self, monitor: &str) -> Option<Rc<Ramp>> {
        self.gamma.on(monitor)?.ramp.clone()
    }

    pub(crate) fn way_of_ramp_on(&self, monitor: &str) -> Option<&'static str> {
        self.gamma.on(monitor)?.ramp.as_ref()?;
        let graphics = self.graphics.as_ref();
        let is_set = graphics.is_some_and(|own| own.sets_ramps(monitor));
        Some(if is_set { "hardware" } else { "drawn" })
    }

    pub(crate) fn refuse_ramp_on(&mut self, monitor: &str) {
        self.gamma.0.retain(|owner| {
            let is_kept = *owner.monitor != *monitor;
            if !is_kept {
                owner.control.failed();
            }
            is_kept
        });
        self.redraw_monitor(monitor);
    }

    pub(crate) fn drop_ramps(&mut self) {
        let owners = std::mem::take(&mut self.gamma.0);
        let (kept, gone): (Vec<Owner>, Vec<Owner>) = owners
            .into_iter()
            .partition(|owner| self.monitor_named(&owner.monitor).is_some());
        self.gamma.0 = kept;
        for owner in gone {
            owner.control.failed();
        }
    }

    fn give_control(&mut self, control: ZwlrGammaControlV1, output: Option<&Output>) {
        let monitor = output.and_then(|output| self.monitor_with(output));
        let free = monitor.filter(|monitor| self.gamma.on(&monitor.name).is_none());
        let Some(monitor) = free.map(|monitor| monitor.name.clone()) else {
            control.failed();
            return;
        };
        let graphics = self.graphics.as_ref();
        let size = graphics
            .and_then(|own| own.table_on(&monitor))
            .map_or(DRAWN_SIZE, |table| table.size);
        control.gamma_size(u32::try_from(size).unwrap_or_default());
        self.gamma.0.push(Owner {
            control,
            monitor,
            size,
            ramp: None,
        });
    }

    fn use_ramp(&mut self, control: &ZwlrGammaControlV1, file: OwnedFd) {
        let Some(owner) = self.gamma.of(control) else {
            return;
        };
        let monitor = owner.monitor.clone();
        match Ramp::read(file, owner.size) {
            Ok(ramp) if owner.ramp.as_deref() == Some(&ramp) => {}
            Ok(ramp) => {
                owner.ramp = Some(Rc::new(ramp));
                self.redraw_monitor(&monitor);
            }
            Err(Refusal::WrongSize) => control.post_error(
                zwlr_gamma_control_v1::Error::InvalidGamma,
                "the file does not have three ramps of the gamma size",
            ),
            Err(Refusal::Unreadable(error)) => {
                eprintln!("zestwm: {monitor}: the gamma ramps cannot be read: {error}");
                self.refuse_ramp_on(&monitor);
            }
        }
    }
}

impl GlobalDispatch2<ZwlrGammaControlManagerV1, State> for Offer {
    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwlrGammaControlManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        data.init(manager, Manager);
    }
}

impl Dispatch2<ZwlrGammaControlManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &ZwlrGammaControlManagerV1,
        request: zwlr_gamma_control_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        if let zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } = request {
            let control = data.init(id, Control);
            state.give_control(control, Output::from_resource(&output).as_ref());
        }
    }
}

impl Dispatch2<ZwlrGammaControlV1, State> for Control {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        control: &ZwlrGammaControlV1,
        request: zwlr_gamma_control_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if let zwlr_gamma_control_v1::Request::SetGamma { fd } = request {
            state.use_ramp(control, fd);
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, control: &ZwlrGammaControlV1) {
        let owners = &mut state.gamma.0;
        let Some(at) = owners.iter().position(|owner| owner.control == *control) else {
            return;
        };
        let owner = owners.remove(at);
        if owner.ramp.is_some() {
            state.redraw_monitor(&owner.monitor);
        }
    }
}

#[cfg(test)]
impl Ramp {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn dimmed(size: usize, parts: [f64; COLOURS]) -> Self {
        let value = |part: f64, step: usize| {
            (part * f64::from(u16::MAX) * step as f64 / (size - 1) as f64).round() as u16
        };
        let colours = parts.into_iter();
        Self(
            colours
                .flat_map(|part| (0..size).map(move |step| value(part, step)))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::rustix::fs::{MemfdFlags, memfd_create};
    use std::io::Write;

    fn file(numbers: &[u16]) -> OwnedFd {
        let mut file = File::from(memfd_create("ramp", MemfdFlags::CLOEXEC).unwrap());
        let bytes: Vec<u8> = numbers
            .iter()
            .flat_map(|number| number.to_ne_bytes())
            .collect();
        file.write_all(&bytes).unwrap();
        file.into()
    }

    #[test]
    fn a_ramp_is_read_from_the_start_of_the_file() {
        let numbers = [0, 1, 2, 10, 11, 12, 20, 21, 65_535];
        let ramp = Ramp::read(file(&numbers), 3).unwrap();
        let steps: Vec<_> = ramp.steps(3).collect();
        assert_eq!(steps, [[0, 10, 20], [1, 11, 21], [2, 12, 65_535]]);
    }

    #[test]
    fn a_ramp_of_another_size_is_refused() {
        for count in [0, 8, 10] {
            let read = Ramp::read(file(&vec![7; count]), 3);
            assert_eq!(read, Err(Refusal::WrongSize));
        }
        let (pipe, _other) = std::io::pipe().unwrap();
        let read = Ramp::read(pipe.into(), 3);
        assert!(matches!(read, Err(Refusal::Unreadable(_))));
    }

    #[test]
    fn a_ramp_is_fitted_to_the_size_of_the_table() {
        let ramp = Ramp::read(file(&[0, 100, 0, 1000, 65_535, 0]), 2).unwrap();
        let steps: Vec<_> = ramp.steps(5).collect();
        assert_eq!(steps[0], [0, 0, 65_535]);
        assert_eq!(steps[1], [25, 250, 49_151]);
        assert_eq!(steps[4], [100, 1000, 0]);
        let same = Ramp::dimmed(256, [1.0, 0.7, 0.4]);
        let parts = |colour: usize| same.steps(256).map(move |step| step[colour]);
        let again: Vec<u16> = (0..COLOURS).flat_map(parts).collect();
        assert_eq!(again, same.0);
    }

    #[test]
    fn numbers_become_half_floats() {
        for (value, wanted) in [
            (0.0, 0x0000),
            (1.0 / 65_535.0, 0x0100),
            (0.25, 0x3400),
            (0.5, 0x3800),
            (0.75, 0x3a00),
            (0.999_99, 0x3c00),
            (1.0, 0x3c00),
        ] {
            assert_eq!(half(value), wanted, "{value}");
        }
    }
}
