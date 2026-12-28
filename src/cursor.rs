use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::pointer::CursorIcon;
use smithay::utils::{Logical, Point, Size, Transform};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

const SIZE: u32 = 24;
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

pub struct Pointer {
    pub buffer: MemoryRenderBuffer,
    pub size: Size<i32, Logical>,
    pub tip: Point<f64, Logical>,
}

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
    pub fn image(&self, icon: CursorIcon, size: u32) -> Image {
        self.theme
            .as_ref()
            .and_then(|theme| {
                files_of(icon)
                    .chain(files_of(CursorIcon::Default))
                    .find_map(|name| theme.load_icon(name))
            })
            .and_then(|file| parse_xcursor(&std::fs::read(file).ok()?))
            .and_then(|images| {
                let distance = |image: &Image| image.size.abs_diff(size);
                images.into_iter().min_by_key(distance)
            })
            .unwrap_or_else(arrow)
    }

    pub fn default_image(&self) -> Image {
        self.image(CursorIcon::Default, self.size)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn pointer(&self, icon: CursorIcon, scale: f64) -> Rc<Pointer> {
        let wanted = (f64::from(self.size) * scale).round().max(1.0) as u32;
        self.known
            .borrow_mut()
            .entry((icon.name(), wanted))
            .or_insert_with(|| {
                let image = self.image(icon, wanted);
                let shrink = f64::from(self.size) / f64::from(image.size.max(1));
                let length = |pixels: u32| f64::from(pixels) * shrink;
                let (width, height) = (image.width.cast_signed(), image.height.cast_signed());
                Rc::new(Pointer {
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
                })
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
        assert_eq!((pointer.size.w, pointer.size.h), (12, 17));
    }
}
