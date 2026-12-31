use crate::config::{self, Change};
use crate::pads::Layout;
use crate::tree::Area;
use serde::Deserialize;
use serde_json::Value;
use smithay::utils::{Logical, Size};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zestshell_settings_protocol::{
    Changes, Choice, Field, Free, Group, Kind, Live, Monitor, Page, split,
};

pub(crate) const KEEP: &str = "displays.keep";
pub(crate) const UNDO: &str = "displays.undo";
const ID: &str = "displays.";
const MAIN: &str = "displays.main";
const ARRANGEMENT: &str = "displays.arrangement";
const WORKSPACES: &str = ".workspaces";
const COUNT: &str = "displays.workspaces";
const ORDER: &str = "displays.order";
const SPLIT: &str = "displays.split";
pub const MOST_WORKSPACES: u32 = 20;
const SAFE: [&str; 4] = [WORKSPACES, ".tearing", ".sdr-brightness", ".sdr-saturation"];
pub const BRIGHTNESS: (i32, i32) = (80, 600);
pub const SATURATION: (i32, i32) = (50, 200);
const SMALLEST: f64 = 0.5;
const LARGEST: f64 = 4.0;
const SCALES: [f64; 9] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];

type Rows = Vec<Vec<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Mode {
    pub width: i32,
    pub height: i32,
    pub rate: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "i64")]
pub enum Rotation {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Wish")]
pub enum Vrr {
    #[default]
    Off,
    Fullscreen,
    Always,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Wish {
    Switch(bool),
    Name(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub brightness: i32,
    pub saturation: i32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Display {
    pub on: bool,
    pub mode: Option<Mode>,
    pub scale: f64,
    pub rotation: Rotation,
    pub vrr: Vrr,
    pub tearing: bool,
    pub hdr: bool,
    pub sdr_brightness: i32,
    pub sdr_saturation: i32,
    pub profile: String,
    pub workspaces: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Displays {
    pub main: Option<String>,
    pub arrangement: Rows,
    pub workspaces: u32,
    pub order: Vec<String>,
    #[serde(flatten)]
    pub screens: BTreeMap<String, Display>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: i32,
    pub height: i32,
    pub refresh: i32,
    pub is_preferred: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub name: String,
    pub make: String,
    pub model: String,
    pub modes: Vec<Shape>,
    pub can_vrr: bool,
    pub can_tear: bool,
    pub can_hdr: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub name: String,
    pub is_on: bool,
    pub is_main: bool,
    pub mode: Option<usize>,
    pub scale: f64,
    pub rotation: Rotation,
    pub vrr: Vrr,
    pub tearing: bool,
    pub hdr: Option<Hdr>,
    pub profile: String,
    pub workspaces: Vec<u32>,
    pub area: Area,
}

#[derive(Default)]
struct Known {
    screens: Vec<Screen>,
    devices: Vec<String>,
    pads: Vec<Layout>,
    trial: BTreeMap<String, Option<toml_edit::Value>>,
    number: u64,
}

#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Known>>);

impl TryFrom<String> for Mode {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let read = || {
            let (size, rate) = match text.split_once('@') {
                Some((size, rate)) => (size, Some(rate.parse::<f64>().ok()?)),
                None => (text.as_str(), None),
            };
            let (width, height) = size.split_once('x')?;
            let mode = Self {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
                rate,
            };
            let is_real = mode.width > 0
                && mode.height > 0
                && rate.is_none_or(|rate| rate.is_finite() && rate > 0.0);
            is_real.then_some(mode)
        };
        read().ok_or_else(|| format!("{text} is not a mode such as 1920x1080 or 2560x1440@120"))
    }
}

impl TryFrom<i64> for Rotation {
    type Error = String;

    fn try_from(degrees: i64) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|rotation| rotation.degrees() == degrees)
            .ok_or_else(|| format!("the rotation {degrees} is not 0, 90, 180 or 270 degrees"))
    }
}

impl TryFrom<Wish> for Vrr {
    type Error = String;

    fn try_from(wish: Wish) -> Result<Self, String> {
        match wish {
            Wish::Switch(true) => Ok(Self::Fullscreen),
            Wish::Switch(false) => Ok(Self::Off),
            Wish::Name(name) => Self::ALL
                .into_iter()
                .find(|known| known.name() == name)
                .ok_or_else(|| {
                    format!("the variable refresh rate {name} is not off, fullscreen or always")
                }),
        }
    }
}

impl Vrr {
    pub const ALL: [Self; 3] = [Self::Off, Self::Fullscreen, Self::Always];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Fullscreen => "fullscreen",
            Self::Always => "always",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Fullscreen => "For the window in fullscreen",
            Self::Always => "Always",
        }
    }
}

impl Rotation {
    pub const ALL: [Self; 4] = [Self::None, Self::Quarter, Self::Half, Self::ThreeQuarters];

    pub fn degrees(self) -> i64 {
        match self {
            Self::None => 0,
            Self::Quarter => 90,
            Self::Half => 180,
            Self::ThreeQuarters => 270,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::None => "Not turned",
            Self::Quarter => "90° clockwise",
            Self::Half => "Upside down",
            Self::ThreeQuarters => "270° clockwise",
        }
    }
}

impl Default for Display {
    fn default() -> Self {
        Self {
            on: true,
            mode: None,
            scale: 1.0,
            rotation: Rotation::None,
            vrr: Vrr::Off,
            tearing: false,
            hdr: false,
            sdr_brightness: 203,
            sdr_saturation: 100,
            profile: String::new(),
            workspaces: Vec::new(),
        }
    }
}

impl Mode {
    pub(crate) fn text(self) -> String {
        let size = format!("{}x{}", self.width, self.height);
        match self.rate {
            Some(rate) => format!("{size}@{}", short(rate)),
            None => size,
        }
    }

    fn label(self) -> String {
        let size = format!("{} × {}", self.width, self.height);
        match self.rate {
            Some(rate) => format!("{size}, {} Hz", short(rate)),
            None => size,
        }
    }
}

impl Shape {
    pub(crate) fn rate(&self) -> f64 {
        f64::from(self.refresh) / 1000.0
    }

    pub(crate) fn mode(&self) -> Mode {
        Mode {
            width: self.width,
            height: self.height,
            rate: Some(self.rate()),
        }
    }
}

impl Screen {
    pub(crate) fn title(&self) -> String {
        match self.label() {
            Some(label) => format!("{}, {label}", self.name),
            None => self.name.clone(),
        }
    }

    fn label(&self) -> Option<String> {
        [&self.model, &self.make]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
    }

    pub(crate) fn fitting(&self, wanted: Mode) -> Option<usize> {
        let fitting = self
            .modes
            .iter()
            .enumerate()
            .filter(|(_, mode)| (mode.width, mode.height) == (wanted.width, wanted.height));
        match wanted.rate {
            Some(rate) => fitting
                .map(|(at, mode)| (at, (mode.rate() - rate).abs()))
                .filter(|(_, distance)| *distance < 1.0)
                .min_by(|one, other| one.1.total_cmp(&other.1))
                .map(|(at, _)| at),
            None => fitting
                .max_by_key(|(at, mode)| (mode.refresh, std::cmp::Reverse(*at)))
                .map(|(at, _)| at),
        }
    }

    pub(crate) fn mode(&self, wanted: Option<Mode>) -> Option<usize> {
        wanted
            .and_then(|wanted| self.fitting(wanted))
            .or_else(|| self.modes.iter().position(|mode| mode.is_preferred))
            .or((!self.modes.is_empty()).then_some(0))
    }
}

impl Displays {
    pub fn check(&self) -> Result<(), String> {
        let names = self.main.iter().chain(self.screens.keys());
        let names = names.chain(&self.order);
        for name in names.chain(self.arrangement.iter().flatten()) {
            let fits = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
            if name.is_empty() || !name.chars().all(fits) {
                return Err(format!("{name} is not the name of a screen such as DP-1"));
            }
        }
        if self.workspaces > MOST_WORKSPACES {
            return Err(format!(
                "displays.workspaces has to be between 0 and {MOST_WORKSPACES}"
            ));
        }
        for (name, display) in &self.screens {
            let scale = display.scale;
            if !(SMALLEST..=LARGEST).contains(&scale) {
                return Err(format!(
                    "displays.{name}.scale has to be between {SMALLEST} and {LARGEST}"
                ));
            }
            let name_of = |part: &str| format!("displays.{name}.{part}");
            let brightness = display.sdr_brightness;
            config::within(&name_of("sdr-brightness"), brightness, BRIGHTNESS)?;
            let saturation = display.sdr_saturation;
            config::within(&name_of("sdr-saturation"), saturation, SATURATION)?;
            if display.workspaces.contains(&0) {
                return Err(format!("displays.{name}.workspaces start with 1"));
            }
        }
        Ok(())
    }

    pub fn leaves_one_on(&self, screens: &[Screen]) -> bool {
        let is_on = |screen: &Screen| self.screens.get(&screen.name).is_none_or(|own| own.on);
        screens.is_empty() || screens.iter().any(is_on)
    }

    pub fn resolve(&self, screens: &[Screen]) -> Vec<Placed> {
        let mut placed: Vec<Placed> = screens
            .iter()
            .map(|screen| {
                let own = self.screens.get(&screen.name).cloned().unwrap_or_default();
                let mode = screen.mode(own.mode);
                Placed {
                    name: screen.name.clone(),
                    is_on: own.on && mode.is_some(),
                    is_main: false,
                    mode,
                    scale: own.scale,
                    rotation: own.rotation,
                    vrr: if screen.can_vrr { own.vrr } else { Vrr::Off },
                    tearing: own.tearing && screen.can_tear,
                    hdr: (own.hdr && screen.can_hdr).then_some(Hdr {
                        brightness: own.sdr_brightness,
                        saturation: own.sdr_saturation,
                    }),
                    profile: own.profile.clone(),
                    workspaces: Vec::new(),
                    area: mode
                        .map(|at| Area::from_size(size(&screen.modes[at], own.scale, own.rotation)))
                        .unwrap_or_default(),
                }
            })
            .collect();
        if placed.iter().all(|screen| !screen.is_on)
            && let Some(at) = self.main_of(&placed, |screen| screen.mode.is_some())
        {
            placed[at].is_on = true;
        }
        let on: Vec<&str> = placed
            .iter()
            .filter(|screen| screen.is_on)
            .map(|screen| screen.name.as_str())
            .collect();
        let rows: Vec<Vec<usize>> = arranged(&self.arrangement, &on)
            .iter()
            .map(|row| {
                row.iter()
                    .filter_map(|name| placed.iter().position(|screen| screen.name == *name))
                    .collect()
            })
            .collect();
        let sizes: Vec<Vec<Size<i32, Logical>>> = rows
            .iter()
            .map(|row| row.iter().map(|at| placed[*at].area.size).collect())
            .collect();
        for (at, area) in rows.iter().flatten().zip(in_rows(&sizes)) {
            placed[*at].area = area;
        }
        let names = rows.iter().flatten().map(|at| placed[*at].name.clone());
        let mut shares = self.shares(&names.collect::<Vec<_>>());
        for screen in &mut placed {
            screen.workspaces = shares.remove(&screen.name).unwrap_or_default();
        }
        for screen in placed.iter_mut().filter(|screen| !screen.is_on) {
            screen.area = Area::default();
        }
        if let Some(at) = self.main_of(&placed, |screen| screen.is_on) {
            placed[at].is_main = true;
        }
        placed
    }

    fn main_of(&self, placed: &[Placed], can_be: impl Fn(&Placed) -> bool) -> Option<usize> {
        let usable = || placed.iter().enumerate().filter(|(_, one)| can_be(one));
        let surface = |one: &Placed| i64::from(one.area.size.w) * i64::from(one.area.size.h);
        usable()
            .find(|(_, one)| self.main.as_ref() == Some(&one.name))
            .or_else(|| {
                usable().min_by(|(_, one), (_, other)| {
                    surface(other)
                        .cmp(&surface(one))
                        .then_with(|| by_name(&one.name, &other.name))
                })
            })
            .map(|(at, _)| at)
    }

    pub(crate) fn page(&self, screens: &[Screen], is_tried: bool) -> Option<Page> {
        if screens.is_empty() {
            return None;
        }
        let placed = self.resolve(screens);
        let new = vec![
            Field::action(KEEP, "Keep these display settings", "Keep").only_if(is_tried),
            Field::action(UNDO, "Go back to the settings before", "Undo").only_if(is_tried),
        ];
        let mut groups = vec![
            Group::new("New display settings", new)
                .note("They are undone after 20 seconds if they are not kept."),
        ];
        if screens.len() > 1 {
            groups.push(self.all(screens));
        }
        groups.extend(
            screens
                .iter()
                .zip(&placed)
                .map(|(screen, placed)| self.one(screen, placed, screens.len() > 1)),
        );
        Some(Page::new("Displays", groups))
    }

    fn sharing(&self, present: &[String]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let order = if self.order.is_empty() {
            present
        } else {
            &self.order
        };
        for name in order {
            let is_on = self.screens.get(name).is_none_or(|own| own.on);
            if is_on && !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    fn shares(&self, present: &[String]) -> BTreeMap<String, Vec<u32>> {
        let mut shares: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        if self.workspaces > 0 {
            let names = self.sharing(present);
            let parts = split(self.workspaces, names.len()).into_iter();
            shares.extend(names.into_iter().zip(parts.map(Iterator::collect)));
        }
        for (name, own) in &self.screens {
            for part in shares.values_mut() {
                part.retain(|number| !own.workspaces.contains(number));
            }
            let share = shares.entry(name.clone()).or_default();
            share.extend(&own.workspaces);
            if self.workspaces > 0 {
                share.sort_unstable();
            }
        }
        shares
    }

    fn even(&self, present: &[String]) -> (u32, Vec<String>) {
        if self.workspaces > 0 {
            return (self.workspaces, self.sharing(present));
        }
        let own = self.screens.iter();
        let own = own.filter(|(_, own)| own.on && !own.workspaces.is_empty());
        let mut own: Vec<(Vec<u32>, &String)> = own
            .map(|(name, own)| {
                let mut numbers = own.workspaces.clone();
                numbers.sort_unstable();
                (numbers, name)
            })
            .collect();
        own.sort_unstable();
        let count: usize = own.iter().map(|(numbers, _)| numbers.len()).sum();
        let count = u32::try_from(count).unwrap_or_default();
        let parts = split(count, own.len()).into_iter();
        let is_even = own
            .iter()
            .zip(parts)
            .all(|((numbers, _), part)| numbers.iter().copied().eq(part));
        if count > 0 && count <= MOST_WORKSPACES && is_even {
            (
                count,
                own.into_iter().map(|(_, name)| name.clone()).collect(),
            )
        } else {
            (0, self.sharing(present))
        }
    }

    fn present(&self, screens: &[Screen]) -> (Vec<Monitor>, Rows) {
        let placed = self.resolve(screens);
        let on = || {
            let all = screens.iter().zip(&placed);
            all.filter(|(_, placed)| placed.is_on)
        };
        let monitors = on().map(|(screen, placed)| Monitor {
            name: screen.name.clone(),
            label: screen.label(),
            width: placed.area.size.w.into(),
            height: placed.area.size.h.into(),
            ..Monitor::default()
        });
        let names: Vec<&str> = on().map(|(screen, _)| screen.name.as_str()).collect();
        (monitors.collect(), arranged(&self.arrangement, &names))
    }

    pub(crate) fn split(&self, screens: &[Screen]) -> Option<Group> {
        if screens.is_empty() {
            return None;
        }
        let (monitors, rows) = self.present(screens);
        let present: Vec<String> = rows.iter().flatten().cloned().collect();
        let (count, order) = self.even(&present);
        let most = f64::from(MOST_WORKSPACES);
        let number = Field::number(COUNT, "Workspaces", count.into(), 0.0, (0.0, most, 1.0));
        if monitors.len() < 2 && order.len() < 2 {
            let number = number.help("With 0, there are as many as you open.");
            return Some(Group::new("Number of workspaces", vec![number]));
        }
        let number = number.help(
            "Shared evenly, and the first displays get the rest. With 0, the page Displays has the numbers of each.",
        );
        let names = screens.iter().map(|screen| screen.name.clone());
        let mut names: Vec<String> = names.collect();
        for name in &order {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        let options = names.iter().map(|name| {
            let screen = screens.iter().find(|screen| screen.name == *name);
            let title = screen.map_or_else(|| format!("{name}, not connected"), Screen::title);
            Choice::new(name, title)
        });
        let list = Field::list(ORDER, "Displays", &order, &present, options.collect(), "Add a display")
            .help("The first one gets the first numbers. One that is not in the list shows the next free workspace.");
        let mut scene = Field::monitors(SPLIT, "Preview", &rows, monitors);
        if let Kind::Monitors { live, fixed, .. } = &mut scene.kind {
            let roles = [("count", COUNT), ("order", ORDER)];
            let roles = roles.map(|(role, id)| (role.to_owned(), id.to_owned()));
            *fixed = true;
            let shares = serde_json::to_value(self.shares(&present)).unwrap_or_default();
            *live = Some(Box::new(Live {
                values: [("own".to_owned(), shares)].into(),
                fields: roles.into(),
                tip: Some("The workspaces of each display.".into()),
                ..Live::default()
            }));
        }
        let group = Group::new("Workspaces of the displays", vec![scene, number, list]);
        Some(group)
    }

    pub(crate) fn is_split(id: &str) -> bool {
        [COUNT, ORDER].contains(&id)
    }

    pub(crate) fn resplit(&self, screens: &[Screen], wanted: &Changes) -> Vec<Change> {
        if !wanted.keys().any(|id| Self::is_split(id)) {
            return Vec::new();
        }
        let (_, rows) = self.present(screens);
        let present: Vec<String> = rows.into_iter().flatten().collect();
        let (count, order) = self.even(&present);
        let count = match wanted.get(COUNT) {
            Some(own) => own.as_f64().unwrap_or_default().round() as u32,
            None => count,
        };
        let order = match wanted.get(ORDER) {
            Some(own) => serde_json::from_value(own.clone()).unwrap_or_default(),
            None => order,
        };
        let shares = self.shares(&present);
        let lists = self.screens.keys().chain(shares.keys());
        let lists: BTreeSet<&String> = lists.collect();
        let lists = lists.into_iter().map(|name| {
            let own = shares.get(name).filter(|own| count == 0 && !own.is_empty());
            let own = own.map(|own| {
                let numbers = own.iter().map(|number| i64::from(*number));
                numbers.collect::<toml_edit::Array>().into()
            });
            (format!("{ID}{name}{WORKSPACES}"), own)
        });
        let names: toml_edit::Array = order.iter().map(String::as_str).collect();
        let order = (order != present && !order.is_empty()).then(|| names.into());
        let count = (count > 0).then(|| i64::from(count).into());
        let own = [(COUNT.to_owned(), count), (ORDER.to_owned(), order)];
        lists.chain(own).collect()
    }

    fn all(&self, screens: &[Screen]) -> Group {
        let (monitors, rows) = self.present(screens);
        let mut options: Vec<Choice> = screens
            .iter()
            .map(|screen| Choice::new(&screen.name, screen.title()))
            .collect();
        if let Some(main) = &self.main
            && screens.iter().all(|screen| screen.name != *main)
        {
            options.push(Choice::new(main, format!("{main}, not connected")));
        }
        let fields = vec![
            Field::monitors(ARRANGEMENT, "Arrangement", &rows, monitors)
                .help("Where the monitors stand on your desk."),
            unset(
                MAIN,
                "Main screen",
                self.main.as_deref(),
                options,
                "The largest screen",
            )
            .help("The pointer starts here, and the first window opens here."),
        ];
        Group::new("All monitors", fields)
    }

    fn one(&self, screen: &Screen, placed: &Placed, can_be_off: bool) -> Group {
        let own = self.screens.get(&screen.name).cloned().unwrap_or_default();
        let id = |name: &str| format!("{ID}{}.{name}", screen.name);
        let mut modes: Vec<Choice> = Vec::new();
        let mut offer = |mode: Mode| {
            let text = mode.text();
            if modes.iter().all(|known| known.value != text) {
                modes.push(Choice::new(text, mode.label()));
            }
        };
        for shape in &screen.modes {
            offer(shape.mode());
        }
        let mode = own.mode.map(|wanted| {
            let near = wanted.rate.and_then(|_| screen.fitting(wanted));
            let mode = near.map_or(wanted, |at| screen.modes[at].mode());
            offer(mode);
            mode.text()
        });
        let scales = SCALES
            .iter()
            .map(|scale| Choice::new(scale.to_string(), format!("{}%", short(scale * 100.0))))
            .collect();
        let turns = Rotation::ALL
            .iter()
            .map(|rotation| Choice::new(rotation.degrees().to_string(), rotation.label()))
            .collect();
        let mut fields = Vec::new();
        if can_be_off {
            fields.push(Field::toggle(&id("on"), "In use", placed.is_on, true));
        }
        fields.extend([
            unset(
                &id("mode"),
                "Resolution",
                mode.as_deref(),
                modes,
                "Chosen by the monitor",
            ),
            Field::free_choice(
                &id("scale"),
                "Scale",
                &own.scale.to_string(),
                "1",
                scales,
                Free {
                    min: SMALLEST,
                    max: LARGEST,
                    times: 100.0,
                    unit: Some("%".into()),
                },
            ),
            Field::choice(
                &id("rotation"),
                "Rotation",
                &own.rotation.degrees().to_string(),
                "0",
                turns,
            ),
        ]);
        if screen.can_vrr {
            let kinds = Vrr::ALL
                .iter()
                .map(|kind| Choice::new(kind.name(), kind.label()))
                .collect();
            let label = "Variable refresh rate";
            let help = "The screen waits for the next picture of a game.";
            let field = Field::choice(&id("vrr"), label, own.vrr.name(), "off", kinds);
            fields.push(field.help(help));
        }
        if screen.can_tear {
            let help = "Fullscreen games that ask for it show pictures at once. Parts of two pictures can be visible.";
            let label = "Tearing in games";
            let field = Field::toggle(&id("tearing"), label, own.tearing, false);
            fields.push(field.help(help));
        }
        if screen.can_hdr {
            fields.extend(light(&own, id));
        }
        fields.push(
            Field::text(&id("profile"), "Colour profile", &own.profile, "")
                .help("Path of an ICC file. It is not used while HDR is on."),
        );
        let is_split = self.workspaces > 0;
        let numbers = if is_split {
            &placed.workspaces
        } else {
            &own.workspaces
        };
        let numbers: Vec<String> = numbers.iter().map(ToString::to_string).collect();
        let (id, numbers) = (id("workspaces"), numbers.join(", "));
        fields.push(if is_split {
            Field::fact(&id, "Workspaces", &numbers)
                .help("They are shared out on the page Workspaces.")
        } else {
            Field::text(&id, "Workspaces", &numbers, "")
                .help("Such as 1, 2, 3. Empty takes the next free one.")
        });
        Group::new(&screen.title(), fields)
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn written(&self, id: &str, value: &Value) -> Option<toml_edit::Value> {
        if id == ARRANGEMENT {
            let rows: Rows = serde_json::from_value(value.clone()).ok()?;
            let row = |row: &Vec<String>| -> toml_edit::Array {
                row.iter().map(String::as_str).collect()
            };
            let rows: toml_edit::Array = merged(&self.arrangement, rows).iter().map(row).collect();
            return Some(rows.into());
        }
        if id.ends_with(WORKSPACES) {
            let text = value.as_str()?;
            let words = text.split([',', ' ']).filter(|word| !word.is_empty());
            let numbers = words.map(|word| {
                word.parse::<i64>()
                    .map_or_else(|_| word.into(), toml_edit::Value::from)
            });
            return Some(numbers.collect::<toml_edit::Array>().into());
        }
        match value {
            Value::Bool(value) => Some((*value).into()),
            Value::Number(number) => number.as_f64().map(|number| (number.round() as i64).into()),
            Value::String(text) => Some(text.parse().unwrap_or_else(|_| text.as_str().into())),
            _ => None,
        }
    }
}

impl Shared {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn screens(&self) -> Vec<Screen> {
        self.known().screens.clone()
    }

    pub fn set_screens(&self, screens: Vec<Screen>) {
        self.known().screens = screens;
    }

    pub(crate) fn devices(&self) -> Vec<String> {
        self.known().devices.clone()
    }

    pub(crate) fn set_devices(&self, devices: Vec<String>) {
        self.known().devices = devices;
    }

    pub(crate) fn pads(&self) -> Vec<Layout> {
        self.known().pads.clone()
    }

    pub(crate) fn set_pads(&self, pads: Vec<Layout>) {
        self.known().pads = pads;
    }

    pub(crate) fn trial(&self) -> Vec<Change> {
        let known = self.known();
        let trial = known.trial.iter();
        trial
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect()
    }

    pub(crate) fn is_tried(&self) -> bool {
        !self.known().trial.is_empty()
    }

    pub(crate) fn tried(&self, text: &str) -> Result<String, String> {
        let trial = self.trial();
        if trial.is_empty() {
            return Ok(text.to_owned());
        }
        config::changed(text, &trial)
    }

    pub(crate) fn start(&self, changes: Vec<Change>) -> u64 {
        let mut known = self.known();
        known.trial.extend(changes);
        known.number += 1;
        known.number
    }

    pub(crate) fn end(&self) {
        self.known().trial.clear();
    }

    pub(crate) fn end_of(&self, number: u64) -> bool {
        let mut known = self.known();
        let is_open = known.number == number && !known.trial.is_empty();
        if is_open {
            known.trial.clear();
        }
        is_open
    }
}

pub(crate) fn is_risky(id: &str) -> bool {
    id.starts_with(ID)
        && ![MAIN, ARRANGEMENT, COUNT, ORDER].contains(&id)
        && !SAFE.iter().any(|name| id.ends_with(name))
}

pub(crate) fn is_own(id: &str) -> bool {
    id.starts_with(ID)
}

fn short(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn light(own: &Display, id: impl Fn(&str) -> String) -> [Field; 3] {
    let usual = Display::default();
    let range = |(min, max): (i32, i32), step: f64| (min.into(), max.into(), step);
    [
        Field::toggle(&id("hdr"), "HDR", own.hdr, usual.hdr)
            .help("Screenshots and screen sharing stay without HDR."),
        Field::number(
            &id("sdr-brightness"),
            "Brightness of everything else",
            own.sdr_brightness.into(),
            usual.sdr_brightness.into(),
            range(BRIGHTNESS, 1.0),
        )
        .unit("nits")
        .help("How bright white is in programs without HDR, while HDR is on."),
        Field::number(
            &id("sdr-saturation"),
            "Colours of everything else",
            own.sdr_saturation.into(),
            usual.sdr_saturation.into(),
            range(SATURATION, 1.0),
        )
        .unit("%")
        .help("How strong the colours of programs without HDR are, while HDR is on."),
    ]
}

fn unset(id: &str, label: &str, value: Option<&str>, options: Vec<Choice>, unset: &str) -> Field {
    let kind = Kind::Choice {
        options,
        unset: Some(unset.into()),
    };
    Field::new(id, label, value.into(), Value::Null, kind)
}

pub(crate) fn size(shape: &Shape, scale: f64, rotation: Rotation) -> Size<i32, Logical> {
    #[allow(clippy::cast_possible_truncation)]
    let side = |side: i32| ((f64::from(side) / scale).round() as i32).max(1);
    let (width, height) = (side(shape.width), side(shape.height));
    match rotation {
        Rotation::None | Rotation::Half => (width, height).into(),
        Rotation::Quarter | Rotation::ThreeQuarters => (height, width).into(),
    }
}

fn by_name(one: &str, other: &str) -> Ordering {
    let split = |name: &str| {
        let start = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let number: u64 = name[start..].parse().unwrap_or(0);
        (name[..start].to_owned(), number)
    };
    split(one).cmp(&split(other))
}

fn place(rows: &Rows, name: &str) -> Option<(usize, usize)> {
    rows.iter()
        .enumerate()
        .find_map(|(row, names)| Some((row, names.iter().position(|known| known == name)?)))
}

fn add(rows: &mut Rows, name: &str) {
    match rows.last_mut() {
        Some(row) => row.push(name.to_owned()),
        None => rows.push(vec![name.to_owned()]),
    }
}

fn arranged(saved: &Rows, present: &[&str]) -> Rows {
    let mut rows = Rows::new();
    for names in saved {
        let mut row: Vec<String> = Vec::new();
        for name in names {
            let is_new = place(&rows, name).is_none() && !row.contains(name);
            if is_new && present.contains(&name.as_str()) {
                row.push(name.clone());
            }
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    let mut names = present.to_vec();
    names.sort_by(|one, other| by_name(one, other));
    for name in names {
        if place(&rows, name).is_none() {
            add(&mut rows, name);
        }
    }
    rows
}

pub(crate) fn merged(saved: &Rows, arranged: Rows) -> Rows {
    let mut merged = arranged;
    for row in saved {
        for (column, name) in row.iter().enumerate() {
            if place(&merged, name).is_some() {
                continue;
            }
            let before = row[..column]
                .iter()
                .rev()
                .find_map(|known| place(&merged, known));
            match before {
                Some((row, column)) => merged[row].insert(column + 1, name.clone()),
                None => add(&mut merged, name),
            }
        }
    }
    merged
}

fn in_rows(rows: &[Vec<Size<i32, Logical>>]) -> Vec<Area> {
    let width = |row: &Vec<Size<i32, Logical>>| row.iter().map(|size| size.w).sum::<i32>();
    let height = |row: &Vec<Size<i32, Logical>>| row.iter().map(|size| size.h).max().unwrap_or(0);
    let widest = rows.iter().map(width).max().unwrap_or(0);
    let mut areas = Vec::new();
    let mut top = 0;
    for (at, row) in rows.iter().enumerate() {
        let is_last = at + 1 == rows.len();
        let mut left = (widest - width(row)) / 2;
        for size in row {
            let gap = if is_last { 0 } else { height(row) - size.h };
            areas.push(Area::new((left, top + gap).into(), *size));
            left += size.w;
        }
        top += height(row);
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, modes: &[(i32, i32, i32)]) -> Screen {
        let modes = modes.iter().enumerate();
        Screen {
            name: name.into(),
            modes: modes
                .map(|(at, (width, height, refresh))| Shape {
                    width: *width,
                    height: *height,
                    refresh: *refresh,
                    is_preferred: at == 1,
                })
                .collect(),
            ..Screen::default()
        }
    }

    fn three() -> Vec<Screen> {
        let small = [(1280, 720, 60_000), (1920, 1080, 60_000)];
        let large = [
            (2560, 1440, 59_951),
            (2560, 1440, 119_998),
            (2560, 1440, 169_880),
            (1920, 1080, 60_000),
        ];
        vec![
            screen("DP-1", &small),
            screen("DP-2", &small),
            screen("DP-3", &large),
        ]
    }

    fn wanted(text: &str) -> Displays {
        config::Config::read(text).unwrap().displays
    }

    fn spaces(text: &str) -> Vec<Vec<u32>> {
        let placed = wanted(text).resolve(&three()).into_iter();
        placed.map(|screen| screen.workspaces).collect()
    }

    #[test]
    fn workspaces_are_shared_out_in_order() {
        let nine = "[displays]\nworkspaces = 9\norder = [\"DP-3\", \"DP-2\", \"DP-1\"]\n";
        assert_eq!(spaces(nine), [[7, 8, 9], [4, 5, 6], [1, 2, 3]]);
        let ten = "[displays]\nworkspaces = 10\norder = [\"DP-2\", \"DP-3\", \"DP-1\"]\n";
        assert_eq!(
            spaces(ten),
            [vec![8, 9, 10], vec![1, 2, 3, 4], vec![5, 6, 7]]
        );
        let placed = "[displays]\nworkspaces = 3\narrangement = [[\"DP-2\", \"DP-3\", \"DP-1\"]]\n";
        assert_eq!(spaces(placed), [[3], [1], [2]]);
        let away = "[displays]\nworkspaces = 4\norder = [\"HDMI-A-1\", \"DP-3\"]\n";
        assert_eq!(spaces(away), [vec![], vec![], vec![3, 4]]);
        let off = "[displays]\nworkspaces = 4\n[displays.DP-1]\non = false\n";
        assert_eq!(spaces(off), [vec![], vec![1, 2], vec![3, 4]]);
        let single = format!("{nine}[displays.DP-1]\nworkspaces = [5]\n");
        assert_eq!(
            spaces(&single),
            [vec![5, 7, 8, 9], vec![4, 6], vec![1, 2, 3]]
        );
        let lists = "[displays.DP-1]\nworkspaces = [4, 2]\n";
        assert_eq!(spaces(lists), [vec![4, 2], vec![], vec![]]);
        assert!(config::Config::read("[displays]\nworkspaces = 21\n").is_err());
        assert!(config::Config::read("[displays]\norder = [\"a b\"]\n").is_err());
    }

    #[test]
    fn the_split_replaces_the_lists_of_the_displays() {
        let text = "[displays.DP-2]\nworkspaces = [4, 5, 6]\ntearing = true\n[displays.DP-3]\nworkspaces = [1, 2, 3]\n[displays.DP-1]\nworkspaces = [7, 8, 9]\n";
        let screens = three();
        let group = wanted(text).split(&screens).unwrap();
        let [_, count, order] = &group.fields[..] else {
            panic!("not three fields");
        };
        assert_eq!(count.value, 9.0);
        assert_eq!(order.value, serde_json::json!(["DP-3", "DP-2", "DP-1"]));
        let after = |text: &str, changes: Value| {
            let changes = serde_json::from_value(changes).unwrap();
            let changes = wanted(text).resplit(&screens, &changes);
            config::changed(text, &changes).unwrap()
        };
        let ten = after(text, serde_json::json!({COUNT: 10}));
        assert_eq!(
            spaces(&ten),
            [vec![8, 9, 10], vec![5, 6, 7], vec![1, 2, 3, 4]]
        );
        let own = &wanted(&ten).screens["DP-2"];
        assert!(own.tearing && own.workspaces.is_empty());
        let other = after(&ten, serde_json::json!({ORDER: ["DP-2", "DP-3", "DP-1"]}));
        assert_eq!(
            spaces(&other),
            [vec![8, 9, 10], vec![1, 2, 3, 4], vec![5, 6, 7]]
        );
        let none = after(&other, serde_json::json!({COUNT: null}));
        assert_eq!(wanted(&none).workspaces, 0);
        assert_eq!(spaces(&none), spaces(&other));
        let early = after("", serde_json::json!({ORDER: ["DP-2", "DP-3"]}));
        assert_eq!(wanted(&early).order, ["DP-2", "DP-3"]);
        let group = wanted(&early).split(&screens).unwrap();
        assert_eq!(group.fields[2].value, serde_json::json!(["DP-2", "DP-3"]));
        let four = after(&early, serde_json::json!({COUNT: 4}));
        assert_eq!(spaces(&four), [vec![], vec![1, 2], vec![3, 4]]);
        let odd = wanted("[displays.DP-1]\nworkspaces = [2, 5]\n");
        assert_eq!(odd.split(&screens).unwrap().fields[1].value, 0.0);
    }

    fn places(placed: &[Placed]) -> Vec<(i32, i32, i32, i32)> {
        let place = |area: &Area| (area.loc.x, area.loc.y, area.size.w, area.size.h);
        placed.iter().map(|screen| place(&screen.area)).collect()
    }

    fn main(placed: &[Placed]) -> Vec<&str> {
        let main = placed.iter().filter(|screen| screen.is_main);
        main.map(|screen| screen.name.as_str()).collect()
    }

    #[test]
    fn screens_that_are_not_in_the_file_are_beside_each_other() {
        let placed = Displays::default().resolve(&three());
        assert_eq!(
            places(&placed),
            [
                (0, 0, 1920, 1080),
                (1920, 0, 1920, 1080),
                (3840, 0, 2560, 1440)
            ]
        );
        assert!(placed.iter().all(|one| one.is_on && one.mode == Some(1)));
        assert_eq!(main(&placed), ["DP-3"]);
        assert_eq!(Displays::default().resolve(&[]), []);
    }

    #[test]
    fn screens_stand_as_they_are_arranged() {
        let own = wanted(
            "[displays]\nmain = \"DP-2\"\narrangement = [[\"DP-3\", \"DP-9\"], [\"DP-1\", \"DP-2\"]]\n[displays.DP-3]\nrotation = 90\nscale = 2",
        );
        let placed = own.resolve(&three());
        assert_eq!(
            places(&placed),
            [
                (0, 1280, 1920, 1080),
                (1920, 1280, 1920, 1080),
                (1560, 0, 720, 1280)
            ]
        );
        assert_eq!(main(&placed), ["DP-2"]);
    }

    #[test]
    fn modes_are_chosen_by_size_and_rate() {
        for (mode, at) in [
            ("2560x1440@120", 1),
            ("2560x1440@60", 0),
            ("2560x1440", 2),
            ("1920x1080", 3),
            ("2560x1440@75", 1),
            ("3840x2160@60", 1),
        ] {
            let own = wanted(&format!("[displays.DP-3]\nmode = \"{mode}\""));
            assert_eq!(own.resolve(&three())[2].mode, Some(at), "{mode}");
        }
        let one = [screen("DP-1", &[(800, 600, 60_000)])];
        assert_eq!(Displays::default().resolve(&one)[0].mode, Some(0));
    }

    #[test]
    fn a_screen_that_is_off_or_gone_is_not_the_main_screen() {
        for main_screen in ["DP-3", "DP-9"] {
            let own = wanted(&format!(
                "[displays]\nmain = \"{main_screen}\"\n[displays.DP-3]\non = false"
            ));
            let placed = own.resolve(&three());
            assert_eq!(main(&placed), ["DP-1"]);
            assert!(!placed[2].is_on);
            assert_eq!(placed[2].area, Area::default());
        }
    }

    #[test]
    fn one_screen_is_always_on() {
        let off = "[displays.DP-1]\non = false\n[displays.DP-2]\non = false\n[displays.DP-3]\non = false\n";
        for (text, on) in [
            (off.to_owned(), "DP-3"),
            (format!("[displays]\nmain = \"DP-2\"\n{off}"), "DP-2"),
        ] {
            let own = wanted(&text);
            let placed = own.resolve(&three());
            let names: Vec<&str> = placed
                .iter()
                .filter(|screen| screen.is_on)
                .map(|screen| screen.name.as_str())
                .collect();
            assert_eq!((names, main(&placed)), (vec![on], vec![on]));
            assert!(!own.leaves_one_on(&three()));
        }
        let without = screen("DP-1", &[]);
        assert!(!Displays::default().resolve(&[without])[0].is_on);
    }

    #[test]
    fn unplugged_screens_keep_their_place() {
        let rows = |rows: &[&[&str]]| -> Rows {
            let row = |row: &&[&str]| row.iter().map(|name| (*name).to_owned()).collect();
            rows.iter().map(row).collect()
        };
        let saved = rows(&[&["A", "B", "C"], &["D"]]);
        assert_eq!(arranged(&saved, &["C", "A"]), rows(&[&["A", "C"]]));
        assert_eq!(
            merged(&saved, rows(&[&["C", "A"]])),
            rows(&[&["C", "A", "B", "D"]])
        );
        assert_eq!(
            arranged(&rows(&[&["A", "A"], &["A"]]), &["DP-10", "DP-9", "A"]),
            rows(&[&["A", "DP-9", "DP-10"]])
        );
    }

    #[test]
    fn values_of_the_file_are_shown() {
        let own = wanted(
            "[displays]\nmain = \"DP-9\"\n[displays.DP-3]\nmode = \"2560x1440@60\"\nscale = 1.3\n[displays.DP-1]\nmode = \"640x480\"",
        );
        let page = own.page(&three(), false).unwrap();
        let field = |id: &str| {
            let mut fields = page.groups.iter().flat_map(|group| &group.fields);
            fields.find(|field| field.id == id).unwrap().clone()
        };
        for (id, value, label) in [
            ("displays.main", "DP-9", "DP-9, not connected"),
            (
                "displays.DP-3.mode",
                "2560x1440@59.95",
                "2560 × 1440, 59.95 Hz",
            ),
            ("displays.DP-3.scale", "1.3", "130%"),
            ("displays.DP-1.mode", "640x480", "640 × 480"),
        ] {
            let field = field(id);
            assert_eq!(field.value, value);
            let Kind::Choice { options, .. } = field.kind else {
                panic!("{id} is not a choice");
            };
            let option = options.iter().find(|option| option.value == value);
            assert_eq!(option.unwrap().label, label);
        }
        assert!(page.groups.iter().all(|group| {
            let mut ids = group.fields.iter().map(|field| &field.id);
            ids.all(|id| !id.ends_with(".vrr"))
        }));
    }

    #[test]
    fn the_variable_refresh_rate_has_a_name_or_is_a_switch() {
        let mut screens = three();
        screens[2].can_vrr = true;
        for (text, vrr) in [
            ("true", Vrr::Fullscreen),
            ("false", Vrr::Off),
            ("\"off\"", Vrr::Off),
            ("\"fullscreen\"", Vrr::Fullscreen),
            ("\"always\"", Vrr::Always),
        ] {
            let own = wanted(&format!(
                "[displays.DP-3]\nvrr = {text}\n[displays.DP-1]\nvrr = {text}"
            ));
            let placed = own.resolve(&screens);
            assert_eq!((placed[0].vrr, placed[2].vrr), (Vrr::Off, vrr));
        }
        let wrong = config::Config::read("[displays.DP-3]\nvrr = \"often\"");
        assert!(wrong.unwrap_err().contains("often"));
    }

    #[test]
    fn hdr_is_only_for_screens_that_can_show_it() {
        let mut screens = three();
        screens[2].can_hdr = true;
        let own = wanted(
            "[displays.DP-3]\nhdr = true\nsdr-brightness = 300\nsdr-saturation = 145\n[displays.DP-1]\nhdr = true",
        );
        let placed = own.resolve(&screens);
        assert_eq!(placed[0].hdr, None);
        let hdr = Hdr {
            brightness: 300,
            saturation: 145,
        };
        assert_eq!(placed[2].hdr, Some(hdr));
        let page = own.page(&screens, false).unwrap();
        let mut ids = page.groups.iter().flat_map(|group| &group.fields);
        assert!(ids.any(|field| field.id == "displays.DP-3.sdr-brightness"));
        assert!(is_risky("displays.DP-3.hdr") && is_risky("displays.DP-3.vrr"));
        assert!(!is_risky("displays.DP-3.sdr-brightness"));
        let written = own.written("displays.DP-3.sdr-brightness", &300.0.into());
        assert_eq!(written.unwrap().as_integer(), Some(300));
        let wrong = config::Config::read("[displays.DP-3]\nsdr-brightness = 10");
        assert!(wrong.unwrap_err().contains("sdr-brightness"));
    }
}
