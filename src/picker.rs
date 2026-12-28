use crate::lens::{Image, Lens, draw_label, font};
use crate::monitors::{Name, keep_inside};
use crate::state::State;
use serde::Deserialize;
use serde_json::{Value, json};
use smithay::backend::input::InputTime;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::input::keyboard::Keysym;
use smithay::input::pointer::RelativeMotionEvent;
use smithay::utils::{Logical, Physical, Point, Size};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::set_data_device_selection;
use std::fs::File;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

pub const ZOOMS: (i32, i32) = (2, 40);
pub const SIZES: (i32, i32) = (100, 600);
const STEP: f64 = 1.25;
const FAR: f64 = 10.0;
const LEFT_BUTTON: u32 = 0x110;
const TEXTS: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];

pub type Copied = Option<Arc<str>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Cmyk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    pub format: Format,
    pub copies: bool,
}

pub struct Frozen {
    pub image: Image,
    pub texture: Option<GlesTexture>,
    pub id: Id,
    pub monitor: Name,
    origin: Point<i32, Logical>,
}

pub struct Drawn {
    pub lens: (Point<i32, Physical>, Image),
    pub label: Option<(Point<i32, Physical>, Image)>,
}

pub struct Picker {
    wish: Wish,
    pub(crate) at: Point<f64, Logical>,
    zoom: f64,
    number: u64,
    asker: Option<UnixStream>,
    frozen: Option<Frozen>,
}

#[allow(clippy::cast_possible_truncation)]
fn percent(part: f64) -> i32 {
    (part * 100.0).round() as i32
}

#[allow(clippy::cast_possible_truncation)]
fn hue([red, green, blue]: [f64; 3], most: f64, spread: f64) -> i32 {
    let sixths = if spread == 0.0 {
        0.0
    } else if most == red {
        ((green - blue) / spread).rem_euclid(6.0)
    } else if most == green {
        (blue - red) / spread + 2.0
    } else {
        (red - green) / spread + 4.0
    };
    (sixths * 60.0).round() as i32 % 360
}

fn share(part: f64, whole: f64) -> f64 {
    if whole == 0.0 { 0.0 } else { part / whole }
}

impl Format {
    pub const ALL: [Self; 5] = [Self::Hex, Self::Rgb, Self::Hsl, Self::Hsv, Self::Cmyk];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hex => "hex",
            Self::Rgb => "rgb",
            Self::Hsl => "hsl",
            Self::Hsv => "hsv",
            Self::Cmyk => "cmyk",
        }
    }

    pub fn longest(self) -> &'static str {
        match self {
            Self::Hex => "#000000",
            Self::Rgb => "rgb(255, 255, 255)",
            Self::Hsl => "hsl(300, 100%, 100%)",
            Self::Hsv => "hsv(300, 100%, 100%)",
            Self::Cmyk => "cmyk(100%, 100%, 100%, 100%)",
        }
    }

    pub fn write(self, colour: [u8; 3]) -> String {
        let [red, green, blue] = colour;
        let parts = colour.map(|part| f64::from(part) / 255.0);
        let most = parts.into_iter().fold(0.0, f64::max);
        let least = parts.into_iter().fold(1.0, f64::min);
        let spread = most - least;
        let hue = hue(parts, most, spread);
        match self {
            Self::Hex => format!("#{red:02x}{green:02x}{blue:02x}"),
            Self::Rgb => format!("rgb({red}, {green}, {blue})"),
            Self::Hsl => {
                let light = f64::midpoint(most, least);
                let full = percent(share(spread, 1.0 - (2.0 * light - 1.0).abs()));
                format!("hsl({hue}, {full}%, {}%)", percent(light))
            }
            Self::Hsv => {
                let full = percent(share(spread, most));
                format!("hsv({hue}, {full}%, {}%)", percent(most))
            }
            Self::Cmyk => {
                let [cyan, magenta, yellow] = parts.map(|part| percent(share(most - part, most)));
                let black = percent(1.0 - most);
                format!("cmyk({cyan}%, {magenta}%, {yellow}%, {black}%)")
            }
        }
    }
}

impl Wish {
    pub fn read(words: &[String], usual: Format) -> Result<Self, String> {
        let mut wish = Self {
            format: usual,
            copies: false,
        };
        for word in words {
            if word == "copy" {
                wish.copies = true;
            } else {
                wish.format = Format::ALL
                    .into_iter()
                    .find(|format| format.name() == word)
                    .ok_or_else(|| {
                        let names = Format::ALL.map(Format::name).join(", ");
                        format!("{word} is not copy or one of {names}")
                    })?;
            }
        }
        Ok(wish)
    }
}

impl Picker {
    pub fn is_frozen(&self) -> bool {
        self.frozen.is_some()
    }

    pub fn frozen(&self) -> Option<&Frozen> {
        self.frozen.as_ref()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn pixel(&self, scale: f64) -> Point<i32, Physical> {
        let origin = self.frozen.as_ref().map(|frozen| frozen.origin);
        let at = (self.at - origin.unwrap_or_default().to_f64()).to_physical(scale);
        let last = self
            .frozen
            .as_ref()
            .map(|frozen| frozen.image.size - Size::from((1, 1)))
            .unwrap_or_default();
        let within = |at: f64, last: i32| (at.floor() as i32).clamp(0, last.max(0));
        Point::from((within(at.x, last.w), within(at.y, last.h)))
    }

    fn colour(&self, scale: f64) -> Option<String> {
        let image = &self.frozen.as_ref()?.image;
        let colour = image.colour(self.pixel(scale))?;
        Some(self.wish.format.write(colour))
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn draw(&self, size: i32, scale: f64) -> Option<Drawn> {
        let image = &self.frozen.as_ref()?.image;
        let lens = Lens {
            at: self.pixel(scale),
            zoom: ((self.zoom * scale).round() as i32).max(1),
            radius: (f64::from(size) * scale / 2.0).round() as i32,
            scale,
        };
        let longest = self.wish.format.longest();
        let label = font()
            .zip(self.colour(scale))
            .map(|(font, text)| draw_label(font, &text, longest, scale))
            .map(|label| (lens.place_label(label.size, image.size), label));
        Some(Drawn {
            lens: (lens.place(), lens.draw(image)),
            label,
        })
    }
}

fn send(mut asker: &UnixStream, answer: &Value) {
    let _ = asker.write_all(format!("{answer}\n").as_bytes());
}

pub(crate) fn paste(text: Arc<str>, file: OwnedFd) {
    std::thread::spawn(move || File::from(file).write_all(text.as_bytes()));
}

impl State {
    pub fn pick(&mut self, wish: Wish, asker: Option<UnixStream>) -> Result<u64, String> {
        if self.picker.is_some() {
            return Err("a colour is being picked already".into());
        }
        if self.is_locked() {
            return Err("the screen is locked".into());
        }
        self.picks += 1;
        self.picker = Some(Picker {
            wish,
            at: self
                .device_at
                .unwrap_or_else(|| self.pointer.current_location()),
            zoom: self.config.picker.zoom.into(),
            number: self.picks,
            asker,
            frozen: None,
        });
        self.show_cursor();
        self.redraw = true;
        Ok(self.picks)
    }

    pub fn picker(&self) -> Option<&Picker> {
        self.picker.as_ref()
    }

    pub(crate) fn wants_photograph_of(&self, monitor: &Name) -> bool {
        self.picker.as_ref().is_some_and(|picker| {
            picker.frozen.is_none() && self.monitor_at(picker.at).name == *monitor
        })
    }

    pub fn freeze(&mut self, image: Image, texture: Option<GlesTexture>) {
        let Some(at) = self.picker.as_ref().map(|picker| picker.at) else {
            return;
        };
        let monitor = self.monitor_at(at);
        let frozen = Frozen {
            image,
            texture,
            id: Id::new(),
            monitor: monitor.name.clone(),
            origin: monitor.area.loc,
        };
        if let Some(picker) = &mut self.picker {
            picker.frozen = Some(frozen);
            self.redraw = true;
        }
    }

    fn scale_of_lens(&self) -> f64 {
        self.picker
            .as_ref()
            .map_or(1.0, |picker| self.monitor_at(picker.at).scale())
    }

    pub(crate) fn thaw(&mut self) {
        if let Some(picker) = &mut self.picker {
            picker.frozen = None;
        }
    }

    pub(crate) fn give_up(&mut self, number: u64) {
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.number == number)
        {
            self.end_pick(Err("no colour was picked".into()));
        }
    }

    pub(crate) fn end_pick(&mut self, picked: Result<String, String>) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        if let Ok(colour) = &picked
            && picker.wish.copies
        {
            self.copy(colour);
        }
        if let Some(asker) = &picker.asker {
            let answer = match picked {
                Ok(colour) => json!({"ok": colour}),
                Err(error) => json!({"error": error}),
            };
            send(asker, &answer);
        }
        self.show_cursor();
        self.redraw = true;
        let at = self
            .device_at
            .unwrap_or_else(|| self.pointer.current_location());
        let still = RelativeMotionEvent {
            delta: Point::default(),
            delta_unaccel: Point::default(),
            time: InputTime::now(),
        };
        self.move_pointer(at, &still);
    }

    fn take_colour(&mut self) {
        let scale = self.scale_of_lens();
        if let Some(colour) = self.picker.as_ref().and_then(|picker| picker.colour(scale)) {
            self.end_pick(Ok(colour));
        }
    }

    fn drop_pick(&mut self) {
        self.end_pick(Err("no colour was picked".into()));
    }

    pub(crate) fn move_lens(&mut self, by: Point<f64, Logical>) {
        let Some(from) = self.picker.as_ref().map(|picker| picker.at) else {
            return;
        };
        let to = keep_inside(&self.areas(), from + by);
        let monitor = self.monitor_at(to).name.clone();
        if let Some(picker) = &mut self.picker {
            picker.at = to;
            picker.frozen.take_if(|frozen| frozen.monitor != monitor);
            self.redraw = true;
        }
    }

    pub(crate) fn zoom_lens(&mut self, steps: f64) {
        if let Some(picker) = &mut self.picker {
            let (least, most) = (f64::from(ZOOMS.0), f64::from(ZOOMS.1));
            picker.zoom = (picker.zoom * STEP.powf(steps)).clamp(least, most);
            self.redraw = true;
        }
    }

    pub(crate) fn press_on_lens(&mut self, button: u32) {
        if button == LEFT_BUTTON {
            self.take_colour();
        } else {
            self.drop_pick();
        }
    }

    pub(crate) fn key_on_lens(&mut self, key: Keysym, is_far: bool) {
        let pixels = if is_far { FAR } else { 1.0 };
        let step = pixels / self.scale_of_lens();
        match key {
            Keysym::Escape => self.drop_pick(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.take_colour(),
            Keysym::Left | Keysym::h => self.move_lens((-step, 0.0).into()),
            Keysym::Right | Keysym::l => self.move_lens((step, 0.0).into()),
            Keysym::Up | Keysym::k => self.move_lens((0.0, -step).into()),
            Keysym::Down | Keysym::j => self.move_lens((0.0, step).into()),
            Keysym::plus | Keysym::equal | Keysym::KP_Add => self.zoom_lens(1.0),
            Keysym::minus | Keysym::KP_Subtract => self.zoom_lens(-1.0),
            _ => {}
        }
    }

    pub fn copy(&mut self, text: &str) {
        let kinds: Vec<String> = TEXTS.map(str::to_owned).into();
        let copied = Some(Arc::from(text));
        set_data_device_selection(&self.display, &self.seat, kinds.clone(), copied);
        if let Some(xwm) = &mut self.xwm
            && let Err(error) = xwm.new_selection(SelectionTarget::Clipboard, Some(kinds))
        {
            eprintln!("zestwm: offering the clipboard to X11 programs: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_written_in_every_format() {
        for (colour, wanted) in [
            (
                [0, 217, 251],
                [
                    "#00d9fb",
                    "rgb(0, 217, 251)",
                    "hsl(188, 100%, 49%)",
                    "hsv(188, 100%, 98%)",
                    "cmyk(100%, 14%, 0%, 2%)",
                ],
            ),
            (
                [255, 255, 255],
                [
                    "#ffffff",
                    "rgb(255, 255, 255)",
                    "hsl(0, 0%, 100%)",
                    "hsv(0, 0%, 100%)",
                    "cmyk(0%, 0%, 0%, 0%)",
                ],
            ),
            (
                [0, 0, 0],
                [
                    "#000000",
                    "rgb(0, 0, 0)",
                    "hsl(0, 0%, 0%)",
                    "hsv(0, 0%, 0%)",
                    "cmyk(0%, 0%, 0%, 100%)",
                ],
            ),
            (
                [255, 0, 1],
                [
                    "#ff0001",
                    "rgb(255, 0, 1)",
                    "hsl(0, 100%, 50%)",
                    "hsv(0, 100%, 100%)",
                    "cmyk(0%, 100%, 100%, 0%)",
                ],
            ),
            (
                [180, 90, 200],
                [
                    "#b45ac8",
                    "rgb(180, 90, 200)",
                    "hsl(289, 50%, 57%)",
                    "hsv(289, 55%, 78%)",
                    "cmyk(10%, 55%, 0%, 22%)",
                ],
            ),
        ] {
            assert_eq!(Format::ALL.map(|format| format.write(colour)), wanted);
        }
    }

    #[test]
    fn no_colour_is_longer_than_the_longest() {
        for format in Format::ALL {
            for number in (0..0x100_0000_u32).step_by(977) {
                let [_, red, green, blue] = number.to_be_bytes();
                let text = format.write([red, green, blue]);
                assert!(text.len() <= format.longest().len(), "{text}");
            }
        }
    }

    #[test]
    fn a_wish_is_read_in_any_order() {
        let read = |words: &str| {
            let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
            Wish::read(&words, Format::Hsl)
        };
        let wish = |format, copies| Ok(Wish { format, copies });
        assert_eq!(read(""), wish(Format::Hsl, false));
        assert_eq!(read("copy"), wish(Format::Hsl, true));
        assert_eq!(read("rgb copy"), wish(Format::Rgb, true));
        assert_eq!(read("copy cmyk"), wish(Format::Cmyk, true));
        assert!(read("lab").unwrap_err().contains("lab"));
    }
}
