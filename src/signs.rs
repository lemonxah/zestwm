use crate::lens::Image;
use crate::palette::Dye;
use crate::style::Button;
use smithay::utils::{Physical, Size};

const SIGN_PART: f64 = 0.2;
const LINE_PART: f64 = 0.05;
const SAMPLES: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Sign {
    Aside,
    Large,
    Small,
    Fullscreen,
    Tab,
    Close,
}

impl Sign {
    pub fn of(button: Button, is_large: bool) -> Option<Self> {
        Some(match button {
            Button::Aside => Self::Aside,
            Button::Maximise if is_large => Self::Small,
            Button::Maximise => Self::Large,
            Button::Fullscreen => Self::Fullscreen,
            Button::Tab => Self::Tab,
            Button::Close => Self::Close,
            Button::Icon | Button::Space => return None,
        })
    }

    fn covers(self, x: f64, y: f64) -> bool {
        let is_line = |away: f64| away.abs() <= LINE_PART;
        let frame = |x: f64, y: f64, half: f64| {
            let away = x.abs().max(y.abs());
            is_line(away - half)
        };
        match self {
            Self::Aside => x.abs() <= SIGN_PART && is_line(y - SIGN_PART / 2.0),
            Self::Large => frame(x, y, SIGN_PART),
            Self::Small => {
                let half = SIGN_PART * 0.75;
                let by = SIGN_PART * 0.35;
                let is_behind =
                    (x + by).abs() < half + LINE_PART && (y - by).abs() < half + LINE_PART;
                frame(x + by, y - by, half) || (!is_behind && frame(x - by, y + by, half))
            }
            Self::Fullscreen => frame(x, y, SIGN_PART) && x.abs().min(y.abs()) >= SIGN_PART * 0.45,
            Self::Tab => {
                let is_low = y >= -SIGN_PART * 0.35;
                let head = y.abs() <= SIGN_PART + LINE_PART && x <= SIGN_PART * 0.2;
                frame(x, y, SIGN_PART) && (is_low || head)
                    || is_line(y + SIGN_PART * 0.35) && x.abs() <= SIGN_PART
            }
            Self::Close => {
                x.abs().max(y.abs()) <= SIGN_PART
                    && (is_line((x - y) / std::f64::consts::SQRT_2)
                        || is_line((x + y) / std::f64::consts::SQRT_2))
            }
        }
    }

    pub fn draw(self, colour: Dye, length: i32) -> Option<Image> {
        let samples: Vec<f64> = (0..SAMPLES)
            .map(|at| (f64::from(at) + 0.5) / f64::from(SAMPLES))
            .collect();
        let place = |at: i32, sample: f64| (f64::from(at) + sample) / f64::from(length) - 0.5;
        painted((length, length).into(), |x, y| {
            let hits = samples.iter().flat_map(|down| {
                samples
                    .iter()
                    .filter(move |across| self.covers(place(x, **across), place(y, *down)))
            });
            (colour, hits.count() as f32 / (SAMPLES * SAMPLES) as f32)
        })
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn painted(
    size: Size<i32, Physical>,
    paint: impl Fn(i32, i32) -> (Dye, f32),
) -> Option<Image> {
    let pixels = (0..size.h)
        .flat_map(|y| (0..size.w).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let (colour, cover) = paint(x, y);
            let cover = cover.clamp(0.0, 1.0);
            let [red, green, blue] = colour.map(|part| (f32::from(part) * cover).round() as u8);
            [red, green, blue, (cover * 255.0).round() as u8]
        })
        .collect();
    Image::new(size, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Dye = [255; 3];

    fn cover(image: &Image, x: i32, y: i32) -> u8 {
        image.pixels[usize::try_from((y * image.size.w + x) * 4 + 3).unwrap()]
    }

    #[test]
    fn signs_are_drawn_around_the_middle() {
        let at = |sign: Sign, x: i32, y: i32| cover(&sign.draw(WHITE, 40).unwrap(), x, y);
        assert!(at(Sign::Close, 20, 20) > 100);
        assert_eq!(at(Sign::Close, 20, 14), 0);
        assert_eq!(at(Sign::Large, 20, 20), 0);
        assert!(at(Sign::Large, 12, 20) > 100);
        assert_eq!(at(Sign::Fullscreen, 12, 20), 0);
        assert!(at(Sign::Fullscreen, 12, 13) > 100);
        assert_eq!(at(Sign::Tab, 26, 12), 0);
        assert!(at(Sign::Tab, 14, 12) > 100);
        for button in [
            Button::Aside,
            Button::Maximise,
            Button::Fullscreen,
            Button::Tab,
            Button::Close,
        ] {
            for is_large in [true, false] {
                assert_eq!(at(Sign::of(button, is_large).unwrap(), 0, 0), 0);
            }
        }
    }
}
