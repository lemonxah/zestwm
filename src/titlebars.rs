use crate::config::Config;
use crate::presets::{self, KEY, OF_THE_THEME, PRESETS};
use crate::style::{
    Align, BAR_HEIGHTS, BUTTON_SIZES, BUTTON_SPACES, Bars, Button, Deed, FONT_SIZES, LINES, Look,
    MARGINS, PERCENTS, Shape, Slope, Wheel, When, listed,
};
use zestshell_settings_protocol::{Choice, Field, Group, Kind, Live, Page};

pub(crate) const PRESET: &str = "bars.preset";
pub(crate) const PREVIEW: &str = "bars.preview";
const TIP: &str = "Drawn larger than on the screen. At the bottom left, the pointer is on Close.";

type Known = (&'static str, &'static str);

fn options(all: impl Iterator<Item = Known>) -> Vec<Choice> {
    all.map(|(name, label)| Choice::new(name, label)).collect()
}

macro_rules! choice {
    ($kind:ident, $id:literal, $label:literal, $own:expr, $usual:expr) => {
        Field::choice(
            $id,
            $label,
            $own.name(),
            $usual.name(),
            options($kind::ALL.iter().map(|(_, name, label)| (*name, *label))),
        )
    };
}

fn number(
    id: &str,
    label: &str,
    (own, usual): (i32, i32),
    (min, max): (i32, i32),
    unit: &str,
) -> Field {
    let range = (min.into(), max.into(), 1.0);
    Field::number(id, label, own.into(), usual.into(), range).unit(unit)
}

fn colour(id: &str, label: &str, own: &str, usual: &str) -> Field {
    Field::new(id, label, own.into(), usual.into(), Kind::Colour)
}

fn buttons(id: &str, label: &str, own: &str, usual: &str) -> Field {
    let names = |all: &str| -> Vec<String> {
        let all = listed(all).unwrap_or_default();
        all.iter().map(|button| button.name().to_owned()).collect()
    };
    let known = options(Button::ALL.iter().map(|(_, name, label)| (*name, *label)));
    Field::list(id, label, &names(own), &names(usual), known, "Add a button")
}

fn ground(own: &Bars, usual: &Bars) -> Vec<Field> {
    let percent = |id: &str, label: &str, both: (i32, i32)| number(id, label, both, PERCENTS, "%");
    vec![
        number(
            "bars.height",
            "Height",
            (own.height, usual.height),
            BAR_HEIGHTS,
            "px",
        ),
        choice!(
            Slope,
            "bars.gradient",
            "Gradient",
            own.gradient,
            usual.gradient
        ),
        colour(
            "bars.active",
            "Colour with focus",
            &own.active,
            &usual.active,
        ),
        colour(
            "bars.active-end",
            "End of the gradient with focus",
            &own.active_end,
            &usual.active_end,
        ),
        colour(
            "bars.inactive",
            "Colour without focus",
            &own.inactive,
            &usual.inactive,
        ),
        colour(
            "bars.inactive-end",
            "End of the gradient without focus",
            &own.inactive_end,
            &usual.inactive_end,
        ),
        percent(
            "bars.opacity",
            "Opacity with focus",
            (own.opacity, usual.opacity),
        ),
        percent(
            "bars.inactive-opacity",
            "Opacity without focus",
            (own.inactive_opacity, usual.inactive_opacity),
        ),
        Field::toggle(
            "bars.blur",
            "Blur what is behind the bar",
            own.blur,
            usual.blur,
        ),
        Field::toggle(
            "bars.tabs",
            "Titles above tiles with tabs",
            own.tabs,
            usual.tabs,
        )
        .help("Off shows small marks above the window."),
        percent("bars.shine", "Shine", (own.shine, usual.shine)),
        number(
            "bars.line",
            "Line below",
            (own.line, usual.line),
            LINES,
            "px",
        ),
        colour(
            "bars.line-colour",
            "Colour of the line",
            &own.line_colour,
            &usual.line_colour,
        ),
    ]
}

fn title(own: &Bars, usual: &Bars) -> Vec<Field> {
    vec![
        choice!(Align, "bars.title", "Place", own.title, usual.title),
        Field::font("bars.font", "Font", &own.font, &usual.font).unset("Font of the system"),
        number(
            "bars.font-size",
            "Size",
            (own.font_size, usual.font_size),
            FONT_SIZES,
            "px",
        )
        .help("0 fits the size to the height of the bar."),
        Field::toggle("bars.bold", "Bold", own.bold, usual.bold),
        colour("bars.text", "Colour with focus", &own.text, &usual.text),
        colour(
            "bars.inactive-text",
            "Colour without focus",
            &own.inactive_text,
            &usual.inactive_text,
        ),
        number(
            "bars.text-shadow",
            "Shadow",
            (own.text_shadow, usual.text_shadow),
            PERCENTS,
            "%",
        ),
    ]
}

fn of_buttons(own: &Bars, usual: &Bars) -> Vec<Field> {
    vec![
        buttons("bars.left", "On the left", &own.left, &usual.left),
        buttons("bars.right", "On the right", &own.right, &usual.right),
        choice!(
            Shape,
            "bars.button-shape",
            "Shape",
            own.button_shape,
            usual.button_shape
        ),
        number(
            "bars.button-size",
            "Size",
            (own.button_size, usual.button_size),
            BUTTON_SIZES,
            "px",
        ),
        number(
            "bars.button-space",
            "Space between buttons",
            (own.button_space, usual.button_space),
            BUTTON_SPACES,
            "px",
        ),
        number(
            "bars.margin",
            "Space at the ends",
            (own.margin, usual.margin),
            MARGINS,
            "px",
        ),
        choice!(
            When,
            "bars.button-plate",
            "Show the background",
            own.button_plate,
            usual.button_plate
        ),
        choice!(
            When,
            "bars.button-sign",
            "Show the signs",
            own.button_sign,
            usual.button_sign
        ),
    ]
}

fn of_plates(own: &Bars, usual: &Bars) -> Vec<Field> {
    let or_plate = |bars: &Bars, text: &str| {
        let text = if text.is_empty() { &bars.button } else { text };
        text.to_owned()
    };
    let optional = |id: &str, label: &str, text: fn(&Bars) -> &str| {
        let (one, other) = (or_plate(own, text(own)), or_plate(usual, text(usual)));
        colour(id, label, &one, &other)
    };
    vec![
        colour("bars.button", "All buttons", &own.button, &usual.button),
        number(
            "bars.button-opacity",
            "Opacity",
            (own.button_opacity, usual.button_opacity),
            PERCENTS,
            "%",
        ),
        optional(
            "bars.inactive-button",
            "All buttons without focus",
            |bars| &bars.inactive_button,
        ),
        optional("bars.close", "Close", |bars| &bars.close),
        optional("bars.maximise", "Maximise", |bars| &bars.maximise),
        optional("bars.aside", "Put aside", |bars| &bars.aside),
        optional("bars.fullscreen", "Fullscreen", |bars| &bars.fullscreen),
        optional("bars.tab", "Into a tab", |bars| &bars.tab),
    ]
}

fn mouse(own: &Bars, usual: &Bars) -> Vec<Field> {
    vec![
        choice!(
            Deed,
            "bars.double-click",
            "Double click",
            own.double_click,
            usual.double_click
        ),
        choice!(
            Deed,
            "bars.middle-click",
            "Middle click",
            own.middle_click,
            usual.middle_click
        )
        .help("On a tab it closes the window."),
        choice!(
            Deed,
            "bars.right-click",
            "Right click",
            own.right_click,
            usual.right_click
        ),
        choice!(Wheel, "bars.wheel", "Wheel", own.wheel, usual.wheel)
            .help("With tabs it changes the tab."),
    ]
}

fn preset(config: &Config) -> Field {
    let of_the_theme = Choice::new(OF_THE_THEME, "Of the theme").note("Nothing is changed.");
    let others = PRESETS
        .iter()
        .map(|preset| Choice::new(preset.name, preset.label).note(preset.about));
    let options = std::iter::once(of_the_theme).chain(others).collect();
    let own = presets::chosen(&config.bars);
    Field::choice(PRESET, "Preset", own, OF_THE_THEME, options).drawn()
}

pub(crate) fn page(config: &Config, look: &Look) -> Page {
    let mut plain = config.clone();
    plain.bars.retain(|name, _| name == KEY);
    let (plain, _) = Look::of(&plain);
    let (own, usual) = (&look.bars, &plain.bars);
    let live = Live {
        tip: Some(TIP.into()),
        ..Live::default()
    };
    Page::new(
        "Title bars",
        vec![
            Group::new("", vec![Field::windows(PREVIEW, "Preview", live).drawn()]),
            Group::new("Preset", vec![preset(config)]).note(
                "A preset changes the title bars of the chosen theme. The settings below change the preset.",
            ),
            Group::new("Buttons", of_buttons(own, usual))
                .note("The icon moves the window, as the title does. Tiles have no buttons."),
            Group::new("Background of the buttons", of_plates(own, usual)).note(
                "A button with a colour of its own is opaque. The others have the colour and the opacity of all buttons.",
            ),
            Group::new("Bar", ground(own, usual)).note(
                "Title bars are above windows in stacked mode that do not draw their own, and in tabbed mode.",
            ),
            Group::new("Title", title(own, usual)),
            Group::new("Mouse", mouse(own, usual)),
        ],
    )
}
