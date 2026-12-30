use crate::bars::Button;
use crate::lens::Image;
use ab_glyph::{Font, FontVec, OutlinedGlyph, PxScale, ScaleFont, point};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::utils::{Physical, Size};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const MOST: usize = 256;
const OLD: u64 = 512;
const TEXT_PART: f64 = 0.62;
const SIGN_PART: f64 = 0.17;
const LINE_PART: f64 = 0.045;
const PLATE_PART: f64 = 0.4;
const SAMPLES: i32 = 4;
const DOTS: char = '…';

static CHANGES: AtomicU64 = AtomicU64::new(0);
static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Fonts {
    known: Vec<Arc<FontVec>>,
    asked: HashSet<Option<char>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Sign {
    Aside,
    Large,
    Small,
    Close,
    Plate,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Wanted {
    Fill([u8; 3]),
    Sign(Sign, [u8; 3], i32),
    Title {
        text: String,
        colour: [u8; 3],
        height: i32,
        width: i32,
        fonts: u64,
    },
}

#[derive(Default)]
struct Drawn {
    textures: HashMap<Wanted, (GlesTexture, u64)>,
    uses: u64,
}

struct Letters {
    glyphs: Vec<OutlinedGlyph>,
    width: f32,
}

impl Sign {
    pub fn of(button: Button, is_large: bool) -> Self {
        match button {
            Button::Aside => Self::Aside,
            Button::Large if is_large => Self::Small,
            Button::Large => Self::Large,
            Button::Close => Self::Close,
        }
    }

    fn covers(self, x: f64, y: f64) -> bool {
        let is_line = |away: f64| away.abs() <= LINE_PART;
        let frame = |x: f64, y: f64, half: f64| {
            let away = x.abs().max(y.abs());
            is_line(away - half)
        };
        match self {
            Self::Plate => x.hypot(y) <= PLATE_PART,
            Self::Aside => x.abs() <= SIGN_PART && is_line(y - SIGN_PART / 2.0),
            Self::Large => frame(x, y, SIGN_PART),
            Self::Small => {
                let half = SIGN_PART * 0.75;
                let by = SIGN_PART * 0.35;
                let is_behind =
                    (x + by).abs() < half + LINE_PART && (y - by).abs() < half + LINE_PART;
                frame(x + by, y - by, half) || (!is_behind && frame(x - by, y + by, half))
            }
            Self::Close => {
                x.abs().max(y.abs()) <= SIGN_PART
                    && (is_line((x - y) / std::f64::consts::SQRT_2)
                        || is_line((x + y) / std::f64::consts::SQRT_2))
            }
        }
    }

    fn draw(self, colour: [u8; 3], length: i32) -> Option<Image> {
        let samples: Vec<f64> = (0..SAMPLES)
            .map(|at| (f64::from(at) + 0.5) / f64::from(SAMPLES))
            .collect();
        let place = |at: i32, sample: f64| (f64::from(at) + sample) / f64::from(length) - 0.5;
        painted((length, length).into(), colour, |x, y| {
            let hits = samples.iter().flat_map(|down| {
                samples
                    .iter()
                    .filter(move |across| self.covers(place(x, **across), place(y, *down)))
            });
            hits.count() as f32 / (SAMPLES * SAMPLES) as f32
        })
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn painted(
    size: Size<i32, Physical>,
    colour: [u8; 3],
    cover: impl Fn(i32, i32) -> f32,
) -> Option<Image> {
    let pixels = (0..size.h)
        .flat_map(|y| (0..size.w).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let cover = cover(x, y).clamp(0.0, 1.0);
            let [red, green, blue] = colour.map(|part| (f32::from(part) * cover).round() as u8);
            [red, green, blue, (cover * 255.0).round() as u8]
        })
        .collect();
    Image::new(size, pixels)
}

fn load(wanted: &str) -> Option<FontVec> {
    let told = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", wanted])
        .output()
        .inspect_err(|error| eprintln!("zestwm: fc-match: {error}"))
        .ok()?;
    let told = String::from_utf8(told.stdout).ok()?;
    let (file, index) = told.split_once('\n')?;
    let index = index.trim().parse::<u32>().unwrap_or(0) & 0xffff;
    FontVec::try_from_vec_and_index(std::fs::read(file).ok()?, index).ok()
}

fn ask(letter: Option<char>) {
    std::thread::spawn(move || {
        let wanted = letter.map_or_else(
            || "sans".to_owned(),
            |letter| format!("sans:charset={:x}", u32::from(letter)),
        );
        let found = load(&wanted);
        let has_it = |font: &FontVec| letter.is_none_or(|letter| font.glyph_id(letter).0 != 0);
        if let Some(font) = found.filter(has_it) {
            let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
            fonts.known.push(Arc::new(font));
            drop(fonts);
            CHANGES.fetch_add(1, Ordering::Relaxed);
        }
    });
}

pub(crate) fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

fn fonts_for(text: &str) -> Vec<Arc<FontVec>> {
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    if fonts.asked.insert(None) {
        ask(None);
    }
    if fonts.known.is_empty() {
        return Vec::new();
    }
    let is_missing = |letter: &char| {
        !letter.is_whitespace()
            && !letter.is_control()
            && fonts.known.iter().all(|font| font.glyph_id(*letter).0 == 0)
    };
    let missing: Vec<char> = text.chars().filter(is_missing).collect();
    for letter in missing {
        if fonts.asked.insert(Some(letter)) {
            ask(Some(letter));
        }
    }
    fonts.known.clone()
}

fn spelled(fonts: &[Arc<FontVec>], text: &str, size: f32) -> Letters {
    let mut letters = Letters {
        glyphs: Vec::new(),
        width: 0.0,
    };
    for letter in text.chars().filter(|letter| !letter.is_control()) {
        let own = fonts.iter().find(|font| font.glyph_id(letter).0 != 0);
        let Some(font) = own else {
            continue;
        };
        let font = font.as_scaled(PxScale::from(size));
        let mut glyph = font.scaled_glyph(letter);
        glyph.position = point(letters.width, 0.0);
        let advance = font.h_advance(glyph.id);
        match font.outline_glyph(glyph) {
            Some(outline) => letters.glyphs.push(outline),
            None if letter.is_whitespace() => {}
            None => continue,
        }
        letters.width += advance;
    }
    letters
}

fn fitted(fonts: &[Arc<FontVec>], text: &str, size: f32, width: f32) -> Letters {
    let whole = spelled(fonts, text, size);
    if whole.width <= width {
        return whole;
    }
    let letters: Vec<char> = text.chars().collect();
    let cut = |count: usize| {
        let kept: String = letters[..count].iter().collect();
        spelled(fonts, &format!("{}{DOTS}", kept.trim_end()), size)
    };
    let (mut low, mut high) = (0, letters.len());
    while low + 1 < high {
        let middle = usize::midpoint(low, high);
        if cut(middle).width <= width {
            low = middle;
        } else {
            high = middle;
        }
    }
    cut(low)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn draw_title(
    fonts: &[Arc<FontVec>],
    text: &str,
    colour: [u8; 3],
    height: i32,
    width: i32,
) -> Option<Image> {
    let first = fonts.first()?;
    let size = (f64::from(height) * TEXT_PART) as f32;
    let letters = fitted(fonts, text, size, width as f32);
    let own = (letters.width.ceil() as i32).min(width);
    if own < 1 || letters.glyphs.is_empty() {
        return None;
    }
    let font = first.as_scaled(PxScale::from(size));
    let base = ((height as f32 - font.height()) / 2.0 + font.ascent()).round();
    let mut covers = vec![0.0_f32; (own * height) as usize];
    for outline in letters.glyphs {
        let start = outline.px_bounds().min;
        outline.draw(|x, y, cover| {
            let x = start.x as i32 + x as i32;
            let y = (start.y + base) as i32 + y as i32;
            if (0..own).contains(&x) && (0..height).contains(&y) {
                let known = &mut covers[(y * own + x) as usize];
                *known = known.max(cover);
            }
        });
    }
    painted((own, height).into(), colour, |x, y| {
        covers[(y * own + x) as usize]
    })
}

impl Wanted {
    fn draw(&self) -> Option<Image> {
        match self {
            Self::Fill([red, green, blue]) => {
                Image::new((1, 1).into(), vec![*red, *green, *blue, 255])
            }
            Self::Sign(sign, colour, length) => sign.draw(*colour, *length),
            Self::Title {
                text,
                colour,
                height,
                width,
                ..
            } => draw_title(&fonts_for(text), text, *colour, *height, *width),
        }
    }
}

pub(crate) fn texture(renderer: &mut GlesRenderer, wanted: Wanted) -> Option<GlesTexture> {
    let context = renderer.egl_context();
    let data = context.user_data();
    data.insert_if_missing(RefCell::<Drawn>::default);
    let known = data.get::<RefCell<Drawn>>().and_then(|drawn| {
        let mut drawn = drawn.borrow_mut();
        drawn.uses += 1;
        let now = drawn.uses;
        let (texture, used) = drawn.textures.get_mut(&wanted)?;
        *used = now;
        Some(texture.clone())
    });
    if known.is_some() {
        return known;
    }
    let image = wanted.draw()?;
    let size = (image.size.w, image.size.h).into();
    let texture = renderer
        .import_memory(&image.pixels, Fourcc::Abgr8888, size, false)
        .inspect_err(|error| eprintln!("zestwm: a title bar: {error}"))
        .ok()?;
    if let Some(drawn) = renderer.egl_context().user_data().get::<RefCell<Drawn>>() {
        let mut drawn = drawn.borrow_mut();
        let now = drawn.uses;
        if drawn.textures.len() >= MOST {
            drawn
                .textures
                .retain(|_, (_, used)| now.saturating_sub(*used) < OLD);
        }
        drawn.textures.insert(wanted, (texture.clone(), now));
    }
    Some(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 3] = [255; 3];

    fn font() -> Option<Vec<Arc<FontVec>>> {
        Some(vec![Arc::new(load("sans")?)])
    }

    #[test]
    fn a_long_title_is_cut_to_the_width() {
        let Some(fonts) = font() else {
            return;
        };
        let long = "a long title ".repeat(20);
        let whole = draw_title(&fonts, "short", WHITE, 28, 400).unwrap();
        let cut = draw_title(&fonts, &long, WHITE, 28, 200).unwrap();
        assert!(whole.size.w < 100 && whole.size.h == 28);
        assert!((150..=200).contains(&cut.size.w), "{:?}", cut.size);
        assert!(fitted(&fonts, &long, 17.0, 200.0).width <= 200.0);
        assert_eq!(draw_title(&fonts, "", WHITE, 28, 400), None);
        assert_eq!(draw_title(&[], "short", WHITE, 28, 400), None);
    }

    #[test]
    fn signs_are_drawn_around_the_middle() {
        let cover = |sign: Sign, x: i32, y: i32| {
            let image = sign.draw(WHITE, 40).unwrap();
            image.pixels[usize::try_from((y * 40 + x) * 4 + 3).unwrap()]
        };
        assert!(cover(Sign::Close, 20, 20) > 100);
        assert_eq!(cover(Sign::Close, 20, 14), 0);
        assert_eq!(cover(Sign::Large, 20, 20), 0);
        assert!(cover(Sign::Large, 13, 20) > 100);
        assert_eq!(cover(Sign::Plate, 20, 20), 255);
        for sign in [
            Sign::Aside,
            Sign::Large,
            Sign::Small,
            Sign::Close,
            Sign::Plate,
        ] {
            assert_eq!(cover(sign, 0, 0), 0);
        }
    }
}
