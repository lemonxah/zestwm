use crate::lens::Image;
use crate::palette::Palette;
use resvg::tiny_skia::{
    FilterQuality, IntSize, Pixmap, PixmapPaint, PremultipliedColorU8, Transform,
};
use resvg::usvg::{Options, Resolvers, Tree};
use smithay::utils::{Physical, Size};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const MOST: u32 = 4096;
const ENDINGS: [&str; 2] = ["png", "svg"];

pub type Pictures = BTreeMap<String, Arc<Path>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Whole,
    Start(i32),
    Middle(i32),
    End(i32),
}

enum Source {
    Drawing(Box<Tree>),
    Pixels(Pixmap),
}

pub(crate) fn pictures_in(folder: &Path) -> Pictures {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = files.map(|file| file.path()).collect();
    all.sort_unstable();
    let named = all.into_iter().filter_map(|path| {
        let ending = path.extension()?.to_str()?;
        let name = path.file_stem()?.to_str()?.to_owned();
        ENDINGS
            .contains(&ending)
            .then(|| (name, Arc::from(path.as_path())))
    });
    named.collect()
}

fn decoded(bytes: &[u8]) -> Option<Pixmap> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let about = reader.next_frame(&mut pixels).ok()?;
    let channels = about.color_type.samples();
    let mut picture = Pixmap::new(about.width, about.height)
        .filter(|_| about.width <= MOST && about.height <= MOST)?;
    for (known, pixel) in picture.pixels_mut().iter_mut().zip(pixels.chunks(channels)) {
        let [red, green, blue, alpha] = match *pixel {
            [grey] => [grey, grey, grey, u8::MAX],
            [grey, alpha] => [grey, grey, grey, alpha],
            [red, green, blue] => [red, green, blue, u8::MAX],
            [red, green, blue, alpha] => [red, green, blue, alpha],
            _ => return None,
        };
        let part =
            |part: u8| u8::try_from(u32::from(part) * u32::from(alpha) / 255).unwrap_or(u8::MAX);
        *known = PremultipliedColorU8::from_rgba(part(red), part(green), part(blue), alpha)?;
    }
    Some(picture)
}

fn halved(picture: &Pixmap) -> Option<Pixmap> {
    let size = IntSize::from_wh(picture.width() / 2, picture.height() / 2)?;
    let pixels = (0..size.height())
        .flat_map(|y| (0..size.width()).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(right, down)| picture.pixel(2 * x + right, 2 * y + down));
            let mean = |part: fn(PremultipliedColorU8) -> u8| {
                let sum: u32 = four.iter().flatten().map(|one| u32::from(part(*one))).sum();
                u8::try_from(sum / 4).unwrap_or(u8::MAX)
            };
            [
                mean(|one| one.red()),
                mean(|one| one.green()),
                mean(|one| one.blue()),
                mean(|one| one.alpha()),
            ]
        })
        .collect();
    Pixmap::from_vec(pixels, size)
}

impl Source {
    fn load(file: &Path, palette: &Palette) -> Option<Self> {
        let bytes = std::fs::read(file)
            .inspect_err(|error| eprintln!("zestwm: {}: {error}", file.display()))
            .ok()?;
        if bytes.starts_with(b"\x89PNG") {
            return decoded(&bytes).map(Self::Pixels);
        }
        let options = Options {
            style_sheet: Some(palette.style_sheet()),
            ..Options::default()
        };
        Tree::from_data(&bytes, &options, &Resolvers::default())
            .inspect_err(|error| eprintln!("zestwm: {}: {error}", file.display()))
            .ok()
            .map(|tree| Self::Drawing(Box::new(tree)))
    }

    #[allow(clippy::cast_precision_loss)]
    fn size(&self) -> (f32, f32) {
        match self {
            Self::Drawing(tree) => (tree.size().width(), tree.size().height()),
            Self::Pixels(picture) => (picture.width() as f32, picture.height() as f32),
        }
    }

    fn draw(self, place: Transform, onto: &mut Pixmap) {
        match self {
            Self::Drawing(tree) => resvg::render(&tree, place, &mut onto.as_mut()),
            Self::Pixels(mut picture) => {
                let mut place = place;
                while place.sx.max(place.sy) <= 0.5 {
                    let Some(half) = halved(&picture) else {
                        break;
                    };
                    picture = half;
                    place = place.pre_scale(2.0, 2.0);
                }
                let paint = PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                };
                onto.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
            }
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
pub(crate) fn drawn(
    file: &Path,
    palette: &Palette,
    size: Size<i32, Physical>,
    part: Part,
) -> Option<Image> {
    let source = Source::load(file, palette)?;
    let (width, height) = source.size();
    let (wanted, tall) = (size.w as f32, size.h as f32);
    let by = tall / height;
    let edge = |edge: i32| (edge as f32).clamp(0.0, (width - 1.0) / 2.0);
    let (from, own) = match part {
        Part::Whole => {
            let by = (wanted / width).min(by);
            let start = ((wanted - width * by) / 2.0, (tall - height * by) / 2.0);
            let mut picture = Pixmap::new(size.w as u32, size.h as u32)?;
            let place = Transform::from_row(by, 0.0, 0.0, by, start.0, start.1);
            source.draw(place, &mut picture);
            return Image::new(size, picture.take());
        }
        Part::Start(own) => (0.0, edge(own)),
        Part::Middle(own) => (edge(own), width - 2.0 * edge(own)),
        Part::End(own) => (width - edge(own), edge(own)),
    };
    let across = ((own * by).ceil() as u32).clamp(1, MOST);
    let mut picture = Pixmap::new(across, size.h as u32)?;
    let stretch = across as f32 / own.max(1.0);
    let place = Transform::from_row(stretch, 0.0, 0.0, by, -from * stretch, 0.0);
    source.draw(place, &mut picture);
    Image::new((across as i32, size.h).into(), picture.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("zestwm-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    }

    fn at(image: &Image, x: i32, y: i32) -> [u8; 4] {
        let start = usize::try_from((y * image.size.w + x) * 4).unwrap();
        image.pixels[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn a_drawing_gets_the_colours_of_the_theme() {
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 10">
            <rect width="10" height="10" class="accent" fill="currentColor"/>
            <rect x="10" width="10" height="10" fill="#00ff00"/>
            <rect x="20" width="10" height="10" class="danger" fill="currentColor"/></svg>"##;
        let file = file("bar.svg", text.as_bytes());
        let palette = Palette::read("accent = \"#ff0000\"\ndanger = \"#0000ff\"");
        let part = |part: Part| drawn(&file, &palette, (0, 20).into(), part).unwrap();
        let start = part(Part::Start(10));
        assert_eq!((start.size.w, start.size.h), (20, 20));
        assert_eq!(at(&start, 10, 10), [255, 0, 0, 255]);
        assert_eq!(at(&part(Part::Middle(10)), 10, 10), [0, 255, 0, 255]);
        assert_eq!(at(&part(Part::End(10)), 10, 10), [0, 0, 255, 255]);
        let whole = drawn(&file, &palette, (30, 30).into(), Part::Whole).unwrap();
        assert_eq!(at(&whole, 5, 15), [255, 0, 0, 255]);
        assert_eq!(at(&whole, 5, 2), [0, 0, 0, 0]);
    }

    #[test]
    fn pictures_of_pixels_are_made_smaller() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 64, 64);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[200, 100, 0, 128].repeat(64 * 64))
            .unwrap();
        writer.finish().unwrap();
        let file = file("close.png", &bytes);
        let image = drawn(&file, &Palette::default(), (16, 16).into(), Part::Whole).unwrap();
        let [red, green, blue, alpha] = at(&image, 8, 8);
        assert!(
            red.abs_diff(100) <= 2 && green.abs_diff(50) <= 2,
            "{red} {green}"
        );
        assert!(blue == 0 && alpha.abs_diff(128) <= 2);
        let broken = self::file("broken.svg", b"<svg");
        assert!(drawn(&broken, &Palette::default(), (9, 9).into(), Part::Whole).is_none());
    }
}
