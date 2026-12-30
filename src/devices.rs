use crate::displays::Screen;
use crate::lists::DEVICES;
use crate::monitors::around;
use crate::pads::{Layout, is_pad};
use crate::state::State;
use crate::tree::Area;
use serde_json::{Value, json};
use smithay::backend::input::{AbsolutePositionEvent, InputBackend};
use smithay::input::tablet::{TabletDescriptor, TabletSeatTrait};
use smithay::output::Output;
use smithay::reexports::input::{Device, DeviceCapability};
use smithay::utils::{Logical, Point};
use std::collections::BTreeMap;
use zestshell_settings_protocol::{Choice, Field, Group, Page};

pub(crate) const ID: &str = "devices.";
const ALL: &str = "all";
const MAIN: &str = "main";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Whole,
    Main,
}

struct Target<'a> {
    area: Area,
    built_in: Option<&'a Output>,
}

fn has_places(device: &Device) -> bool {
    [DeviceCapability::TabletTool, DeviceCapability::Touch]
        .into_iter()
        .any(|kind| device.has_capability(kind))
}

fn kinds(device: &Device) -> Vec<&'static str> {
    [
        (DeviceCapability::Keyboard, "keyboard"),
        (DeviceCapability::Pointer, "pointer"),
        (DeviceCapability::Touch, "touch"),
        (DeviceCapability::TabletTool, "pen"),
        (DeviceCapability::TabletPad, "pad"),
        (DeviceCapability::Gesture, "gestures"),
        (DeviceCapability::Switch, "switch"),
    ]
    .into_iter()
    .filter(|(kind, _)| device.has_capability(*kind))
    .map(|(_, name)| name)
    .collect()
}

pub(crate) fn page(
    known: &[String],
    chosen: &BTreeMap<String, String>,
    screens: &[Screen],
    pads: Vec<Group>,
) -> Option<Page> {
    let missing = chosen.keys().filter(|name| !known.contains(name));
    let names: Vec<&String> = known.iter().chain(missing).collect();
    if names.is_empty() && pads.is_empty() {
        return None;
    }
    let field = |name: &&String| {
        let own = chosen.get(*name).map_or(MAIN, String::as_str);
        let mut choices = vec![
            Choice::new(MAIN, "Main screen"),
            Choice::new(ALL, "All screens"),
        ];
        choices.extend(
            screens
                .iter()
                .map(|screen| Choice::new(&screen.name, screen.title())),
        );
        if choices.iter().all(|choice| choice.value != own) {
            choices.push(Choice::new(own, format!("{own}, not connected")));
        }
        Field::choice(&format!("{ID}{name}"), name, own, MAIN, choices)
    };
    let fields: Vec<Field> = names.iter().map(field).collect();
    let places = (!fields.is_empty()).then(|| {
        Group::new("Pens and touch screens", fields)
            .note("The screen that the whole surface of a pen tablet or a touch screen covers.")
    });
    let groups = places.into_iter().chain(pads).collect();
    Some(Page::new(DEVICES.page, groups))
}

impl State {
    pub(crate) fn sort_devices(&mut self) {
        let placed = self.devices.iter().filter(|device| has_places(device));
        let mut names: Vec<String> = placed.map(|device| device.name().into_owned()).collect();
        names.sort();
        names.dedup();
        self.mapped.retain(|name, _| names.contains(name));
        self.displays.set_devices(names);
        let mut devices = self.devices.iter();
        let has_touch = devices.any(|device| device.has_capability(DeviceCapability::Touch));
        self.offer_touch(has_touch);
        self.tell_settings();
    }

    pub(crate) fn device_comes(&mut self, device: Device) {
        if device.has_capability(DeviceCapability::TabletTool) {
            let tablet = TabletDescriptor::from(&device);
            self.seat
                .tablet_seat()
                .add_wp_tablet(&self.display, &tablet);
        }
        if is_pad(&device) {
            self.pad_comes(device.sysname(), Layout::from(&device));
        }
        self.devices.push(device);
        self.sort_devices();
    }

    pub(crate) fn device_goes(&mut self, device: &Device) {
        if device.has_capability(DeviceCapability::TabletTool) {
            let seat = self.seat.tablet_seat();
            seat.remove_tablet(&TabletDescriptor::from(device));
            if seat.count_tablets() == 0 {
                seat.clear_tools();
            }
        }
        if is_pad(device) {
            self.pad_goes(device.sysname());
        }
        self.devices.retain(|known| known != device);
        self.sort_devices();
    }

    fn target_of(&self, device: &str, usual: Reach) -> Target<'_> {
        let whole = || around(&self.areas());
        let plain = |area: Area| Target {
            area,
            built_in: None,
        };
        let wanted = self
            .mapped
            .get(device)
            .or_else(|| self.config.devices.get(device));
        match wanted.map(String::as_str) {
            Some(ALL) => return plain(whole()),
            Some(MAIN) => return plain(self.main_monitor().area),
            Some(name) => {
                if let Some(monitor) = self.monitor_named(name) {
                    return plain(monitor.area);
                }
            }
            None => {}
        }
        let mut devices = self.devices.iter();
        let own = devices
            .find(|known| known.name() == device)
            .and_then(|known| self.monitor_named(&known.output_name()?));
        match own {
            Some(monitor) => Target {
                area: monitor.area,
                built_in: Some(&monitor.output),
            },
            None if usual == Reach::Whole => plain(whole()),
            None => plain(self.main_monitor().area),
        }
    }

    pub(crate) fn place_of<I: InputBackend>(
        &self,
        event: &impl AbsolutePositionEvent<I>,
        device: &str,
        usual: Reach,
    ) -> Point<f64, Logical> {
        let Target { area, built_in } = self.target_of(device, usual);
        let at = match built_in.map(Output::current_transform) {
            Some(turn) => {
                let size = turn.invert().transform_size(area.size);
                turn.transform_point_in(event.position_transformed(size), &size.to_f64())
            }
            None => event.position_transformed(area.size),
        };
        at + area.loc.to_f64()
    }

    pub(crate) fn map_device(&mut self, device: &str, screen: &str) -> Result<(), String> {
        if !self.displays.devices().iter().any(|known| known == device) {
            return Err(format!("there is no pen or touch screen {device}"));
        }
        if ![ALL, MAIN].contains(&screen) && self.monitor_named(screen).is_none() {
            return Err(format!("there is no screen {screen}"));
        }
        self.mapped.insert(device.to_owned(), screen.to_owned());
        Ok(())
    }

    pub(crate) fn known_devices(&self) -> Value {
        let told = self.devices.iter().map(|device| {
            let name = device.name();
            let area = has_places(device).then(|| self.target_of(&name, Reach::Main).area);
            json!({
                "name": name,
                "kinds": kinds(device),
                "x": area.map(|area| area.loc.x),
                "y": area.map(|area| area.loc.y),
                "width": area.map(|area| area.size.w),
                "height": area.map(|area| area.size.h),
            })
        });
        told.collect()
    }
}
