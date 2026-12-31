use crate::css::{Content, Layer, Mood, Sheet, Size, Style, Tint};
use crate::dress::{Facts, Over, Plan, Row, What};
use crate::palette::written;
use crate::style::{
    Align, BAR_HEIGHTS, BUTTON_SIZES, BUTTON_SPACES, Bars, Button, FONT_SIZES, LINES, MARGINS,
    SAMPLE, Shape, Sketch, Slope, When,
};
use serde_json::Value;
use std::sync::Arc;

const BUTTONS: [Button; 5] = [
    Button::Aside,
    Button::Maximise,
    Button::Fullscreen,
    Button::Tab,
    Button::Close,
];
const USUAL_HEIGHT: f64 = 30.0;
const ALMOST_ROUND: f64 = 0.45;
const BOLD: i32 = 600;
const HALF_TURN: i32 = 18_000;
const USUAL_FONTS: [&str; 2] = ["sans", "sans-serif"];
const LEFT: usize = 3;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;

type Of<T> = fn(&Style) -> T;

struct Seen {
    button: Button,
    focused: Arc<Style>,
    other: Arc<Style>,
    over: Arc<Style>,
}

struct Measured {
    bar: [Arc<Style>; 2],
    title: [Arc<Style>; 2],
    groups: [Option<Arc<Style>>; 2],
    buttons: Vec<Seen>,
}

#[derive(Clone, Copy, PartialEq)]
struct Ground {
    from: Tint,
    to: Tint,
    angle: Option<i32>,
}

fn plan(sheet: &Sheet, has_focus: bool, over: Option<Button>) -> Plan {
    let row = Row {
        id: 1,
        title: SAMPLE.into(),
        app: SAMPLE.into(),
        icon: String::new(),
        is_shown: true,
    };
    let mut facts = Facts {
        app: SAMPLE.into(),
        moods: vec![Mood::Stacked],
        ways: vec![Mood::Stacked],
        rows: vec![row],
        has_bar: true,
        has_buttons: true,
        over: over.map(Over::Button),
        ..Facts::default()
    };
    facts.moods.extend(has_focus.then_some(Mood::Focus));
    facts.plan(sheet)
}

fn of(plan: &Plan, what: impl Fn(What) -> bool) -> Option<Arc<Style>> {
    plan.style_of(what).cloned()
}

fn of_button(plan: &Plan, wanted: Button) -> Option<Arc<Style>> {
    of(
        plan,
        |what| matches!(what, What::Button(own, _) if own == wanted),
    )
}

impl Measured {
    fn new(sheet: &Sheet) -> Self {
        let plans = [true, false].map(|has_focus| plan(sheet, has_focus, None));
        let one =
            |what: fn(What) -> bool| [0, 1].map(|at| of(&plans[at], what).unwrap_or_default());
        let group = |wanted: bool| {
            of(
                &plans[0],
                |what| matches!(what, What::Group { is_right } if is_right == wanted),
            )
        };
        let seen = |button: Button| {
            Some(Seen {
                button,
                focused: of_button(&plans[0], button)?,
                other: of_button(&plans[1], button)?,
                over: of_button(&plan(sheet, true, Some(button)), button)?,
            })
        };
        Self {
            bar: one(|what| what == What::Bar),
            title: one(|what| matches!(what, What::Title(_))),
            groups: [group(false), group(true)],
            buttons: BUTTONS.into_iter().filter_map(seen).collect(),
        }
    }

    fn margin(&self) -> Option<f64> {
        let group = |at: usize, side: usize| {
            let own = self.groups[at].as_ref()?;
            Some(self.bar[0].padding[side] + own.margin[side] + own.padding[side])
        };
        group(0, LEFT).or_else(|| group(1, RIGHT))
    }

    fn space(&self) -> Option<f64> {
        let button = self.buttons.first()?;
        let [_, right, _, left] = button.focused.margin;
        let mut groups = self.groups.iter().flatten();
        Some(left + right + groups.next().map_or(0.0, |group| group.gap))
    }

    fn plates(&self) -> Vec<[Tint; 3]> {
        let own = self.buttons.iter();
        own.map(|own| [&own.focused, &own.other, &own.over].map(|own| ground(own).from))
            .collect()
    }

    fn signs(&self) -> Vec<[bool; 2]> {
        let own = self.buttons.iter();
        own.map(|own| [&own.focused, &own.over].map(|own| own.content != Content::None))
            .collect()
    }
}

fn ground(style: &Style) -> Ground {
    let slopes = style.layers.iter().rev().filter_map(|layer| match layer {
        Layer::Slope(own) => Some(own),
        Layer::Picture(..) => None,
    });
    let mut slopes = slopes.filter_map(|own| {
        let ((from, _), (to, _)) = (own.stops.first()?, own.stops.last()?);
        let is_seen = own.stops.iter().any(|(tint, _)| tint[3] > 0);
        is_seen.then_some((*from, *to, own.angle))
    });
    match slopes.next() {
        Some((from, to, angle)) => Ground {
            from,
            to,
            angle: (from != to).then_some(angle),
        },
        None => Ground {
            from: style.ground,
            to: style.ground,
            angle: None,
        },
    }
}

fn percent(cover: u8) -> i32 {
    (i32::from(cover) * 100 + 127) / 255
}

fn hex([red, green, blue, _]: Tint) -> Value {
    written([red, green, blue]).into()
}

#[allow(clippy::cast_possible_truncation)]
fn whole(length: f64, (least, most): (i32, i32)) -> Value {
    (length.round() as i32).clamp(least, most).into()
}

fn listed(all: &[Button]) -> Value {
    let names: Vec<&str> = all.iter().map(|button| button.name()).collect();
    names.join(", ").into()
}

fn shape(style: &Style) -> Shape {
    if matches!(style.height, Some(Size::Part(part)) if part >= 1.0) {
        return Shape::Full;
    }
    let width = style.width.map_or(USUAL_HEIGHT, |own| own.of(USUAL_HEIGHT));
    let part = match style.corners[0] {
        Size::Part(part) => part,
        Size::Px(own) => own / width.max(1.0),
    };
    if part >= ALMOST_ROUND {
        Shape::Round
    } else if part > 0.0 {
        Shape::Rounded
    } else {
        Shape::Square
    }
}

fn grounds(own: &mut Sketch, before: &Measured, after: &Measured) {
    let both = [&before.bar, &after.bar].map(|bar| [ground(&bar[0]), ground(&bar[1])]);
    let [before, after] = both;
    if before == after {
        return;
    }
    let names = [
        ("active", "active-end", "opacity"),
        ("inactive", "inactive-end", "inactive-opacity"),
    ];
    for (ground, (from, to, opacity)) in after.iter().zip(names) {
        let cover = ground.from[3].max(ground.to[3]);
        own.insert(opacity.into(), percent(cover).into());
        if cover > 0 {
            own.insert(from.into(), hex(ground.from));
            own.insert(to.into(), hex(ground.to));
        }
    }
    let angle = after.iter().find_map(|ground| ground.angle);
    let slope = angle.map_or(Slope::None, |angle| {
        let from_top = angle.rem_euclid(HALF_TURN);
        if (HALF_TURN / 4..HALF_TURN * 3 / 4).contains(&from_top) {
            Slope::Across
        } else {
            Slope::Down
        }
    });
    own.insert("gradient".into(), slope.name().into());
    own.insert("shine".into(), 0.into());
}

fn most(all: &[Tint]) -> Option<Tint> {
    let count = |tint: &Tint| all.iter().filter(|own| *own == tint).count();
    let first = all.iter().rev().max_by_key(|tint| count(tint))?;
    (count(first) > 1 || all.len() == 1).then_some(*first)
}

fn plates(own: &mut Sketch, before: &Measured, after: &Measured) {
    let all = after.plates();
    if all == before.plates() || all.is_empty() {
        return;
    }
    let is_seen = |at: usize| all.iter().any(|plates| plates[at][3] > 0);
    let (when, at) = if is_seen(0) {
        (When::Always, 0)
    } else if is_seen(2) {
        (When::Hover, 2)
    } else {
        (When::Never, 2)
    };
    own.insert("button-plate".into(), when.name().into());
    if when == When::Never {
        return;
    }
    let names = after.buttons.iter().map(|own| own.button);
    let shown: Vec<(Button, [Tint; 3])> = names
        .zip(all)
        .filter(|(_, plates)| plates[at][3] > 0)
        .collect();
    let others = shown.iter().filter(|(own, _)| *own != Button::Close);
    let others: Vec<Tint> = others.map(|(_, plates)| plates[at]).collect();
    let common = most(&others);
    if let Some(common) = common {
        own.insert("button".into(), hex(common));
        own.insert("button-opacity".into(), percent(common[3]).into());
    }
    for (button, plates) in &shown {
        let is_common = Some(plates[at]) == common;
        let colour = if is_common {
            "".into()
        } else {
            hex(plates[at])
        };
        own.insert(button.name().into(), colour);
    }
    let quiet = shown.iter().map(|(_, plates)| (plates[0], plates[1]));
    let quiet = quiet.filter(|(focused, other)| focused != other && other[3] > 0);
    let quiet = quiet.map(|(_, other)| hex(other)).next();
    if when == When::Always {
        own.insert("inactive-button".into(), quiet.unwrap_or_else(|| "".into()));
    }
}

fn signs(own: &mut Sketch, before: &Measured, after: &Measured) {
    let all = after.signs();
    if all == before.signs() || all.is_empty() {
        return;
    }
    let is_seen = |at: usize| all.iter().any(|signs| signs[at]);
    let when = if is_seen(0) {
        When::Always
    } else if is_seen(1) {
        When::Hover
    } else {
        When::Never
    };
    own.insert("button-sign".into(), when.name().into());
}

fn change<T: PartialEq>(before: &Style, after: &Style, of: Of<T>) -> Option<T> {
    let own = of(after);
    (of(before) != own).then_some(own)
}

pub(crate) fn measured(plain: &Sheet, themed: &Sheet) -> Sketch {
    let (before, after) = (Measured::new(plain), Measured::new(themed));
    let mut own = Sketch::new();
    let mut set = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            own.insert(name.to_owned(), value);
        }
    };
    let (bar, title) = (
        [&before.bar[0], &after.bar[0]],
        [&before.title, &after.title],
    );
    let height = change(bar[0], bar[1], |own| {
        own.height.map(|own| own.of(USUAL_HEIGHT))
    });
    set(
        "height",
        height.map(|own| whole(own.unwrap_or(USUAL_HEIGHT), BAR_HEIGHTS)),
    );
    let lists = change(bar[0], bar[1], |own| (own.left.clone(), own.right.clone()));
    if let Some((left, right)) = lists {
        set("left", Some(listed(&left)));
        set("right", Some(listed(&right)));
    }
    let blur = change(bar[0], bar[1], |own| own.blur.is_some());
    set("blur", blur.map(Value::from));
    let line = change(bar[0], bar[1], |own| own.border[BOTTOM]);
    if let Some(line) = line {
        set("line", Some(whole(line.width, LINES)));
        set("line-colour", (line.width > 0.0).then(|| hex(line.colour)));
    }
    let [plain, themed] = [title[0], title[1]];
    let place = change(&plain[0], &themed[0], |own| (own.is_hidden, own.align));
    let place = place.map(|(is_hidden, align)| if is_hidden { Align::Hidden } else { align });
    set("title", place.map(|own| own.name().into()));
    let font = change(&plain[0], &themed[0], |own| own.font.clone());
    let font = font.map(|own| {
        if USUAL_FONTS.contains(&&*own) {
            "".into()
        } else {
            own
        }
    });
    set("font", font.map(|own| own.trim_matches('"').into()));
    let size = change(&plain[0], &themed[0], |own| own.font_size);
    set("font-size", size.map(|own| whole(own, FONT_SIZES)));
    let bold = change(&plain[0], &themed[0], |own| own.weight >= BOLD);
    set("bold", bold.map(Value::from));
    let shadow = change(&plain[0], &themed[0], |own| {
        own.text_shadow.map_or(0, |own| percent(own.colour[3]))
    });
    set("text-shadow", shadow.map(Value::from));
    for (at, name) in ["text", "inactive-text"].into_iter().enumerate() {
        let colour = change(&plain[at], &themed[at], |own| own.colour);
        set(name, colour.map(hex));
    }
    let margin = after.margin().filter(|own| before.margin() != Some(*own));
    set("margin", margin.map(|own| whole(own, MARGINS)));
    if let (Some(one), Some(other)) = (before.buttons.first(), after.buttons.first()) {
        let (one, other) = (&one.focused, &other.focused);
        let form = change(one, other, shape);
        set("button-shape", form.map(|own| own.name().into()));
        let size = change(one, other, |own| own.width.map(|own| own.of(USUAL_HEIGHT)));
        let size = size.flatten().map(|own| whole(own, BUTTON_SIZES));
        set("button-size", size);
        let space = after.space().filter(|own| before.space() != Some(*own));
        set("button-space", space.map(|own| whole(own, BUTTON_SPACES)));
    }
    grounds(&mut own, &before, &after);
    plates(&mut own, &before, &after);
    signs(&mut own, &before, &after);
    own.retain(|name, value| {
        Bars::of([&Sketch::from_iter([(name.clone(), value.clone())])]).is_ok()
    });
    own
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::css::{Off, Side, section, usual};
    use crate::palette::Palette;
    use crate::pictures::Pictures;
    use crate::presets::{PRESETS, layers};
    use crate::style::own_bars;
    use std::collections::BTreeSet;

    fn text(bars: &Bars) -> String {
        let config = Config::default();
        usual(&config, bars, &Palette::default(), &Pictures::new())
    }

    fn sheet(text: &str, sections: &[String]) -> Sheet {
        Sheet::layered(text, &[], sections, false, Off::default())
    }

    fn all() -> Vec<(String, Bars)> {
        let presets = PRESETS.iter().map(|preset| {
            let name = Value::from(preset.name);
            let own = Sketch::from_iter([("preset".to_owned(), name)]);
            let bars = Bars::of(&layers(&own)).unwrap();
            (format!("preset {}", preset.name), bars)
        });
        let themes = own_bars().into_iter();
        let themes = themes.map(|(name, bars)| (name.to_owned(), bars));
        themes.chain(presets).collect()
    }

    fn keys() -> BTreeSet<String> {
        let text = include_str!("../README.md");
        let (_, own) = text.split_once("```toml\n[bars]\n").unwrap();
        let own = own.split_once("```").unwrap().0;
        let own: Sketch = toml_edit::de::from_str(own).unwrap();
        own.into_iter().map(|(name, _)| name).collect()
    }

    fn looks(sheet: &Sheet) -> Vec<String> {
        let mut all = Vec::new();
        for has_focus in [true, false] {
            for over in std::iter::once(None).chain(BUTTONS.map(Some)) {
                let plan = plan(sheet, has_focus, over);
                let parts = plan.all().map(|(what, style)| {
                    let mut own = Style::clone(style);
                    (own.serial, own.is_blur_firm) = (0, false);
                    own.variables = Arc::default();
                    if !matches!(what, What::Title(_)) {
                        own.text_shadow = None;
                        own.align = Align::Left;
                    }
                    if !matches!(what, What::Title(_) | What::Button(..)) {
                        own.colour = Tint::default();
                    }
                    for side in own.border.iter_mut().filter(|side| side.width == 0.0) {
                        *side = Side::default();
                    }
                    format!("{has_focus} {over:?} {what:?} {own:?}")
                });
                all.extend(parts);
            }
        }
        all
    }

    #[test]
    fn a_section_with_all_settings_is_the_whole_look() {
        let from = all();
        for (name, bars) in &from {
            let own = section(&Config::default(), bars, &keys());
            for (before, plain) in &from {
                let layered = sheet(&text(plain), std::slice::from_ref(&own));
                assert_eq!(layered.problem(), None);
                let (one, other) = (looks(&layered), looks(&sheet(&text(bars), &[])));
                assert_eq!(one.len(), other.len());
                for (one, other) in one.iter().zip(&other) {
                    assert_eq!(one, other, "{name} over {before}");
                }
            }
        }
    }

    #[test]
    fn what_a_stylesheet_draws_is_read_back() {
        let plain = sheet(&text(&Bars::default()), &[]);
        assert!(measured(&plain, &plain).is_empty());
        for (name, bars) in all() {
            let own = measured(&plain, &sheet(&text(&bars), &[]));
            let own = Bars::of([&own]).unwrap().dyed(&Palette::default());
            let mut wanted = bars.dyed(&Palette::default());
            wanted.preset.clone_from(&own.preset);
            if own.shine == 0 {
                wanted.shine = 0;
            }
            if wanted.line == 0 {
                wanted.line_colour.clone_from(&own.line_colour);
            }
            if wanted.opacity == 0 {
                wanted.active.clone_from(&own.active);
                wanted.active_end.clone_from(&own.active_end);
            } else if wanted.gradient == Slope::None {
                wanted.active_end.clone_from(&wanted.active);
                wanted.inactive_end.clone_from(&wanted.inactive);
            }
            for (hidden, own) in [
                (&mut wanted.fullscreen, &own.fullscreen),
                (&mut wanted.tab, &own.tab),
                (&mut wanted.inactive_button, &own.inactive_button),
            ] {
                if hidden.is_empty() == own.is_empty() || own.is_empty() {
                    hidden.clone_from(own);
                }
            }
            assert_eq!(own, wanted, "{name}");
        }
    }
}
