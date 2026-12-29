use crate::state::State;
use crate::text;
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, TransformOptions};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

const SIDE: usize = 33;
const COLOURS: usize = 3;
const FIRST_TAG: usize = 132;
const TAG: usize = 12;
const CURVES: &[u8] = b"vcgt";

#[derive(Debug, PartialEq)]
pub(crate) struct Cube(Vec<[f32; COLOURS]>);

#[derive(Default)]
pub(crate) struct Profiles(RefCell<HashMap<String, Option<Rc<Cube>>>>);

#[derive(Debug, PartialEq)]
enum Curves {
    Table(Vec<Vec<f32>>),
    Formula([[f32; 3]; COLOURS]),
}

fn whole(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(bytes)).ok()
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

#[allow(clippy::cast_precision_loss)]
fn fixed(data: &[u8], at: usize) -> Option<f32> {
    let bytes = data.get(at..at + 4)?.try_into().ok()?;
    Some(i32::from_be_bytes(bytes) as f32 / 65_536.0)
}

impl Curves {
    fn read(data: &[u8]) -> Option<Self> {
        let count = whole(data, FIRST_TAG - 4)?;
        let mut tags = (0..count.min(100)).map(|number| FIRST_TAG + number * TAG);
        let tag = tags.find(|at| data.get(*at..at + 4) == Some(CURVES))?;
        let own = data.get(whole(data, tag + 4)?..)?;
        if whole(own, 8)? == 1 {
            let mut parts = [[0.0; 3]; COLOURS];
            for (at, part) in parts.iter_mut().flatten().enumerate() {
                *part = fixed(own, 12 + at * 4)?;
            }
            return Some(Self::Formula(parts));
        }
        let [colours, count, size] = [12, 14, 16].map(|at| half(own, at).map(usize::from));
        let (colours, count, size) = (colours?, count?, size?);
        if ![1, COLOURS].contains(&colours) || count < 2 || ![1, 2].contains(&size) {
            return None;
        }
        let value = |at: usize| match size {
            1 => own.get(18 + at).map(|value| f32::from(*value) / 255.0),
            _ => half(own, 18 + at * 2).map(|value| f32::from(value) / 65_535.0),
        };
        let table = |colour: usize| (0..count).map(move |at| value(colour * count + at));
        let tables = (0..colours).map(|colour| table(colour).collect());
        Some(Self::Table(tables.collect::<Option<_>>()?))
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn on(&self, colour: usize, value: f32) -> f32 {
        match self {
            Self::Formula(parts) => {
                let [power, least, most] = parts[colour];
                least + (most - least) * value.powf(power)
            }
            Self::Table(tables) => {
                let table = &tables[colour.min(tables.len() - 1)];
                let at = value * (table.len() - 1) as f32;
                let low = (at as usize).min(table.len() - 2);
                table[low] + (table[low + 1] - table[low]) * (at - low as f32)
            }
        }
    }
}

impl Cube {
    #[allow(clippy::cast_precision_loss)]
    fn of(data: &[u8]) -> Result<Self, String> {
        let profile = ColorProfile::new_from_slice(data).map_err(text)?;
        if profile.color_space != DataColorSpace::Rgb {
            return Err("it is not a profile of a screen".into());
        }
        let options = TransformOptions {
            rendering_intent: RenderingIntent::RelativeColorimetric,
            ..TransformOptions::default()
        };
        let change = ColorProfile::new_srgb()
            .create_transform_f32(Layout::Rgb, &profile, Layout::Rgb, options)
            .map_err(text)?;
        let part = |at: usize| at as f32 / (SIDE - 1) as f32;
        let places = (0..SIDE.pow(3)).flat_map(|at| {
            let (red, green, blue) = (at % SIDE, at / SIDE / SIDE, at / SIDE % SIDE);
            [red, green, blue].map(part)
        });
        let places: Vec<f32> = places.collect();
        let mut shown = vec![0.0; places.len()];
        change.transform(&places, &mut shown).map_err(text)?;
        let curves = Curves::read(data);
        let colours = shown.as_chunks::<COLOURS>().0.iter().map(|colours| {
            std::array::from_fn(|colour| {
                let value = colours[colour].clamp(0.0, 1.0);
                let curved = curves.as_ref().map(|curves| curves.on(colour, value));
                curved.unwrap_or(value).clamp(0.0, 1.0)
            })
        });
        Ok(Self(colours.collect()))
    }

    pub fn texture(&self, renderer: &mut GlesRenderer) -> Result<GlesTexture, String> {
        let bytes: Vec<u8> = self
            .0
            .iter()
            .flat_map(|[red, green, blue]| [*red, *green, *blue, 1.0])
            .flat_map(|value| crate::gamma::half(value).to_ne_bytes())
            .collect();
        let side = i32::try_from(SIDE).map_err(text)?;
        renderer
            .import_memory(
                &bytes,
                Fourcc::Abgr16161616f,
                (side * side, side).into(),
                false,
            )
            .map_err(text)
    }
}

fn place(name: &str) -> PathBuf {
    let home = std::env::var_os("HOME");
    match (name.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => name.into(),
    }
}

impl Profiles {
    pub fn get(&self, name: &str) -> Option<Rc<Cube>> {
        if let Some(known) = self.0.borrow().get(name) {
            return known.clone();
        }
        let read = std::fs::read(place(name))
            .map_err(text)
            .and_then(|data| Cube::of(&data));
        let cube = read
            .inspect_err(|error| eprintln!("zestwm: the profile {name} is not used: {error}"))
            .ok()
            .map(Rc::new);
        self.0.borrow_mut().insert(name.to_owned(), cube.clone());
        cube
    }

    pub fn forget(&self) {
        self.0.borrow_mut().clear();
    }
}

impl State {
    pub(crate) fn profile_on(&self, monitor: &str) -> Option<Rc<Cube>> {
        let name = &self.monitor_named(monitor)?.profile;
        let is_set = !name.is_empty();
        is_set.then(|| self.profiles.get(name)).flatten()
    }
}

#[cfg(test)]
impl Cube {
    pub fn wide(curves: Option<&[u8]>) -> Self {
        let mut data = ColorProfile::new_adobe_rgb().encode().unwrap();
        if let Some(curves) = curves {
            let count = whole(&data, FIRST_TAG - 4).unwrap();
            let place = u32::try_from(data.len() + TAG).unwrap();
            for tag in 0..count {
                let at = FIRST_TAG + tag * TAG + 4;
                let moved = u32::try_from(whole(&data, at).unwrap() + TAG).unwrap();
                data[at..at + 4].copy_from_slice(&moved.to_be_bytes());
            }
            let size = u32::try_from(curves.len()).unwrap();
            let tag = [CURVES, &place.to_be_bytes(), &size.to_be_bytes()].concat();
            let end = FIRST_TAG + count * TAG;
            data.splice(end..end, tag);
            let count = u32::try_from(count + 1).unwrap();
            data[FIRST_TAG - 4..FIRST_TAG].copy_from_slice(&count.to_be_bytes());
            data.extend(curves);
            let whole = u32::try_from(data.len()).unwrap();
            data[..4].copy_from_slice(&whole.to_be_bytes());
        }
        Self::of(&data).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(cube: &Cube, [red, green, blue]: [usize; 3]) -> [f32; 3] {
        cube.0[(green * SIDE + blue) * SIDE + red]
    }

    fn near(found: [f32; 3], wanted: [f32; 3]) {
        for (found, wanted) in found.into_iter().zip(wanted) {
            assert!((found - wanted).abs() < 0.004, "{found} is not {wanted}");
        }
    }

    #[test]
    fn a_profile_changes_colours_like_little_cms() {
        let cube = Cube::wide(None);
        assert_eq!(cube.0.len(), SIDE.pow(3));
        near(at(&cube, [0; 3]), [0.0; 3]);
        near(at(&cube, [32; 3]), [1.0; 3]);
        near(at(&cube, [32, 0, 0]), [218.95 / 255.0, 0.0, 0.0]);
    }

    #[test]
    fn the_curves_of_a_profile_are_used() {
        let mut table = b"vcgt\0\0\0\0\0\0\0\0\0\x03\0\x02\0\x02".to_vec();
        for value in [0_u16, 65_535, 0, 32_768, 0, 16_384] {
            table.extend(value.to_be_bytes());
        }
        near(at(&Cube::wide(Some(&table)), [32; 3]), [1.0, 0.5, 0.25]);
        let mut formula = b"vcgt\0\0\0\0\0\0\0\x01".to_vec();
        for value in [1.0_f32, 0.0, 1.0, 1.0, 0.0, 0.5, 2.0, 0.25, 0.75] {
            #[allow(clippy::cast_possible_truncation)]
            let fixed = (value * 65_536.0) as i32;
            formula.extend(fixed.to_be_bytes());
        }
        let cube = Cube::wide(Some(&formula));
        near(at(&cube, [32; 3]), [1.0, 0.5, 0.75]);
        near(at(&cube, [0; 3]), [0.0, 0.0, 0.25]);
    }

    #[test]
    fn a_wrong_file_is_refused() {
        assert!(Cube::of(b"no profile").is_err());
        let profiles = Profiles::default();
        assert_eq!(profiles.get("/there/is/no/profile.icc"), None);
    }
}
