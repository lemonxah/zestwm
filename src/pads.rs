use crate::state::State;
use smithay::backend::input::{ButtonState, Device as _, InputTime};
use smithay::input::keyboard::Keycode;
use smithay::reexports::input::{Device, DeviceCapability};
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_manager_v2::ZwpTabletManagerV2;
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_dial_v2::ZwpTabletPadDialV2;
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2;
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_ring_v2::{
    self, ZwpTabletPadRingV2,
};
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_strip_v2::{
    self, ZwpTabletPadStripV2,
};
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_v2::{
    self, ZwpTabletPadV2,
};
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_seat_v2::ZwpTabletSeatV2;
use smithay::reexports::wayland_protocols::wp::tablet::zv2::server::zwp_tablet_v2::ZwpTabletV2;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, Resource};
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::{Dispatch2, GlobalData};
use std::collections::{BTreeMap, HashMap};
use zestshell_settings_protocol::{Field, Group as Fields};

pub(crate) const TABLE: &str = "pads.";
const DIALS_SINCE: u32 = 2;
const WHOLE_STRIP: f64 = 65535.0;
const WHOLE_TURN: f64 = 360.0;
const RING_STEP: f64 = 15.0;
const STRIP_STEP: f64 = 0.05;
const DIAL_STEP: f64 = 120.0;
#[cfg(feature = "dials")]
const MOST_DIALS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slide {
    Ring(u32),
    Strip(u32),
    Dial(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub buttons: Vec<u32>,
    pub rings: Vec<u32>,
    pub strips: Vec<u32>,
    pub dials: Vec<u32>,
    pub modes: u32,
    pub mode: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    pub path: Option<String>,
    pub buttons: u32,
    pub groups: Vec<Group>,
}

pub struct Part;

struct Given {
    seat: ObjectId,
    pad: ZwpTabletPadV2,
    groups: Vec<ZwpTabletPadGroupV2>,
    rings: BTreeMap<u32, ZwpTabletPadRingV2>,
    strips: BTreeMap<u32, ZwpTabletPadStripV2>,
    dials: BTreeMap<u32, ZwpTabletPadDialV2>,
    on: Option<WlSurface>,
}

struct Pad {
    id: String,
    layout: Layout,
    given: Vec<Given>,
    held: HashMap<u32, Vec<Keycode>>,
    slid: HashMap<Slide, f64>,
}

#[derive(Default)]
pub struct Pads {
    pads: Vec<Pad>,
    focus: Option<WlSurface>,
    codes: HashMap<String, Vec<Keycode>>,
}

impl Slide {
    fn name(self, is_forward: bool) -> String {
        match (self, is_forward) {
            (Self::Ring(number), true) => format!("ring-{}-right", number + 1),
            (Self::Ring(number), false) => format!("ring-{}-left", number + 1),
            (Self::Strip(number), true) => format!("strip-{}-down", number + 1),
            (Self::Strip(number), false) => format!("strip-{}-up", number + 1),
            (Self::Dial(number), true) => format!("dial-{}-right", number + 1),
            (Self::Dial(number), false) => format!("dial-{}-left", number + 1),
        }
    }

    fn title(self, is_forward: bool) -> String {
        match (self, is_forward) {
            (Self::Ring(number), true) => format!("Ring {}, turned right", number + 1),
            (Self::Ring(number), false) => format!("Ring {}, turned left", number + 1),
            (Self::Strip(number), true) => format!("Strip {}, downwards", number + 1),
            (Self::Strip(number), false) => format!("Strip {}, upwards", number + 1),
            (Self::Dial(number), true) => format!("Dial {}, turned right", number + 1),
            (Self::Dial(number), false) => format!("Dial {}, turned left", number + 1),
        }
    }

    fn step(self) -> f64 {
        match self {
            Self::Ring(_) => RING_STEP,
            Self::Strip(_) => STRIP_STEP,
            Self::Dial(_) => DIAL_STEP,
        }
    }

    fn way(self, from: f64, to: f64) -> f64 {
        match self {
            Self::Ring(_) => {
                (to - from + WHOLE_TURN / 2.0).rem_euclid(WHOLE_TURN) - WHOLE_TURN / 2.0
            }
            Self::Strip(_) | Self::Dial(_) => to - from,
        }
    }
}

impl Group {
    fn has(&self, slide: Slide) -> bool {
        match slide {
            Slide::Ring(number) => self.rings.contains(&number),
            Slide::Strip(number) => self.strips.contains(&number),
            Slide::Dial(number) => self.dials.contains(&number),
        }
    }
}

impl From<&Device> for Layout {
    fn from(device: &Device) -> Self {
        let count = |number: i32| u32::try_from(number).unwrap_or_default();
        let buttons = count(device.tablet_pad_number_of_buttons());
        let rings = count(device.tablet_pad_number_of_rings());
        let strips = count(device.tablet_pad_number_of_strips());
        let groups = (0..count(device.tablet_pad_number_of_mode_groups()))
            .filter_map(|index| device.tablet_pad_mode_group(index))
            .map(|group| Group {
                buttons: (0..buttons).filter(|one| group.has_button(*one)).collect(),
                rings: (0..rings).filter(|one| group.has_ring(*one)).collect(),
                strips: (0..strips).filter(|one| group.has_strip(*one)).collect(),
                #[cfg(feature = "dials")]
                dials: (0..MOST_DIALS).filter(|one| group.has_dial(*one)).collect(),
                #[cfg(not(feature = "dials"))]
                dials: Vec::new(),
                modes: group.number_of_modes(),
                mode: group.mode(),
            })
            .collect();
        Self {
            name: device.name().into_owned(),
            path: device
                .syspath()
                .and_then(|path| Some(path.to_str()?.to_owned())),
            buttons,
            groups,
        }
    }
}

impl Layout {
    fn id(&self, part: &str) -> String {
        format!("{}:{part}", self.name)
    }

    fn slides(&self) -> impl Iterator<Item = Slide> + '_ {
        let rings = self.groups.iter().flat_map(|group| &group.rings);
        let strips = self.groups.iter().flat_map(|group| &group.strips);
        let dials = self.groups.iter().flat_map(|group| &group.dials);
        rings
            .map(|number| Slide::Ring(*number))
            .chain(strips.map(|number| Slide::Strip(*number)))
            .chain(dials.map(|number| Slide::Dial(*number)))
    }

    pub(crate) fn fields(&self, chosen: &BTreeMap<String, String>) -> Fields {
        let field = |part: &str, title: &str| {
            let id = self.id(part);
            let own = chosen.get(&id).map_or("", String::as_str);
            Field::text(&format!("{TABLE}{id}"), title, own, "")
        };
        let buttons =
            (1..=self.buttons).map(|one| field(&format!("button-{one}"), &format!("Button {one}")));
        let slides = self.slides().flat_map(|slide| {
            [true, false].map(|is_forward| field(&slide.name(is_forward), &slide.title(is_forward)))
        });
        Fields::new(&self.name, buttons.chain(slides).collect()).note(
            "Keys such as Ctrl+Z or space. Empty leaves the button to the program, if it knows pen tablets.",
        )
    }
}

impl Given {
    fn new(
        display: &DisplayHandle,
        client: &Client,
        seat: &ZwpTabletSeatV2,
        own: &Layout,
    ) -> Option<Self> {
        let version = seat.version();
        let pad: ZwpTabletPadV2 = client
            .create_resource::<_, _, State>(display, version, Part)
            .ok()?;
        seat.pad_added(&pad);
        let mut given = Self {
            seat: seat.id(),
            pad,
            groups: Vec::new(),
            rings: BTreeMap::new(),
            strips: BTreeMap::new(),
            dials: BTreeMap::new(),
            on: None,
        };
        for known in &own.groups {
            let group: ZwpTabletPadGroupV2 = client
                .create_resource::<_, _, State>(display, version, Part)
                .ok()?;
            given.pad.group(&group);
            let buttons = known.buttons.iter().flat_map(|one| one.to_ne_bytes());
            group.buttons(buttons.collect());
            for number in &known.rings {
                let ring = client
                    .create_resource::<_, _, State>(display, version, Part)
                    .ok()?;
                group.ring(&ring);
                given.rings.insert(*number, ring);
            }
            for number in &known.strips {
                let strip = client
                    .create_resource::<_, _, State>(display, version, Part)
                    .ok()?;
                group.strip(&strip);
                given.strips.insert(*number, strip);
            }
            if version >= DIALS_SINCE {
                for number in &known.dials {
                    let dial = client
                        .create_resource::<_, _, State>(display, version, Part)
                        .ok()?;
                    group.dial(&dial);
                    given.dials.insert(*number, dial);
                }
            }
            group.modes(known.modes);
            group.done();
            given.groups.push(group);
        }
        if let Some(path) = &own.path {
            given.pad.path(path.clone());
        }
        given.pad.buttons(own.buttons);
        given.pad.done();
        Some(given)
    }

    fn leave(&mut self) {
        if let Some(surface) = self.on.take().filter(Resource::is_alive) {
            self.pad
                .leave(SERIAL_COUNTER.next_serial().into(), &surface);
        }
    }

    fn enter(&mut self, tablet: &ZwpTabletV2, surface: &WlSurface, own: &Layout) {
        self.pad
            .enter(SERIAL_COUNTER.next_serial().into(), tablet, surface);
        self.on = Some(surface.clone());
        let now = InputTime::now().millis();
        for (group, known) in self.groups.iter().zip(&own.groups) {
            group.mode_switch(now, SERIAL_COUNTER.next_serial().into(), known.mode);
        }
    }

    fn slides(&self, slide: Slide, to: Option<f64>, is_finger: bool, time: InputTime) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        match slide {
            Slide::Ring(number) => {
                let Some(ring) = self.rings.get(&number) else {
                    return;
                };
                if is_finger {
                    ring.source(zwp_tablet_pad_ring_v2::Source::Finger);
                }
                match to {
                    Some(degrees) => ring.angle(degrees),
                    None => ring.stop(),
                }
                ring.frame(time.millis());
            }
            Slide::Strip(number) => {
                let Some(strip) = self.strips.get(&number) else {
                    return;
                };
                if is_finger {
                    strip.source(zwp_tablet_pad_strip_v2::Source::Finger);
                }
                match to {
                    Some(place) => strip.position((place.clamp(0.0, 1.0) * WHOLE_STRIP) as u32),
                    None => strip.stop(),
                }
                strip.frame(time.millis());
            }
            Slide::Dial(_) => {}
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn turns(&self, number: u32, by: f64, time: InputTime) {
        let by = by as i32;
        if let Some(dial) = self.dials.get(&number).filter(|_| by != 0) {
            dial.delta(by);
            dial.frame(time.millis());
        }
    }
}

impl Pad {
    fn told(&self) -> impl Iterator<Item = &Given> {
        self.given.iter().filter(|given| given.on.is_some())
    }

    fn turn_to(&mut self, mode: u32, is_own: impl Fn(&Group) -> bool, time: InputTime) {
        let mut groups = self.layout.groups.iter_mut().enumerate();
        let Some((index, group)) = groups.find(|(_, group)| is_own(group)) else {
            return;
        };
        if std::mem::replace(&mut group.mode, mode) == mode {
            return;
        }
        for given in self.told() {
            if let Some(group) = given.groups.get(index) {
                group.mode_switch(time.millis(), SERIAL_COUNTER.next_serial().into(), mode);
            }
        }
    }

    fn steps(&mut self, slide: Slide, to: Option<f64>) -> f64 {
        let Some(to) = to else {
            self.slid.remove(&slide);
            return 0.0;
        };
        let from = self.slid.entry(slide).or_insert(to);
        let steps = (slide.way(*from, to) / slide.step()).trunc();
        *from += steps * slide.step();
        steps
    }

    fn steps_of_dial(&mut self, dial: Slide, by: f64) -> f64 {
        let rest = self.slid.entry(dial).or_default();
        *rest += by;
        let steps = (*rest / dial.step()).trunc();
        *rest -= steps * dial.step();
        steps
    }
}

impl Pads {
    pub(crate) fn forget_codes(&mut self) {
        self.codes.clear();
    }

    pub(crate) fn layouts(&self) -> Vec<Layout> {
        self.pads.iter().map(|pad| pad.layout.clone()).collect()
    }

    pub(crate) fn knows(&self, id: &str) -> bool {
        self.pads.iter().any(|pad| pad.id == id)
    }

    fn pad(&mut self, id: &str) -> Option<&mut Pad> {
        self.pads.iter_mut().find(|pad| pad.id == id)
    }
}

impl State {
    fn tablets_of(&self, client: &Client) -> (Vec<ZwpTabletSeatV2>, Option<ZwpTabletV2>) {
        let mut ids = Vec::new();
        let handle = self.display.backend_handle();
        if handle
            .with_all_objects_for(client.id(), |id| ids.push(id))
            .is_err()
        {
            return (Vec::new(), None);
        }
        let of_kind = |name: &str| {
            let own: Vec<ObjectId> = ids
                .iter()
                .filter(|id| id.interface().name == name)
                .cloned()
                .collect();
            own
        };
        let seats = of_kind(ZwpTabletSeatV2::interface().name)
            .into_iter()
            .filter_map(|id| ZwpTabletSeatV2::from_id(&self.display, id).ok())
            .collect();
        let tablet = of_kind(ZwpTabletV2::interface().name)
            .into_iter()
            .find_map(|id| ZwpTabletV2::from_id(&self.display, id).ok());
        (seats, tablet)
    }

    pub(crate) fn pads_follow(&mut self, surface: Option<WlSurface>) {
        self.pads.focus = surface;
        self.tell_about_pads();
    }

    fn tell_about_pads(&mut self) {
        let focus = self.pads.focus.clone().filter(Resource::is_alive);
        let is_told = |pad: &Pad| {
            let mut given = pad.given.iter();
            given.any(|given| given.on.is_some() && given.on == focus && given.pad.is_alive())
        };
        if self.pads.pads.iter().all(is_told) {
            return;
        }
        let client = focus.as_ref().and_then(Resource::client);
        let (seats, tablet) = client
            .as_ref()
            .map(|client| self.tablets_of(client))
            .unwrap_or_default();
        for pad in &mut self.pads.pads {
            pad.given.retain(|given| given.pad.is_alive());
            for given in &mut pad.given {
                if given.on != focus {
                    given.leave();
                }
            }
            let (Some(client), Some(surface)) = (&client, &focus) else {
                continue;
            };
            for seat in &seats {
                if pad.given.iter().all(|given| given.seat != seat.id()) {
                    let new = Given::new(&self.display, client, seat, &pad.layout);
                    pad.given.extend(new);
                }
            }
            let Some(tablet) = &tablet else {
                continue;
            };
            for given in &mut pad.given {
                if given.on.is_none() && given.pad.id().same_client_as(&surface.id()) {
                    given.enter(tablet, surface, &pad.layout);
                }
            }
        }
    }

    pub fn pad_comes(&mut self, id: &str, layout: Layout) {
        self.pads.pads.push(Pad {
            id: id.to_owned(),
            layout,
            given: Vec::new(),
            held: HashMap::new(),
            slid: HashMap::new(),
        });
        self.displays.set_pads(self.pads.layouts());
        self.tell_about_pads();
    }

    pub fn pad_goes(&mut self, id: &str) {
        let Some(index) = self.pads.pads.iter().position(|pad| pad.id == id) else {
            return;
        };
        let pad = self.pads.pads.remove(index);
        for codes in pad.held.values() {
            self.let_go(codes);
        }
        for mut given in pad.given {
            given.leave();
            given.pad.removed();
        }
        self.displays.set_pads(self.pads.layouts());
    }

    fn keys_for(&mut self, id: &str, part: &str) -> Option<Vec<Keycode>> {
        let name = self.pads.pad(id)?.layout.id(part);
        let text = self
            .config
            .pads
            .get(&name)
            .filter(|text| !text.is_empty())?;
        if let Some(codes) = self.pads.codes.get(text) {
            return Some(codes.clone());
        }
        match self.codes_for(text) {
            Ok(codes) => {
                self.pads.codes.insert(text.clone(), codes.clone());
                Some(codes)
            }
            Err(error) => {
                eprintln!("zestwm: {name}: {error}");
                None
            }
        }
    }

    pub fn pad_presses(
        &mut self,
        id: &str,
        button: u32,
        state: ButtonState,
        mode: u32,
        time: InputTime,
    ) {
        self.tell_about_pads();
        let Some(pad) = self.pads.pad(id) else {
            return;
        };
        pad.turn_to(mode, |group| group.buttons.contains(&button), time);
        if let Some(codes) = pad.held.remove(&button) {
            self.let_go(&codes);
            return;
        }
        if state == ButtonState::Pressed
            && let Some(codes) = self.keys_for(id, &format!("button-{}", button + 1))
        {
            self.hold(&codes);
            if let Some(pad) = self.pads.pad(id) {
                pad.held.insert(button, codes);
            }
            return;
        }
        let told = match state {
            ButtonState::Pressed => zwp_tablet_pad_v2::ButtonState::Pressed,
            ButtonState::Released => zwp_tablet_pad_v2::ButtonState::Released,
        };
        if let Some(pad) = self.pads.pad(id) {
            for given in pad.told() {
                given.pad.button(time.millis(), button, told);
            }
        }
    }

    pub fn pad_slides(
        &mut self,
        id: &str,
        slide: Slide,
        to: Option<f64>,
        is_finger: bool,
        mode: u32,
        time: InputTime,
    ) {
        self.tell_about_pads();
        let ways = [true, false].map(|is_forward| self.keys_for(id, &slide.name(is_forward)));
        let Some(pad) = self.pads.pad(id) else {
            return;
        };
        pad.turn_to(mode, |group| group.has(slide), time);
        if ways.iter().all(Option::is_none) {
            for given in pad.told() {
                given.slides(slide, to, is_finger, time);
            }
            return;
        }
        let steps = pad.steps(slide, to);
        self.strike_steps(&ways, steps);
    }

    pub fn pad_turns(&mut self, id: &str, number: u32, by: f64, mode: u32, time: InputTime) {
        self.tell_about_pads();
        let dial = Slide::Dial(number);
        let ways = [true, false].map(|is_forward| self.keys_for(id, &dial.name(is_forward)));
        let Some(pad) = self.pads.pad(id) else {
            return;
        };
        pad.turn_to(mode, |group| group.has(dial), time);
        if ways.iter().all(Option::is_none) {
            for given in pad.told() {
                given.turns(number, by, time);
            }
            return;
        }
        let steps = pad.steps_of_dial(dial, by);
        self.strike_steps(&ways, steps);
    }

    fn strike_steps(&mut self, [forward, back]: &[Option<Vec<Keycode>>; 2], mut steps: f64) {
        let codes = if steps > 0.0 { forward } else { back };
        while let Some(codes) = codes
            && steps.abs() >= 1.0
        {
            self.hold(codes);
            self.let_go(codes);
            steps -= steps.signum();
        }
    }
}

pub(crate) fn offer_tablets(display: &DisplayHandle) {
    display.create_global::<State, ZwpTabletManagerV2, _>(DIALS_SINCE, GlobalData);
}

pub(crate) fn is_pad(device: &Device) -> bool {
    device.has_capability(DeviceCapability::TabletPad)
}

macro_rules! listens_to_nothing {
    ($($kind:ty),*) => {
        $(impl Dispatch2<$kind, State> for Part {
            fn request(
                &self,
                _: &mut State,
                _: &Client,
                _: &$kind,
                _: <$kind as Resource>::Request,
                _: &DisplayHandle,
                _: &mut DataInit<'_, State>,
            ) {
            }
        })*
    };
}

listens_to_nothing!(
    ZwpTabletPadV2,
    ZwpTabletPadGroupV2,
    ZwpTabletPadRingV2,
    ZwpTabletPadStripV2,
    ZwpTabletPadDialV2
);
