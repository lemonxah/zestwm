use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use smithay::utils::{Physical, Point, Size};
use std::process::Command;
use std::sync::OnceLock;

const EDGE: [f32; 3] = [0.02, 0.063, 0.075];
const TEXT: [f32; 3] = [0.902, 0.945, 0.953];
const SHADOW: f64 = 8.0;
const SHADE: f64 = 0.4;
const RING: f64 = 8.0;
const GRID_FROM: i32 = 8;
const GRID: f64 = 0.14;
const OUTLINE: f64 = 0.55;
const BORDER: f64 = 0.3;
const TEXT_HEIGHT: f64 = 19.0;
const PADDING: (f64, f64) = (14.0, 8.0);

type Colour = [u8; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub size: Size<i32, Physical>,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub at: Point<i32, Physical>,
    pub zoom: i32,
    pub radius: i32,
    pub scale: f64,
}

#[derive(Clone, Copy, Default)]
struct Paint {
    colour: [f64; 3],
    cover: f64,
}

impl Paint {
    fn over(self, colour: [f32; 3], cover: f64) -> Self {
        let cover = cover.clamp(0.0, 1.0);
        let mix = |below: f64, above: f32| below * (1.0 - cover) + f64::from(above) * cover;
        Self {
            colour: std::array::from_fn(|part| mix(self.colour[part], colour[part])),
            cover: self.cover * (1.0 - cover) + cover,
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn bytes(self) -> [u8; 4] {
        let byte = |part: f64| (part * 255.0).round() as u8;
        let [red, green, blue] = self.colour.map(byte);
        [red, green, blue, byte(self.cover)]
    }
}

fn parts(colour: Colour) -> [f32; 3] {
    colour.map(|part| f32::from(part) / 255.0)
}

impl Image {
    pub fn new(size: Size<i32, Physical>, pixels: Vec<u8>) -> Option<Self> {
        let count = usize::try_from(size.w).ok()? * usize::try_from(size.h).ok()?;
        (count > 0 && pixels.len() == count * 4).then_some(Self { size, pixels })
    }

    fn painted(size: Size<i32, Physical>, paint: impl Fn(i32, i32) -> Paint) -> Self {
        let pixels = (0..size.h)
            .flat_map(|y| (0..size.w).map(move |x| (x, y)))
            .flat_map(|(x, y)| paint(x, y).bytes())
            .collect();
        Self { size, pixels }
    }

    fn start_of(&self, at: Point<i32, Physical>) -> Option<usize> {
        let is_inside = (0..self.size.w).contains(&at.x) && (0..self.size.h).contains(&at.y);
        let start = is_inside.then(|| (at.y as i64 * i64::from(self.size.w) + i64::from(at.x)) * 4);
        start.and_then(|start| usize::try_from(start).ok())
    }

    pub fn colour(&self, at: Point<i32, Physical>) -> Option<Colour> {
        let start = self.start_of(at)?;
        self.pixels.get(start..start + 3)?.try_into().ok()
    }
}

impl Lens {
    fn line(&self) -> f64 {
        self.scale.round().max(1.0)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn half(&self) -> i32 {
        self.radius + (SHADOW * self.scale).ceil() as i32
    }

    pub fn place(&self) -> Point<i32, Physical> {
        self.at - Point::from((self.half(), self.half()))
    }

    fn magnified(&self, picture: &Image, x: i32, y: i32) -> [f32; 3] {
        let (x, y) = (x + self.zoom / 2, y + self.zoom / 2);
        let cell = Point::from((x.div_euclid(self.zoom), y.div_euclid(self.zoom)));
        let base = Paint {
            colour: EDGE.map(f64::from),
            cover: 1.0,
        };
        let mut paint = match picture.colour(self.at + cell) {
            Some(colour) => base.over(parts(colour), 1.0),
            None => base,
        };
        #[allow(clippy::cast_possible_truncation)]
        let line = self.line() as i32;
        let is_near = |outside: i32| {
            let span = -outside..self.zoom + outside;
            span.contains(&x) && span.contains(&y)
        };
        if cell == Point::from((0, 0)) {
            return paint.colour.map(|part| part as f32);
        }
        if is_near(line) {
            return [1.0; 3];
        }
        if is_near(line * 2) {
            return [0.0; 3];
        }
        let is_first = x.rem_euclid(self.zoom) == 0 || y.rem_euclid(self.zoom) == 0;
        if self.zoom >= GRID_FROM && is_first {
            paint = paint.over([0.5; 3], GRID);
        }
        paint.colour.map(|part| part as f32)
    }

    fn frame(&self) -> f64 {
        RING * self.scale + self.line() * 4.0
    }

    pub fn draw(&self, picture: &Image) -> Image {
        let half = self.half();
        let (line, frame) = (self.line(), self.frame());
        let radius = f64::from(self.radius);
        let shadow = SHADOW * self.scale;
        let own = parts(picture.colour(self.at).unwrap_or_default());
        Image::painted((half * 2 + 1, half * 2 + 1).into(), |x, y| {
            let (x, y) = (x - half, y - half);
            let away = f64::from(x).hypot(f64::from(y));
            let within = |radius: f64| radius - away + 0.5;
            if within(radius - frame) >= 1.0 {
                return Paint::default().over(self.magnified(picture, x, y), 1.0);
            }
            let shade = (1.0 - (away - radius) / shadow).clamp(0.0, 1.0);
            let paint = Paint::default()
                .over([0.0; 3], SHADE * shade * shade)
                .over(TEXT, within(radius) * OUTLINE)
                .over(EDGE, within(radius - line))
                .over(own, within(radius - line * 2.0))
                .over(EDGE, within(radius - frame + line * 2.0))
                .over(TEXT, within(radius - frame + line) * OUTLINE);
            let inside = within(radius - frame);
            if inside > 0.0 {
                paint.over(self.magnified(picture, x, y), inside)
            } else {
                paint
            }
        })
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn place_label(
        &self,
        label: Size<i32, Physical>,
        screen: Size<i32, Physical>,
    ) -> Point<i32, Physical> {
        let gap = (SHADOW * self.scale).round() as i32;
        let below = self.at.y + self.radius + gap;
        let above = self.at.y - self.radius - gap - label.h;
        let y = if below + label.h + gap <= screen.h {
            below
        } else {
            above
        };
        let fit = |at: i32, room: i32| at.min(room - gap).max(gap);
        Point::from((
            fit(self.at.x - label.w / 2, screen.w - label.w),
            fit(y, screen.h - label.h),
        ))
    }
}

fn find_font() -> Option<FontVec> {
    let told = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", "monospace"])
        .output()
        .inspect_err(|error| eprintln!("zestwm: fc-match: {error}"))
        .ok()?;
    let told = String::from_utf8(told.stdout).ok()?;
    let (file, index) = told.split_once('\n')?;
    let index = index.trim().parse::<u32>().unwrap_or(0) & 0xffff;
    FontVec::try_from_vec_and_index(std::fs::read(file).ok()?, index)
        .inspect_err(|error| eprintln!("zestwm: {file}: {error}"))
        .ok()
}

pub fn font() -> Option<&'static FontVec> {
    static FONT: OnceLock<Option<FontVec>> = OnceLock::new();
    FONT.get_or_init(find_font).as_ref()
}

#[allow(clippy::cast_possible_truncation)]
pub fn draw_label(font: &FontVec, text: &str, longest: &str, scale: f64) -> Image {
    let font = font.as_scaled(PxScale::from((TEXT_HEIGHT * scale) as f32));
    let width_of = |text: &str| -> f32 {
        text.chars()
            .map(|letter| font.h_advance(font.glyph_id(letter)))
            .sum()
    };
    let (across, down) = (PADDING.0 * scale, PADDING.1 * scale);
    let width = f64::from(width_of(longest).max(width_of(text))) + across * 2.0;
    let height = f64::from(font.height()) + down * 2.0;
    let size: Size<i32, Physical> = (width.ceil() as i32, height.ceil() as i32).into();
    let mut covers = vec![0.0_f32; (size.w * size.h) as usize];
    let mut pen = point(
        (across as f32).round(),
        (down as f32 + font.ascent()).round(),
    );
    for letter in text.chars() {
        let mut glyph = font.scaled_glyph(letter);
        glyph.position = pen;
        pen.x += font.h_advance(glyph.id);
        let Some(outline) = font.outline_glyph(glyph) else {
            continue;
        };
        let start = outline.px_bounds().min;
        outline.draw(|x, y, cover| {
            let (x, y) = (start.x as i32 + x as i32, start.y as i32 + y as i32);
            if (0..size.w).contains(&x)
                && let Some(known) = covers.get_mut((y * size.w + x) as usize)
            {
                *known = known.max(cover);
            }
        });
    }
    let corner = f64::from(size.h) / 2.0;
    let line = scale.round().max(1.0);
    Image::painted(size, |x, y| {
        let from_edge = |at: i32, length: i32| {
            let middle = f64::from(length) / 2.0;
            ((f64::from(at) + 0.5 - middle).abs() - middle + corner).max(0.0)
        };
        let away = from_edge(x, size.w).hypot(from_edge(y, size.h));
        let cover = covers[(y * size.w + x) as usize];
        let inside = corner - away + 0.5;
        let border = inside.clamp(0.0, 1.0) - (inside - line).clamp(0.0, 1.0);
        Paint::default()
            .over(EDGE, inside)
            .over(TEXT, border * BORDER)
            .over(TEXT, f64::from(cover))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (400, 300);

    fn picture() -> Image {
        let pixels = (0..SCREEN.1)
            .flat_map(|y| (0..SCREEN.0).map(move |x| [(x % 256) as u8, (y % 256) as u8, 7, 255]))
            .flatten()
            .collect();
        Image::new(SCREEN.into(), pixels).unwrap()
    }

    fn lens(x: i32, y: i32) -> Lens {
        Lens {
            at: (x, y).into(),
            zoom: 10,
            radius: 100,
            scale: 1.0,
        }
    }

    #[test]
    fn a_picture_has_the_size_it_says() {
        assert!(Image::new((2, 2).into(), vec![0; 16]).is_some());
        assert!(Image::new((2, 2).into(), vec![0; 15]).is_none());
        assert!(Image::new((0, 2).into(), Vec::new()).is_none());
        let picture = picture();
        assert_eq!(picture.colour((9, 4).into()), Some([9, 4, 7]));
        for outside in [(-1, 0), (0, -1), (SCREEN.0, 0), (0, SCREEN.1)] {
            assert_eq!(picture.colour(outside.into()), None);
        }
    }

    #[test]
    fn the_middle_and_the_ring_have_the_colour_of_the_pixel() {
        let lens = lens(200, 150);
        let drawn = lens.draw(&picture());
        let half = lens.half();
        assert_eq!(drawn.size, (half * 2 + 1, half * 2 + 1).into());
        for (x, y) in [(0, 0), (4, 4), (-5, -5), (0, 94), (-94, 0)] {
            let at = (half + x, half + y).into();
            assert_eq!(drawn.colour(at), Some([200, 150, 7]), "{x} {y}");
        }
        assert_eq!(lens.place() + Point::from((half, half)), lens.at);
    }

    #[test]
    fn the_pixels_around_are_magnified() {
        let lens = lens(200, 150);
        let drawn = lens.draw(&picture());
        let at = |x: i32, y: i32| drawn.colour((lens.half() + x, lens.half() + y).into());
        assert_eq!(at(30, 0), Some([203, 150, 7]));
        assert_eq!(at(0, -40), Some([200, 146, 7]));
        assert_eq!(at(-32, 41), Some([197, 154, 7]));
        assert_eq!(at(-6, 0), Some([255; 3]));
        assert_eq!(at(5, 0), Some([255; 3]));
        assert_eq!(at(-7, 0), Some([0; 3]));
        assert_eq!(at(6, 0), Some([0; 3]));
    }

    #[test]
    fn the_corners_are_clear_and_the_screen_ends_dark() {
        let lens = lens(0, 0);
        let drawn = lens.draw(&picture());
        assert_eq!(&drawn.pixels[..4], &[0; 4]);
        let at = |x: i32, y: i32| drawn.colour((lens.half() + x, lens.half() + y).into());
        assert_eq!(at(-32, 0), Some([5, 16, 19]));
        assert_eq!(at(32, 0), Some([3, 0, 7]));
    }

    #[test]
    fn the_label_stays_on_the_screen() {
        let label = Size::from((120, 30));
        let place = |x: i32, y: i32| lens(x, y).place_label(label, SCREEN.into());
        assert_eq!(place(200, 100), (140, 208).into());
        assert_eq!(place(200, 250), (140, 112).into());
        assert_eq!(place(0, 100), (8, 208).into());
        assert_eq!(place(399, 100), (272, 208).into());
        assert_eq!(place(200, 165), (140, 27).into());
        assert_eq!(place(200, 160), (140, 22).into());
    }

    #[test]
    fn the_label_keeps_its_size() {
        let Some(font) = font() else {
            return;
        };
        let longest = "rgb(255, 255, 255)";
        let one = draw_label(font, "rgb(1, 2, 3)", longest, 1.0);
        let other = draw_label(font, longest, longest, 1.0);
        assert_eq!(one.size, other.size);
        assert_ne!(one, other);
        assert!(draw_label(font, longest, longest, 2.0).size.w > one.size.w);
    }
}
