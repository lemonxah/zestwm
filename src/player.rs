use crate::state::State;
use smithay::backend::input::{Axis, AxisSource, InputTime, KeyState};
use smithay::input::keyboard::{Keycode, Keysym, xkb};
use smithay::input::pointer::AxisFrame;

const STEP: f64 = 15.0;
const V120: f64 = 120.0;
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

impl State {
    pub(crate) fn strike(&mut self, text: &str) -> Result<(), String> {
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
        let mut held = Vec::new();
        let mut words: Vec<&str> = text.split('+').collect();
        let mut name = words.pop().unwrap_or_default().to_owned();
        if !words.is_empty() && name.len() == 1 {
            name.make_ascii_lowercase();
        }
        for word in words {
            let key = modifier(word).ok_or_else(|| format!("{word} is not a modifier"))?;
            held.push(key);
        }
        let key = modifier(&name).unwrap_or_else(|| {
            let exact = xkb::keysym_from_name(&name, xkb::KEYSYM_NO_FLAGS);
            if exact == Keysym::NoSymbol {
                xkb::keysym_from_name(&name, xkb::KEYSYM_CASE_INSENSITIVE)
            } else {
                exact
            }
        });
        let (code, needs_shift) =
            code_of(&keymap, key).ok_or_else(|| format!("{name} is not a key of this layout"))?;
        if needs_shift && !held.contains(&SHIFT) {
            held.push(SHIFT);
        }
        let mut codes: Vec<Keycode> = held
            .into_iter()
            .filter_map(|key| Some(code_of(&keymap, key)?.0))
            .collect();
        codes.push(code);
        for code in &codes {
            self.key(*code, KeyState::Pressed, InputTime::now());
        }
        for code in codes.iter().rev() {
            self.key(*code, KeyState::Released, InputTime::now());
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
