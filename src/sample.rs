use crate::config::Config;
use crate::css::{Mood, Tree};
use crate::dress::{Dress, Facts, Over, Row, panel_in};
use crate::lens::Image;
use crate::looks::{Ghost, Ids, Left, Origin, Spot};
use crate::monitors::Monitor;
use crate::motion::Moving;
use crate::palette::Dye;
use crate::render::photograph;
use crate::state::State;
use crate::style::{Button, Look, SAMPLE};
use crate::text;
use crate::titles::{Search, changes};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size};
use smithay::wayland::shell::wlr_layer::Layer;
use std::mem;
use zestshell_settings_protocol::Changes;

const SMALL: f64 = 0.62;
const WIDE: f64 = 0.62;
const WIDE_ON_CARD: f64 = 0.8;
const PANEL: f64 = 24.0;
const EDGE: f64 = 24.0;
const WIDEST: f64 = 860.0;
const ROOM_FOR_TILE: f64 = 1000.0;
const COVER: f64 = 0.72;
const BORDER: f64 = 24.0;
const LINE: f64 = 7.0;
const STEP: f64 = 18.0;
const LINES: [f64; 7] = [0.7, 0.45, 0.85, 0.6, 0.3, 0.75, 0.5];
const DOT: f64 = 8.0;
const DOTS: u32 = 4;
const ICONS: [&str; 2] = ["zestfiles", "zestterm"];
const MOST_PIXELS: i32 = 4096;
const BESIDE: f64 = 14.0;
const ROOM_FOR_BARS: f64 = 620.0;
const LARGEST: f64 = 1.6;
const BARS_ON_CARD: f64 = 0.85;

#[derive(Clone)]
pub(crate) struct Wish {
    pub config: Config,
    pub size: Size<f64, Logical>,
    pub scale: f64,
    pub is_small: bool,
    pub is_of_bars: bool,
    pub titles: [String; 4],
    pub fields: [Changes; 2],
}

pub(crate) struct Sample {
    pub image: Image,
    pub problem: Option<String>,
    pub is_whole: bool,
}

struct Canvas {
    size: Size<i32, Physical>,
    scale: f64,
    pixels: Vec<u8>,
}

struct Kind {
    place: Spot,
    is_focused: bool,
    way: Mood,
    has_tabs: bool,
    over: Option<Button>,
    title: usize,
}

impl Kind {
    fn stacked(place: Spot, is_focused: bool) -> Self {
        Self {
            place,
            is_focused,
            way: Mood::Stacked,
            has_tabs: false,
            over: None,
            title: usize::from(!is_focused),
        }
    }

    fn tabbed(place: Spot, is_focused: bool) -> Self {
        Self {
            way: Mood::Tabbed,
            has_tabs: true,
            ..Self::stacked(place, is_focused)
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn toned([red, green, blue]: Dye, cover: f64) -> [u8; 4] {
    let part = |own: u8| (f64::from(own) * cover).round() as u8;
    [part(red), part(green), part(blue), part(u8::MAX)]
}

#[allow(clippy::cast_possible_truncation)]
fn rounded(length: f64) -> i32 {
    length.round() as i32
}

impl Canvas {
    fn new(size: Size<f64, Logical>, scale: f64) -> Self {
        let side = |own: f64| rounded(own * scale).clamp(1, MOST_PIXELS);
        let size = Size::from((side(size.w), side(size.h)));
        let bytes = 4 * size.w.unsigned_abs() as usize * size.h.unsigned_abs() as usize;
        Self {
            size,
            scale,
            pixels: vec![0; bytes],
        }
    }

    fn fill(&mut self, area: Spot, colour: [u8; 4]) {
        let whole = Rectangle::from_size(self.size);
        let area = area.to_physical(self.scale).to_i32_round();
        let Some(area) = whole.intersection(area) else {
            return;
        };
        let at = |own: i32| usize::try_from(own).unwrap_or_default();
        for row in area.loc.y..area.loc.y + area.size.h {
            let start = 4 * (at(row) * at(self.size.w) + at(area.loc.x));
            let own = &mut self.pixels[start..start + 4 * at(area.size.w)];
            for pixel in own.as_chunks_mut::<4>().0 {
                *pixel = colour;
            }
        }
    }

    fn texture(&self, renderer: &mut GlesRenderer) -> Result<GlesTexture, String> {
        let size: Size<i32, Buffer> = (self.size.w, self.size.h).into();
        renderer
            .import_memory(&self.pixels, Fourcc::Abgr8888, size, false)
            .map_err(text)
    }
}

fn spot(x: f64, y: f64, width: f64, height: f64) -> Spot {
    Spot::new((x, y).into(), (width.max(1.0), height.max(1.0)).into())
}

fn content(look: &Look, size: Size<f64, Logical>, scale: f64) -> Canvas {
    let dye = |name: &str| look.palette.named(name).unwrap_or_default();
    let mut canvas = Canvas::new(size, scale);
    canvas.fill(Spot::from_size(size), toned(dye("background"), COVER));
    let side = (size.w * 0.24).round();
    let raised = toned(dye("surface"), 0.9);
    canvas.fill(spot(0.0, 0.0, side, size.h), raised);
    let (quiet, bright) = (toned(dye("text-muted"), 0.55), toned(dye("accent"), 1.0));
    let mut y = STEP;
    for (at, part) in LINES.into_iter().cycle().enumerate() {
        if y + LINE > size.h {
            break;
        }
        let colour = if at == 1 { bright } else { quiet };
        let short = (side - BORDER) * (0.5 + part / 2.0);
        canvas.fill(spot(BORDER / 2.0, y, short, LINE), colour);
        let long = (size.w - side - 2.0 * BORDER) * part;
        canvas.fill(spot(side + BORDER, y, long, LINE), quiet);
        y += STEP;
    }
    canvas
}

fn bar(look: &Look, size: Size<f64, Logical>, scale: f64) -> Canvas {
    let dye = |name: &str| look.palette.named(name).unwrap_or_default();
    let mut canvas = Canvas::new(size, scale);
    canvas.fill(Spot::from_size(size), toned(dye("surface"), COVER));
    let y = (size.h - DOT) / 2.0;
    for at in 0..DOTS {
        let name = if at == 0 { "accent" } else { "text-muted" };
        let x = EDGE + f64::from(at) * 2.0 * DOT;
        canvas.fill(spot(x, y, DOT, DOT), toned(dye(name), 1.0));
    }
    let quiet = toned(dye("text-muted"), 0.8);
    canvas.fill(spot(size.w / 2.0 - 30.0, y, 60.0, DOT), quiet);
    canvas.fill(spot(size.w - EDGE - 40.0, y, 40.0, DOT), quiet);
    canvas
}

fn kinds(size: Size<f64, Logical>, top: f64, share: f64) -> Vec<Kind> {
    let has_tile = size.w > ROOM_FOR_TILE;
    let room = if has_tile {
        (size.w * 0.62).min(WIDEST)
    } else {
        size.w
    };
    let high = size.h - top - EDGE;
    let step = (high * 0.2).min(44.0);
    let wide = (room - 2.0 * EDGE) * share;
    let stacked =
        |is_focused: bool, x: f64, y: f64| Kind::stacked(spot(x, y, wide, high - step), is_focused);
    let mut all = vec![
        stacked(true, room - EDGE - wide, top + step),
        stacked(false, EDGE, top),
    ];
    if has_tile {
        let place = spot(room + EDGE, top, size.w - room - 2.0 * EDGE, high);
        all.push(Kind::tabbed(place, false));
    }
    all
}

fn bars(size: Size<f64, Logical>, is_small: bool) -> Vec<Kind> {
    let columns = if is_small { 1.0 } else { 2.0 };
    let wide = (size.w - (columns + 1.0) * BESIDE) / columns;
    let high = (size.h - 3.0 * BESIDE) / 2.0;
    let place = |column: f64, row: f64| {
        let (x, y) = (
            BESIDE + column * (wide + BESIDE),
            BESIDE + row * (high + BESIDE),
        );
        spot(x, y, wide, high)
    };
    if is_small {
        return vec![
            Kind::stacked(place(0.0, 0.0), true),
            Kind::stacked(place(0.0, 1.0), false),
        ];
    }
    vec![
        Kind::stacked(place(0.0, 0.0), true),
        Kind::stacked(place(1.0, 0.0), false),
        Kind {
            over: Some(Button::Close),
            title: 2,
            ..Kind::stacked(place(0.0, 1.0), true)
        },
        Kind::tabbed(place(1.0, 1.0), true),
    ]
}

impl State {
    fn sample_window(
        &self,
        renderer: &mut GlesRenderer,
        monitor: &Monitor,
        kind: &Kind,
        wish: &Wish,
    ) -> Result<Ghost, String> {
        let row = |at: usize| Row {
            id: at as u64 + 1,
            title: wish.titles[at].clone(),
            app: ICONS[at % 2].into(),
            icon: ICONS[at % 2].into(),
            is_shown: !kind.has_tabs || at % 2 == usize::from(!kind.is_focused),
        };
        let rows = if kind.has_tabs {
            vec![row(2), row(3)]
        } else {
            vec![row(kind.title)]
        };
        let mut facts = Facts {
            monitor: monitor.name.to_string(),
            space: monitor.space,
            app: SAMPLE.into(),
            moods: vec![kind.way],
            ways: vec![kind.way],
            rows,
            has_bar: !kind.has_tabs || self.look.bars.tabs,
            has_buttons: !kind.has_tabs,
            over: kind.over.map(Over::Button),
            ..Facts::default()
        };
        facts.moods.extend(kind.is_focused.then_some(Mood::Focus));
        let plan = facts.plan(&self.look.sheet);
        let (thickness, height) = (f64::from(plan.thickness()), f64::from(plan.bar()));
        let style = Moving::still(plan.window.clone());
        let mut dress = Dress::default();
        dress.follow(plan, &facts, self.moment, None);
        let inside = Size::from((
            (kind.place.size.w - 2.0 * thickness).max(1.0),
            (kind.place.size.h - 2.0 * thickness - height).max(1.0),
        ));
        let texture = content(&self.look, inside, wish.scale).texture(renderer)?;
        let left = Left {
            space: monitor.space,
            is_floating: true,
            thickness,
            bar: height,
            frame: 1.0,
            style,
            dress,
            ids: Ids::new(),
        };
        let origin = Origin::Window(Box::new(left));
        let on = monitor.name.clone();
        Ok(Ghost::still(texture, kind.place, on, origin))
    }

    fn sample_panel(
        &self,
        renderer: &mut GlesRenderer,
        monitor: &Monitor,
        size: Size<f64, Logical>,
        scale: f64,
    ) -> Result<Ghost, String> {
        let mut tree = Tree::default();
        let at = panel_in(&mut tree, &monitor.name, SAMPLE, None);
        let style = self.look.sheet.styles(&tree, at);
        let texture = bar(&self.look, size, scale).texture(renderer)?;
        let origin = Origin::Panel(Layer::Top, style);
        let place = Spot::new(Point::default(), size);
        Ok(Ghost::still(texture, place, monitor.name.clone(), origin))
    }

    fn drawn_sample(&self, renderer: &mut GlesRenderer, wish: &Wish) -> Result<Image, String> {
        let monitor = self.active_monitor();
        let whole = wish.size.to_physical(wish.scale).to_i32_round();
        let size = wish.size;
        let mut samples = Vec::new();
        let windows = if wish.is_of_bars {
            bars(size, wish.is_small)
        } else {
            let wide = Size::from((size.w, PANEL));
            samples.push(self.sample_panel(renderer, monitor, wide, wish.scale)?);
            let share = if wish.is_small { WIDE_ON_CARD } else { WIDE };
            kinds(size, PANEL + EDGE * 0.75, share)
        };
        let has_particles = self.config.particles.enabled && !wish.is_of_bars && !wish.is_small;
        let focused = windows.iter().position(|kind| kind.is_focused);
        let focused = focused.filter(|_| has_particles);
        let focused = focused.map(|at| at + samples.len());
        for kind in windows {
            samples.push(self.sample_window(renderer, monitor, &kind, wish)?);
        }
        let elements = self.draw_samples(renderer, monitor, &samples, focused, size, wish.scale);
        let ground = self.look.ground;
        photograph(renderer, &elements, ground, whole, wish.scale).map(|(image, _)| image)
    }

    pub(crate) fn draw_sample(&mut self, mut wish: Wish) -> Result<Sample, String> {
        let larger = match (wish.is_of_bars, wish.is_small) {
            (true, true) => BARS_ON_CARD,
            (true, false) => (wish.size.w / ROOM_FOR_BARS).clamp(1.0, LARGEST),
            (false, true) => SMALL,
            (false, false) => 1.0,
        };
        wish.size = wish.size.upscale(1.0 / larger);
        wish.scale *= larger;
        let whole = wish.size.to_physical(wish.scale);
        let fits = |side: f64| (1.0..=f64::from(MOST_PIXELS)).contains(&side);
        if !(fits(whole.w) && fits(whole.h)) {
            return Err("this size cannot be drawn".into());
        }
        let (look, problem) = Look::of(&wish.config);
        let config = wish.config.clone().dyed(&look.palette);
        let look = mem::replace(&mut self.look, look);
        let config = mem::replace(&mut self.config, config);
        self.moment = self.now();
        let before = changes();
        let image = self.with_renderer(|state, renderer| state.drawn_sample(renderer, &wish));
        self.look = look;
        self.config = config;
        Ok(Sample {
            image: image?,
            problem,
            is_whole: !Search::is_on() && changes() == before,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_of_a_sample_are_inside_and_overlap() {
        for (size, count, share) in [
            ((1368.0, 250.0), 3, WIDE),
            ((900.0, 250.0), 2, WIDE),
            ((420.0, 236.0), 2, WIDE_ON_CARD),
        ] {
            let size = Size::from(size);
            let all = kinds(size, 42.0, share);
            assert_eq!(all.len(), count);
            for kind in &all {
                assert!(Spot::from_size(size).contains_rect(kind.place), "{size:?}");
            }
            assert!(all[0].is_focused && all[0].place.overlaps(all[1].place));
            assert!(
                all[2..]
                    .iter()
                    .all(|tile| !tile.place.overlaps(all[0].place))
            );
        }
    }

    #[test]
    fn title_bars_are_beside_each_other() {
        for (size, is_small, count) in [
            ((620.0, 156.0), false, 4),
            ((900.0, 250.0), false, 4),
            ((300.0, 170.0), true, 2),
        ] {
            let size = Size::from(size);
            let all = bars(size, is_small);
            assert_eq!(all.len(), count);
            for (at, kind) in all.iter().enumerate() {
                assert!(Spot::from_size(size).contains_rect(kind.place), "{size:?}");
                let mut others = all[at + 1..].iter();
                assert!(others.all(|other| !other.place.overlaps(kind.place)));
            }
            assert!(all[0].is_focused && !all[1].is_focused);
        }
    }

    #[test]
    fn a_canvas_is_filled_inside_its_edges() {
        let mut canvas = Canvas::new((4.0, 2.0).into(), 2.0);
        assert_eq!(canvas.pixels.len(), 4 * 8 * 4);
        canvas.fill(spot(3.0, 1.0, 9.0, 9.0), toned([200, 100, 0], 0.5));
        let filled = canvas.pixels.as_chunks::<4>().0.iter();
        let filled: Vec<_> = filled.filter(|pixel| **pixel != [0; 4]).collect();
        assert_eq!(filled, [&[100, 50, 0, 128]; 4]);
    }
}
