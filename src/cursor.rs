use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::pointer::CursorIcon;
use smithay::utils::{Logical, Point, Size, Transform};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

const SIZE: u32 = 24;
const SHORTEST: Duration = Duration::from_millis(16);
const COMMON: [&str; 3] = ["default", "Adwaita", "breeze_cursors"];
const ARROW: [&str; 17] = [
    "#           ",
    "##          ",
    "#o#         ",
    "#oo#        ",
    "#ooo#       ",
    "#oooo#      ",
    "#ooooo#     ",
    "#oooooo#    ",
    "#ooooooo#   ",
    "#oooooooo#  ",
    "#ooooo##### ",
    "#oo#oo#     ",
    "#o# #oo#    ",
    "##  #oo#    ",
    "#    #oo#   ",
    "     #oo#   ",
    "      ##    ",
];

pub struct Picture {
    pub buffer: MemoryRenderBuffer,
    pub size: Size<i32, Logical>,
    pub tip: Point<f64, Logical>,
    lasts: Duration,
}

pub struct Pointer(Vec<Picture>);

type Known = HashMap<(&'static str, u32), Rc<Pointer>>;

pub struct Cursors {
    theme: Option<CursorTheme>,
    size: u32,
    known: RefCell<Known>,
}

fn files_of(icon: CursorIcon) -> impl Iterator<Item = &'static str> {
    let others = icon.alt_names().to_vec();
    std::iter::once(icon.name()).chain(others)
}

fn installed() -> Vec<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut folders = vec![PathBuf::from("/usr/share/icons")];
    folders.extend(home.iter().flat_map(|home| {
        let own = [".icons", ".local/share/icons"];
        own.map(|folder| home.join(folder))
    }));
    let mut names: Vec<String> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("cursors").is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn usable(names: impl Iterator<Item = String>) -> Option<CursorTheme> {
    names
        .map(|name| CursorTheme::load(&name))
        .find(|theme| files_of(CursorIcon::Default).any(|name| theme.load_icon(name).is_some()))
}

fn arrow() -> Image {
    let pixels: Vec<u8> = ARROW
        .iter()
        .flat_map(|row| row.bytes())
        .flat_map(|letter| match letter {
            b'#' => [0, 0, 0, u8::MAX],
            b'o' => [u8::MAX; 4],
            _ => [0; 4],
        })
        .collect();
    Image {
        size: SIZE,
        width: ARROW[0].len().try_into().unwrap_or_default(),
        height: ARROW.len().try_into().unwrap_or_default(),
        xhot: 0,
        yhot: 0,
        delay: 0,
        pixels_argb: pixels.clone(),
        pixels_rgba: pixels,
    }
}

impl Picture {
    fn new(image: &Image, size: u32) -> Self {
        let shrink = f64::from(size) / f64::from(image.size.max(1));
        let length = |pixels: u32| f64::from(pixels) * shrink;
        let (width, height) = (image.width.cast_signed(), image.height.cast_signed());
        Self {
            buffer: MemoryRenderBuffer::from_slice(
                &image.pixels_rgba,
                Fourcc::Argb8888,
                (width, height),
                1,
                Transform::Normal,
                None,
            ),
            size: Size::<f64, Logical>::from((length(image.width), length(image.height)))
                .to_i32_round(),
            tip: (length(image.xhot), length(image.yhot)).into(),
            lasts: Duration::from_millis(image.delay.into()).max(SHORTEST),
        }
    }
}

impl Pointer {
    pub fn at(&self, now: Duration) -> (&Picture, Option<Duration>) {
        let whole: Duration = self.0.iter().map(|picture| picture.lasts).sum();
        if self.0.len() < 2 {
            return (&self.0[0], None);
        }
        let passed = Duration::from_nanos_u128(now.as_nanos() % whole.as_nanos());
        let mut end = Duration::ZERO;
        let mut pictures = self.0.iter();
        let shown = pictures.find(|picture| {
            end += picture.lasts;
            passed < end
        });
        (shown.unwrap_or(&self.0[0]), Some(end - passed))
    }
}

impl Default for Cursors {
    fn default() -> Self {
        let chosen = std::env::var("XCURSOR_THEME").ok();
        let common = COMMON.map(str::to_owned);
        Self {
            theme: usable(chosen.into_iter().chain(common))
                .or_else(|| usable(installed().into_iter())),
            size: std::env::var("XCURSOR_SIZE")
                .ok()
                .and_then(|size| size.parse().ok())
                .unwrap_or(SIZE),
            known: RefCell::default(),
        }
    }
}

impl Cursors {
    fn images(&self, icon: CursorIcon, size: u32) -> Vec<Image> {
        let known = self
            .theme
            .as_ref()
            .and_then(|theme| {
                files_of(icon)
                    .chain(files_of(CursorIcon::Default))
                    .find_map(|name| theme.load_icon(name))
            })
            .and_then(|file| parse_xcursor(&std::fs::read(file).ok()?))
            .unwrap_or_default();
        let sizes = known.iter().map(|image| image.size);
        let Some(nearest) = sizes.min_by_key(|own| own.abs_diff(size)) else {
            return vec![arrow()];
        };
        let fitting = known.into_iter().filter(|image| image.size == nearest);
        fitting.collect()
    }

    pub fn image(&self, icon: CursorIcon, size: u32) -> Image {
        let mut images = self.images(icon, size).into_iter();
        images.next().unwrap_or_else(arrow)
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn scaled(&self, scale: f64) -> u32 {
        (f64::from(self.size) * scale).round().max(1.0) as u32
    }

    pub fn default_image(&self, scale: f64) -> Image {
        self.image(CursorIcon::Default, self.scaled(scale))
    }

    pub fn pointer(&self, icon: CursorIcon, scale: f64) -> Rc<Pointer> {
        let wanted = self.scaled(scale);
        self.known
            .borrow_mut()
            .entry((icon.name(), wanted))
            .or_insert_with(|| {
                let images = self.images(icon, wanted);
                let pictures = images.iter().map(|image| Picture::new(image, self.size));
                Rc::new(Pointer(pictures.collect()))
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_a_pointer_without_a_theme() {
        let cursors = Cursors {
            theme: usable(["no such theme".to_owned()].into_iter()),
            size: SIZE,
            known: RefCell::default(),
        };
        let image = cursors.image(CursorIcon::Text, SIZE);
        let pixels = image.pixels_rgba.len();
        assert_eq!(pixels, (image.width * image.height * 4) as usize);
        let pointer = cursors.pointer(CursorIcon::Text, 2.0);
        let (picture, next) = pointer.at(Duration::from_secs(5));
        assert_eq!((picture.size.w, picture.size.h), (12, 17));
        assert_eq!(next, None);
    }

    #[test]
    fn an_animated_pointer_shows_one_picture_after_the_other() {
        let picture = |delay| {
            let image = Image { delay, ..arrow() };
            Picture::new(&image, SIZE)
        };
        let pointer = Pointer(vec![picture(100), picture(50), picture(0)]);
        let shown = |millis| {
            let (now, next) = pointer.at(Duration::from_millis(millis));
            let mut all = pointer.0.iter();
            let at = all.position(|own| std::ptr::eq(own, now)).unwrap();
            (at, next.unwrap().as_millis())
        };
        assert_eq!(shown(0), (0, 100));
        assert_eq!(shown(99), (0, 1));
        assert_eq!(shown(100), (1, 50));
        assert_eq!(shown(155), (2, 11));
        assert_eq!(shown(166), (0, 100));
    }
}
