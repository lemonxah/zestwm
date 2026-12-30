use crate::css::Tint;
use crate::lens::Image;
use crate::palette::{Dye, Palette};
use crate::pictures::{self, Part};
use crate::signs::{Sign, painted};
use ab_glyph::{Font, FontVec, OutlinedGlyph, PxScale, ScaleFont, point};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const MOST: usize = 256;
const OLD: u64 = 512;
const TEXT_PART: f64 = 0.6;
const DOTS: char = '…';
const WEIGHTS: [(i32, i32); 9] = [
    (100, 0),
    (200, 40),
    (300, 50),
    (400, 80),
    (500, 100),
    (600, 180),
    (700, 200),
    (800, 205),
    (900, 210),
];

static CHANGES: AtomicU64 = AtomicU64::new(0);
static SEARCHES: AtomicU64 = AtomicU64::new(0);
static FONTS: LazyLock<Mutex<HashMap<Arc<str>, Fonts>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Fonts {
    known: Vec<Arc<FontVec>>,
    asked: HashSet<Option<char>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Writing {
    pub font: Arc<str>,
    pub size: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Shadow {
    pub x: i32,
    pub y: i32,
    pub range: i32,
    pub colour: Tint,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Wanted {
    Nothing,
    Sign(Sign, Dye, i32),
    Picture {
        file: Arc<Path>,
        stamp: u64,
        palette: Arc<Palette>,
        size: (i32, i32),
        part: Part,
    },
    Title {
        text: String,
        colour: Tint,
        shadow: Option<Shadow>,
        writing: Writing,
        width: i32,
        fonts: u64,
    },
}

#[derive(Default)]
struct Drawn {
    textures: HashMap<Wanted, (Option<GlesTexture>, u64)>,
    uses: u64,
}

struct Letters {
    glyphs: Vec<OutlinedGlyph>,
    width: f32,
}

pub(crate) fn pattern(font: &str, weight: i32, is_slanted: bool) -> Arc<str> {
    let mut wanted = if font.is_empty() { "sans" } else { font }.to_owned();
    let known = WEIGHTS.iter().min_by_key(|(own, _)| (own - weight).abs());
    if let Some((_, known)) = known.filter(|(own, _)| *own != 400) {
        wanted += &format!(":weight={known}");
    }
    if is_slanted {
        wanted += ":slant=100";
    }
    wanted.into()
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

pub(crate) struct Search;

impl Search {
    pub fn new() -> Self {
        SEARCHES.fetch_add(1, Ordering::Relaxed);
        Self
    }

    pub fn is_on() -> bool {
        SEARCHES.load(Ordering::Acquire) > 0
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        SEARCHES.fetch_sub(1, Ordering::Release);
    }
}

fn ask(font: Arc<str>, letter: Option<char>) {
    let search = Search::new();
    std::thread::spawn(move || {
        let _search = search;
        let wanted = letter.map_or_else(
            || font.to_string(),
            |letter| format!("{font}:charset={:x}", u32::from(letter)),
        );
        let found = load(&wanted);
        let has_it = |font: &FontVec| letter.is_none_or(|letter| font.glyph_id(letter).0 != 0);
        if let Some(found) = found.filter(has_it) {
            let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
            let own = fonts.entry(font).or_default();
            own.known.push(Arc::new(found));
            drop(fonts);
            has_changed();
        }
    });
}

pub(crate) fn has_changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

fn fonts_for(font: &Arc<str>, text: &str) -> Vec<Arc<FontVec>> {
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let fonts = fonts.entry(font.clone()).or_default();
    if fonts.asked.insert(None) {
        ask(font.clone(), None);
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
            ask(font.clone(), Some(letter));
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

fn soft(covers: &[f32], width: i32, height: i32, radius: i32) -> Vec<f32> {
    let at = |x: i32, y: i32| usize::try_from(y * width + x).unwrap_or(0);
    let along = |from: &[f32], is_across: bool| -> Vec<f32> {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        places
            .map(|(x, y)| {
                let near = (-radius..=radius).map(|by| {
                    let (x, y) = if is_across { (x + by, y) } else { (x, y + by) };
                    let is_inside = (0..width).contains(&x) && (0..height).contains(&y);
                    if is_inside { from[at(x, y)] } else { 0.0 }
                });
                near.sum::<f32>() / (2 * radius + 1) as f32
            })
            .collect()
    };
    along(&along(covers, true), false)
}

impl Shadow {
    pub fn spare(&self) -> i32 {
        2 * self.range + self.x.abs().max(self.y.abs())
    }
}

impl Writing {
    fn length(&self) -> f64 {
        if self.size > 0 {
            f64::from(self.size)
        } else {
            f64::from(self.height) * TEXT_PART
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn scale(&self, font: &FontVec) -> f32 {
        let em = font.units_per_em().filter(|_| self.size > 0);
        let by = em.map_or(1.0, |em| font.height_unscaled() / em);
        self.length() as f32 * by
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn draw(
        &self,
        fonts: &[Arc<FontVec>],
        text: &str,
        (colour, shadow): (Tint, Option<Shadow>),
        width: i32,
    ) -> Option<Image> {
        let (first, height) = (fonts.first()?, self.height);
        let spare = shadow.map_or(0, |shadow| shadow.spare());
        let size = self.scale(first);
        let letters = fitted(fonts, text, size, width as f32);
        let own = (letters.width.ceil() as i32).min(width);
        if own < 1 || letters.glyphs.is_empty() {
            return None;
        }
        let whole = own + 2 * spare;
        let font = first.as_scaled(PxScale::from(size));
        let base = ((height as f32 - font.height()) / 2.0 + font.ascent()).round();
        let mut covers = vec![0.0_f32; (whole * height) as usize];
        for outline in letters.glyphs {
            let start = outline.px_bounds().min;
            outline.draw(|x, y, cover| {
                let x = start.x as i32 + x as i32 + spare;
                let y = (start.y + base) as i32 + y as i32;
                if (0..whole).contains(&x) && (0..height).contains(&y) {
                    let known = &mut covers[(y * whole + x) as usize];
                    *known = known.max(cover);
                }
            });
        }
        let below = shadow.map(|shadow| match shadow.range {
            0 => covers.clone(),
            range => soft(&covers, whole, height, range),
        });
        let cover = |tint: Tint| f32::from(tint[3]) / 255.0;
        let shaded = |x: i32, y: i32| {
            let (Some(shadow), Some(below)) = (shadow, &below) else {
                return 0.0;
            };
            let (x, y) = (x - shadow.x, y - shadow.y);
            let is_inside = (0..whole).contains(&x) && (0..height).contains(&y);
            let own = is_inside.then(|| below[(y * whole + x) as usize]);
            let strength = if shadow.range > 0 { 2.5 } else { 1.0 };
            (own.unwrap_or(0.0) * strength).min(1.0) * cover(shadow.colour)
        };
        let dark_tint = shadow.map_or(colour, |shadow| shadow.colour);
        painted((whole, height).into(), |x, y| {
            let at = (y * whole + x) as usize;
            let own = covers[at].clamp(0.0, 1.0) * cover(colour);
            let dark = shaded(x, y) * (1.0 - own);
            let all = own + dark;
            if all <= 0.0 {
                return ([colour[0], colour[1], colour[2]], 0.0);
            }
            let part = |at: usize| {
                let mixed = f32::from(colour[at]) * own + f32::from(dark_tint[at]) * dark;
                (mixed / all).round() as u8
            };
            ([part(0), part(1), part(2)], all)
        })
    }
}

impl Wanted {
    fn draw(&self) -> Option<Image> {
        match self {
            Self::Nothing => Image::new((1, 1).into(), vec![0; 4]),
            Self::Sign(sign, colour, length) => sign.draw(*colour, *length),
            Self::Picture {
                file,
                palette,
                size,
                part,
                ..
            } => pictures::drawn(file, palette, (*size).into(), *part),
            Self::Title {
                text,
                colour,
                shadow,
                writing,
                width,
                ..
            } => {
                let fonts = fonts_for(&writing.font, text);
                writing.draw(&fonts, text, (*colour, *shadow), *width)
            }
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
    if let Some(known) = known {
        return known;
    }
    let texture = wanted.draw().and_then(|image| {
        let size = (image.size.w, image.size.h).into();
        renderer
            .import_memory(&image.pixels, Fourcc::Abgr8888, size, false)
            .inspect_err(|error| eprintln!("zestwm: a title bar: {error}"))
            .ok()
    });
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
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Option<Vec<Arc<FontVec>>> {
        Some(vec![Arc::new(load("sans")?)])
    }

    const WHITE: Tint = [u8::MAX; 4];

    fn writing(size: i32) -> Writing {
        Writing {
            font: pattern("", 400, false),
            size,
            height: 28,
        }
    }

    #[test]
    fn a_long_title_is_cut_to_the_width() {
        let Some(fonts) = font() else {
            return;
        };
        let long = "a long title ".repeat(20);
        let own = writing(0);
        let draw = |fonts: &[Arc<FontVec>], text: &str, width: i32| {
            own.draw(fonts, text, (WHITE, None), width)
        };
        let whole = draw(&fonts, "short", 400).unwrap();
        let cut = draw(&fonts, &long, 200).unwrap();
        assert!(whole.size.w < 100 && whole.size.h == 28);
        assert!((150..=200).contains(&cut.size.w), "{:?}", cut.size);
        assert!(fitted(&fonts, &long, 17.0, 200.0).width <= 200.0);
        assert_eq!(draw(&fonts, "", 400), None);
        assert_eq!(draw(&[], "short", 400), None);
    }

    #[test]
    fn a_shadow_is_drawn_around_the_letters() {
        let Some(fonts) = font() else {
            return;
        };
        let shadow = Shadow {
            x: 0,
            y: 1,
            range: 3,
            colour: [0, 0, 0, 255],
        };
        let draw = |size: i32, shadow: Option<Shadow>| {
            let drawn = writing(size).draw(&fonts, "Title", (WHITE, shadow), 400);
            drawn.unwrap()
        };
        let (plain, shadowed) = (draw(13, None), draw(13, Some(shadow)));
        assert_eq!(shadowed.size.w, plain.size.w + 2 * 7);
        let has = |image: &Image, wanted: fn(&[u8]) -> bool| {
            let pixels = image.pixels.as_chunks::<4>().0;
            pixels.iter().any(|pixel| wanted(pixel))
        };
        let is_dark = |pixel: &[u8]| pixel[0] < 40 && pixel[3] > 120;
        let is_white = |pixel: &[u8]| pixel[0] > 230 && pixel[3] > 230;
        assert!(has(&shadowed, is_dark) && has(&shadowed, is_white));
        assert!(!has(&plain, is_dark) && has(&plain, is_white));
        assert!(draw(20, None).size.w > plain.size.w);
    }

    #[test]
    fn fonts_have_a_weight() {
        assert_eq!(&*pattern("", 400, false), "sans");
        assert_eq!(&*pattern("PT Sans", 700, false), "PT Sans:weight=200");
        assert_eq!(
            &*pattern("A,sans", 540, true),
            "A,sans:weight=100:slant=100"
        );
    }
}
