use crate::control::number;
use crate::pads::{Group, Layout, Slide};
use crate::state::State;
use smithay::backend::input::{
    Axis, AxisSource, ButtonState, InputTime, KeyState, TabletToolCapabilities,
    TabletToolDescriptor, TabletToolType, TouchSlot,
};
use smithay::input::keyboard::{Keycode, Keysym, xkb};
use smithay::input::pointer::AxisFrame;
use smithay::input::tablet::tool::AxisFrame as ToolAxes;
use smithay::input::tablet::{TabletDescriptor, TabletSeatTrait};
use smithay::utils::{Logical, Point};

const STEP: f64 = 15.0;
const V120: f64 = 120.0;
const PEN_BUTTON: u32 = 0x14b;
const PAD: &str = "zestwm pad";
const SHIFT: Keysym = Keysym::Shift_L;

fn modifier(name: &str) -> Option<Keysym> {
    match name.to_ascii_lowercase().as_str() {
        "super" => Some(Keysym::Super_L),
        "alt" => Some(Keysym::Alt_L),
        "ctrl" => Some(Keysym::Control_L),
        "shift" => Some(SHIFT),
        _ => None,
    }
}

fn code_of(keymap: &xkb::Keymap, wanted: Keysym) -> Option<(Keycode, bool)> {
    let codes = keymap.min_keycode().raw()..=keymap.max_keycode().raw();
    [0, 1].into_iter().find_map(|level| {
        codes
            .clone()
            .map(Keycode::new)
            .find(|code| keymap.key_get_syms_by_level(*code, 0, level) == [wanted])
            .map(|code| (code, level == 1))
    })
}

pub(crate) fn keys_in(text: &str) -> Result<(Vec<Keysym>, Keysym), String> {
    let mut words: Vec<&str> = text.split('+').map(str::trim).collect();
    let mut name = words.pop().unwrap_or_default().to_owned();
    if !words.is_empty() && name.len() == 1 {
        name.make_ascii_lowercase();
    }
    let held = words
        .into_iter()
        .map(|word| modifier(word).ok_or_else(|| format!("{word} is not a modifier")))
        .collect::<Result<Vec<Keysym>, String>>()?;
    let key = modifier(&name).unwrap_or_else(|| {
        let exact = xkb::keysym_from_name(&name, xkb::KEYSYM_NO_FLAGS);
        if exact == Keysym::NoSymbol {
            xkb::keysym_from_name(&name, xkb::KEYSYM_CASE_INSENSITIVE)
        } else {
            exact
        }
    });
    if key == Keysym::NoSymbol {
        return Err(format!("{name:?} is not the name of a key"));
    }
    Ok((held, key))
}

fn drawing_pad() -> Layout {
    let group = Group {
        buttons: (0..4).collect(),
        rings: vec![0],
        strips: vec![0],
        dials: vec![0],
        modes: 2,
        mode: 0,
    };
    Layout {
        name: PAD.into(),
        path: None,
        buttons: 4,
        groups: vec![group],
    }
}

fn drawing_pen() -> (TabletDescriptor, TabletToolDescriptor) {
    let tablet = TabletDescriptor {
        name: "zestwm".into(),
        usb_id: None,
        syspath: None,
    };
    let tool = TabletToolDescriptor {
        tool_type: TabletToolType::Pen,
        hardware_serial: 1,
        hardware_id_wacom: 0,
        capabilities: TabletToolCapabilities::PRESSURE,
    };
    (tablet, tool)
}

impl State {
    pub(crate) fn play_pen(&mut self, words: &[&str], time: InputTime) -> Result<(), String> {
        let (tablet, tool) = drawing_pen();
        let place = |x: &str, y: &str| -> Result<Point<f64, Logical>, String> {
            Ok((number(x)?, number(y)?).into())
        };
        let axes = |pressure: Option<&&str>| -> Result<ToolAxes, String> {
            let pressure = pressure.map(|word| number(word)).transpose()?;
            Ok(ToolAxes {
                pressure,
                ..ToolAxes::default()
            })
        };
        match *words {
            ["near", x, y] => self.pen_comes(&tablet, &tool, place(x, y)?, axes(None)?, time),
            ["move", x, y, ref rest @ ..] if rest.len() < 2 => {
                self.pen_moves(&tool, place(x, y)?, axes(rest.first())?, time);
            }
            ["down"] => self.pen_touches(&tool, ButtonState::Pressed, time),
            ["up"] => self.pen_touches(&tool, ButtonState::Released, time),
            ["press"] => self.pen_presses(&tool, PEN_BUTTON, ButtonState::Pressed, time),
            ["release"] => self.pen_presses(&tool, PEN_BUTTON, ButtonState::Released, time),
            ["away"] => self.pen_goes(&tool, time),
            _ => return Err(format!("pen {} is not known", words.join(" "))),
        }
        Ok(())
    }

    pub(crate) fn play_touch(&mut self, words: &[&str], time: InputTime) -> Result<(), String> {
        self.offer_touch(true);
        let slot = |word: &str| -> Result<TouchSlot, String> {
            let number: u32 = word
                .parse()
                .map_err(|_| format!("{word} is not a finger"))?;
            Ok(Some(number).into())
        };
        match *words {
            ["down", finger, x, y] => {
                let at = (number(x)?, number(y)?).into();
                self.finger_lands(slot(finger)?, at, time);
            }
            ["move", finger, x, y] => {
                let at = (number(x)?, number(y)?).into();
                self.finger_moves(slot(finger)?, at, time);
            }
            ["up", finger] => self.finger_leaves(slot(finger)?, time),
            _ => return Err(format!("touch {} is not known", words.join(" "))),
        }
        self.fingers_are_told();
        Ok(())
    }

    pub(crate) fn codes_for(&self, text: &str) -> Result<Vec<Keycode>, String> {
        let config = self.config.keyboard.clone();
        let names = config.keymap();
        let keymap = xkb::Keymap::new_from_names(
            &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            names.rules,
            names.model,
            names.layout,
            names.variant,
            names.options,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or("the keyboard layout is not known")?;
        let (mut held, key) = keys_in(text)?;
        let (code, needs_shift) =
            code_of(&keymap, key).ok_or_else(|| format!("{text} is not on this layout"))?;
        if needs_shift && !held.contains(&SHIFT) {
            held.push(SHIFT);
        }
        let mut codes: Vec<Keycode> = held
            .into_iter()
            .filter_map(|key| Some(code_of(&keymap, key)?.0))
            .collect();
        codes.push(code);
        Ok(codes)
    }

    pub(crate) fn hold(&mut self, codes: &[Keycode]) {
        for code in codes {
            self.key(*code, KeyState::Pressed, InputTime::now());
        }
    }

    pub(crate) fn let_go(&mut self, codes: &[Keycode]) {
        for code in codes.iter().rev() {
            self.key(*code, KeyState::Released, InputTime::now());
        }
    }

    pub(crate) fn strike(&mut self, text: &str) -> Result<(), String> {
        let codes = self.codes_for(text)?;
        self.hold(&codes);
        self.let_go(&codes);
        Ok(())
    }

    pub(crate) fn play_pad(&mut self, words: &[&str], time: InputTime) -> Result<(), String> {
        if !self.pads.knows(PAD) {
            let (tablet, _) = drawing_pen();
            let seat = self.seat.tablet_seat();
            if seat.get_tablet(&tablet).is_none() {
                seat.add_wp_tablet(&self.display, &tablet);
            }
            self.pad_comes(PAD, drawing_pad());
        }
        let whole = |word: &str| -> Result<u32, String> {
            word.parse().map_err(|_| format!("{word} is not a number"))
        };
        let part = |word: &str| -> Result<u32, String> {
            whole(word)?
                .checked_sub(1)
                .ok_or_else(|| "the first one is 1".into())
        };
        let mode = |rest: &[&str]| rest.first().map_or(Ok(0), |word| whole(word));
        let place = |word: &str| match word {
            "stop" => Ok(None),
            word => number(word).map(Some),
        };
        match *words {
            ["press", button, ref rest @ ..] => {
                self.pad_presses(PAD, part(button)?, ButtonState::Pressed, mode(rest)?, time);
            }
            ["release", button, ref rest @ ..] => {
                self.pad_presses(PAD, part(button)?, ButtonState::Released, mode(rest)?, time);
            }
            ["ring", ring, to, ref rest @ ..] => {
                let ring = Slide::Ring(part(ring)?);
                self.pad_slides(PAD, ring, place(to)?, true, mode(rest)?, time);
            }
            ["strip", strip, to, ref rest @ ..] => {
                let strip = Slide::Strip(part(strip)?);
                self.pad_slides(PAD, strip, place(to)?, true, mode(rest)?, time);
            }
            ["dial", dial, steps, ref rest @ ..] => {
                let by = number(steps)? * V120;
                self.pad_turns(PAD, part(dial)?, by, mode(rest)?, time);
            }
            ["away"] => self.pad_goes(PAD),
            _ => return Err(format!("pad {} is not known", words.join(" "))),
        }
        Ok(())
    }

    pub(crate) fn turn_wheel(&mut self, steps: f64, time: InputTime) {
        if self.picker.is_some() {
            self.zoom_lens(-steps);
            return;
        }
        #[allow(clippy::cast_possible_truncation)]
        let v120 = (steps * V120) as i32;
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, steps * STEP)
            .v120(Axis::Vertical, v120);
        let pointer = self.pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}
