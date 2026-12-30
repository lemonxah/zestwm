use crate::config::{Change, Config};
use crate::lists::{Told, word};
use crate::tree::Area;
use serde::Deserialize;
use serde_json::Value as Json;
use smithay::utils::{Logical, Point, Size};
use std::collections::BTreeMap;
use toml_edit::{Array, Value};
use zestshell_settings_protocol::{Button, Choice, Field, Group, Input, Item, Page, Tab, Typed};

pub(crate) const TABLE: &str = "window.";
pub(crate) const SIMPLE: &str = "rules.";
pub(crate) const NEW: &str = "new.rule";
pub(crate) const RULES: Told = Told {
    page: "Window rules",
    undo: "undo.rules",
};
const OF_SIMPLE: &str = "rule.";
const APP: &str = "app";
const TITLE: &str = "title";
const WORKSPACE: &str = "workspace";
const FLOAT: &str = "float";
const WHICH: &str = "which";
const OPEN: &str = "app:";
const LAST_SPACE: u32 = 9;
const YES_OR_NO: [(&str, &str); 3] = [("", "As usual"), ("true", "Yes"), ("false", "No")];
const REMOVE: &str = ".remove";
const OPACITIES: (i32, i32) = (10, 100);

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Rule {
    pub app: String,
    pub title: String,
    pub workspace: Option<u32>,
    pub float: Option<bool>,
    pub fullscreen: Option<bool>,
    pub focus: Option<bool>,
    pub aside: Option<bool>,
    pub bar: Option<bool>,
    pub blur: Option<bool>,
    pub tearing: Option<bool>,
    pub opacity: Option<i32>,
    pub size: Option<(i32, i32)>,
    pub place: Option<(i32, i32)>,
}

fn fits(wanted: &str, own: &str) -> bool {
    let (wanted, own) = (wanted.to_lowercase(), own.to_lowercase());
    let Some((start, rest)) = wanted.split_once('*') else {
        return wanted == own;
    };
    let Some(mut left) = own.strip_prefix(start) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let end = parts.pop().unwrap_or_default();
    for part in parts {
        let Some(at) = left.find(part) else {
            return false;
        };
        left = &left[at + part.len()..];
    }
    left.ends_with(end)
}

fn pair(text: &str, between: char) -> Option<(i32, i32)> {
    let (one, other) = text.split_once(between)?;
    Some((one.trim().parse().ok()?, other.trim().parse().ok()?))
}

pub(crate) fn value_of(id: &str, text: &str) -> Result<Value, String> {
    let name = id.rsplit('.').next().unwrap_or_default();
    let number = || -> Result<i64, String> {
        text.trim()
            .parse()
            .map_err(|_| format!("{text} is not a number"))
    };
    let both = |between: char, example: &str| {
        let (one, other) =
            pair(text, between).ok_or_else(|| format!("{text} is not like {example}"))?;
        let array: Array = [i64::from(one), i64::from(other)].into_iter().collect();
        Ok(Value::from(array))
    };
    match name {
        "app" | "title" => Ok(text.into()),
        WORKSPACE => Ok(number_of(text)?.into()),
        "opacity" => Ok(number()?.into()),
        "size" => both('x', "960x540"),
        "place" => both(',', "20, 20"),
        _ => match text {
            "true" => Ok(true.into()),
            "false" => Ok(false.into()),
            _ => Err(format!("{text} is not true or false")),
        },
    }
}

fn number_of(text: &str) -> Result<i64, String> {
    let number: Option<u32> = text.trim().parse().ok();
    number
        .filter(|number| *number > 0)
        .map(i64::from)
        .ok_or_else(|| format!("{text} is not the number of a workspace"))
}

fn spaces(own: Option<u32>) -> Vec<Choice> {
    let usual = Choice::new("", "As usual");
    let more = own.filter(|own| *own > LAST_SPACE);
    let numbers = (1..=LAST_SPACE).chain(more);
    let numbers = numbers.map(|number| Choice::new(number.to_string(), number.to_string()));
    std::iter::once(usual).chain(numbers).collect()
}

fn form(apps: &[String]) -> Field {
    let open = apps.iter().map(|app| Choice {
        value: format!("{OPEN}{app}"),
        label: app.clone(),
        ..Choice::default()
    });
    let others = [
        Choice::new(APP, "Another app"),
        Choice::new(TITLE, "Windows with a title"),
    ];
    let which = Typed::Choice {
        options: open.chain(others).collect(),
    };
    let text = |id: &str, label: &str, hint: &str| {
        Input::new(id, label, Typed::Text)
            .hint(hint)
            .least(1)
            .when(WHICH, &[id])
    };
    let inputs = vec![
        Input::new(WHICH, "For", which).value(APP),
        text(APP, "App", "mpv"),
        text(TITLE, "Title", "*Picture-in-Picture*"),
        Input::new(
            WORKSPACE,
            "Workspace",
            Typed::Choice {
                options: spaces(None),
            },
        ),
        Input::new(
            FLOAT,
            "Float",
            Typed::Choice {
                options: Choice::list(&YES_OR_NO),
            },
        ),
    ];
    let add = Button::new(format!("{NEW}.add"), "Add").sends().closes();
    Field::form(NEW, "Add a rule", "plus", inputs, vec![add]).telling(
        "* stands for any text. The rest of the rule is set after it was added.",
        None,
    )
}

pub(crate) fn page(config: &Config, apps: &[String]) -> Page {
    let simple = config.rules.iter().map(|(app, space)| {
        let rule = Rule {
            app: app.clone(),
            workspace: Some(*space),
            ..Rule::default()
        };
        rule.item(&format!("{OF_SIMPLE}{app}"))
    });
    let own = config.window.iter().enumerate();
    let own = own.map(|(index, rule)| rule.item(&format!("{TABLE}{index}")));
    let new = Tab::new("", vec![Group::new("", vec![form(apps)])]);
    let new = Item {
        adds: true,
        ..Item::new(format!("{NEW}s"), "Add a rule", vec![new])
            .sign("plus")
            .about("For new windows of an app, or with a title.")
    };
    Page {
        items: simple.chain(own).chain([new]).collect(),
        ..Page::new(RULES.page, Vec::new())
    }
}

pub(crate) fn simple_app(id: &str) -> Option<&str> {
    Some(id.strip_prefix(OF_SIMPLE)?.rsplit_once('.')?.0)
}

pub(crate) fn sent(config: &Config, form: &Json) -> Result<Vec<Change>, String> {
    let which = word(form, WHICH);
    let (name, own) = match which.strip_prefix(OPEN) {
        Some(app) => (APP, app),
        None => (which, word(form, which)),
    };
    if own.is_empty() {
        return Err("a rule needs an app or a title".into());
    }
    let is_there = config.window.iter().any(|rule| {
        let (one, other) = if name == APP {
            (&rule.app, &rule.title)
        } else {
            (&rule.title, &rule.app)
        };
        one.eq_ignore_ascii_case(own) && other.is_empty()
    });
    let mut simple = config.rules.keys();
    if is_there || name == APP && simple.any(|app| app.eq_ignore_ascii_case(own)) {
        return Err(format!("{own} has a rule already"));
    }
    let index = config.window.len();
    let mut changes = vec![(format!("{TABLE}{index}.{name}"), Some(own.into()))];
    for name in [WORKSPACE, FLOAT] {
        let id = format!("{TABLE}{index}.{name}");
        let text = word(form, name);
        if !text.is_empty() {
            let value = value_of(&id, text)?;
            changes.push((id, Some(value)));
        }
    }
    Ok(changes)
}

pub(crate) fn removed(config: &Config, id: &str) -> Option<Change> {
    let id = id.strip_suffix(REMOVE)?;
    if let Some(app) = id.strip_prefix(OF_SIMPLE) {
        let is_there = config.rules.contains_key(app);
        return is_there.then(|| (format!("{SIMPLE}{app}"), None));
    }
    let index: usize = id.strip_prefix(TABLE)?.parse().ok()?;
    (index < config.window.len()).then(|| (id.to_owned(), None))
}

pub(crate) fn of_simple(
    config: &Config,
    wanted: &BTreeMap<String, String>,
) -> Result<Vec<Change>, String> {
    let mut apps: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for (id, text) in wanted {
        let own = id
            .strip_prefix(OF_SIMPLE)
            .and_then(|id| id.rsplit_once('.'));
        let (app, name) = own.ok_or_else(|| format!("{id} is not known"))?;
        apps.entry(app).or_default().insert(name, text.trim());
    }
    let mut changes = Vec::new();
    let mut index = config.window.len();
    for (old, mut own) in apps {
        let space = config.rules.get(old).ok_or("there is no such rule")?;
        let space = space.to_string();
        let app = own.remove(APP).unwrap_or(old);
        let space = own.remove(WORKSPACE).unwrap_or(&space);
        let is_simple = own.values().all(|text| text.is_empty())
            && !(app.is_empty() || app.contains('*') || space.is_empty());
        if is_simple {
            if app != old {
                changes.push((format!("{SIMPLE}{old}"), None));
            }
            changes.push((format!("{SIMPLE}{app}"), Some(number_of(space)?.into())));
            continue;
        }
        changes.push((format!("{SIMPLE}{old}"), None));
        own.extend([(APP, app), (WORKSPACE, space)]);
        for (name, text) in own.into_iter().filter(|(_, text)| !text.is_empty()) {
            let id = format!("{TABLE}{index}.{name}");
            let value = value_of(&id, text)?;
            changes.push((id, Some(value)));
        }
        index += 1;
    }
    Ok(changes)
}

fn answer(id: &str, name: &str, label: &str, own: Option<bool>) -> Field {
    let own = own.map_or("", |own| if own { "true" } else { "false" });
    let options = Choice::list(&YES_OR_NO);
    Field::choice(&format!("{id}.{name}"), label, own, "", options)
}

impl Rule {
    fn name(&self) -> String {
        match (self.app.as_str(), self.title.as_str()) {
            (app, "") => app.to_owned(),
            ("", title) => title.to_owned(),
            (app, title) => format!("{app}, {title}"),
        }
    }

    fn state(&self) -> String {
        let floats = self.floats() == Some(true);
        let mut words: Vec<String> = Vec::new();
        words.extend(self.workspace.map(|number| format!("Workspace {number}")));
        words.extend(floats.then(|| "Floats".into()));
        words.extend((self.fullscreen == Some(true)).then(|| "Fullscreen".into()));
        words.extend((self.aside == Some(true)).then(|| "Put aside".into()));
        words.extend(self.opacity.map(|opacity| format!("Opacity {opacity}%")));
        let is_named_only = Self {
            app: self.app.clone(),
            title: self.title.clone(),
            ..Self::default()
        };
        if words.is_empty() {
            words.push(if *self == is_named_only {
                "Changes nothing yet".into()
            } else {
                "Other changes".into()
            });
        }
        words.join(" · ")
    }

    fn item(&self, id: &str) -> Item {
        let groups = vec![
            Group::new("Windows", self.which(id)).note(
                "* stands for any text. If several rules fit a window, the later one counts.",
            ),
            Group::new("Where they open", self.opened(id)),
            Group::new("Look", self.look(id)),
        ];
        let sign = if self.app.is_empty() {
            "type"
        } else {
            "app-window"
        };
        let item = Item::new(id, &self.name(), vec![Tab::new("", groups)]);
        Item {
            buttons: vec![Button::new(format!("{id}{REMOVE}"), "Remove")],
            ..item.named().sign(sign).state(self.state())
        }
    }

    fn which(&self, id: &str) -> Vec<Field> {
        vec![
            Field::text(&format!("{id}.{APP}"), "App", &self.app, &self.app)
                .help("The class that zwmctl clients shows, such as mpv."),
            Field::text(&format!("{id}.{TITLE}"), "Title", &self.title, &self.title)
                .help("Such as *Picture-in-Picture*."),
        ]
    }

    fn opened(&self, id: &str) -> Vec<Field> {
        let text = |name: &str, label: &str, own: Option<String>| {
            Field::text(&format!("{id}.{name}"), label, &own.unwrap_or_default(), "")
        };
        let own = self
            .workspace
            .map_or_else(String::new, |own| own.to_string());
        let options = spaces(self.workspace);
        let size = self.size.map(|(width, height)| format!("{width}x{height}"));
        let place = self.place.map(|(x, y)| format!("{x}, {y}"));
        vec![
            Field::choice(&format!("{id}.{WORKSPACE}"), "Workspace", &own, "", options),
            answer(id, FLOAT, "Float", self.float),
            text("size", "Size", size).help("Such as 960x540. The window floats."),
            text("place", "Place", place).help(
                "Such as 20, 20 from the left and the top, or -20, -20 from the right and the bottom. The window floats.",
            ),
            answer(id, "fullscreen", "Fullscreen", self.fullscreen),
            answer(id, "focus", "Focus when it opens", self.focus),
            answer(id, "aside", "Put aside when it opens", self.aside),
        ]
    }

    fn look(&self, id: &str) -> Vec<Field> {
        let opacity = self.opacity.map_or_else(String::new, |own| own.to_string());
        vec![
            answer(id, "bar", "Title bar in stacked mode", self.bar),
            answer(id, "blur", "Blur behind it", self.blur),
            Field::text(&format!("{id}.opacity"), "Opacity", &opacity, "")
                .help("10 to 100 percent."),
            answer(id, "tearing", "Tearing in fullscreen", self.tearing),
        ]
    }

    pub fn check(&self) -> Result<(), String> {
        let name = if self.app.is_empty() {
            &self.title
        } else {
            &self.app
        };
        if name.is_empty() {
            return Err("window: a rule needs app or title".into());
        }
        if self.workspace == Some(0) {
            return Err(format!("window {name}: workspaces start with 1"));
        }
        if let Some(opacity) = self.opacity {
            crate::config::within(&format!("window {name}: opacity"), opacity, OPACITIES)?;
        }
        if self
            .size
            .is_some_and(|(width, height)| width < 1 || height < 1)
        {
            return Err(format!("window {name}: size has to be larger than 0"));
        }
        Ok(())
    }

    fn is_for(&self, app: &str, title: &str) -> bool {
        (self.app.is_empty() || fits(&self.app, app))
            && (self.title.is_empty() || fits(&self.title, title))
    }

    pub fn fitting<'a>(
        all: &'a [Self],
        app: &'a str,
        title: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        let own = all.iter().enumerate();
        own.filter(move |(_, rule)| rule.is_for(app, title))
            .map(|(at, _)| at)
    }

    pub fn over(all: &[Self], app: &str, title: &str) -> Self {
        let mut found = Self::default();
        for at in Self::fitting(all, app, title) {
            let rule = &all[at];
            found.workspace = rule.workspace.or(found.workspace);
            found.float = rule.float.or(found.float);
            found.fullscreen = rule.fullscreen.or(found.fullscreen);
            found.focus = rule.focus.or(found.focus);
            found.aside = rule.aside.or(found.aside);
            found.bar = rule.bar.or(found.bar);
            found.blur = rule.blur.or(found.blur);
            found.tearing = rule.tearing.or(found.tearing);
            found.opacity = rule.opacity.or(found.opacity);
            found.size = rule.size.or(found.size);
            found.place = rule.place.or(found.place);
        }
        found
    }

    pub(crate) fn floats(&self) -> Option<bool> {
        let is_placed = self.size.is_some() || self.place.is_some();
        self.float.or(is_placed.then_some(true))
    }

    pub(crate) fn placed(&self, size: Size<i32, Logical>, screen: Area) -> Option<Area> {
        let (x, y) = self.place?;
        let from = |wanted: i32, own: i32, whole: i32| {
            if wanted < 0 {
                whole - own + wanted
            } else {
                wanted
            }
        };
        let at = (
            from(x, size.w, screen.size.w),
            from(y, size.h, screen.size.h),
        );
        Some(Area::new(screen.loc + Point::from(at), size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_with_stars() {
        for (wanted, own) in [
            ("mpv", "MPV"),
            ("steam_app_*", "steam_app_438100"),
            ("*picture*", "Picture-in-Picture"),
            ("*.exe", "game.exe"),
            ("a*b*c", "axxbyyc"),
            ("*", ""),
        ] {
            assert!(fits(wanted, own), "{wanted} {own}");
        }
        for (wanted, own) in [("mpv", "mpv2"), ("steam*", "a steam"), ("a*b*c", "acb")] {
            assert!(!fits(wanted, own), "{wanted} {own}");
        }
    }

    #[test]
    fn later_rules_win_field_by_field() {
        let one = Rule {
            app: "*".into(),
            opacity: Some(90),
            float: Some(true),
            ..Rule::default()
        };
        let two = Rule {
            app: "mpv".into(),
            opacity: Some(100),
            ..Rule::default()
        };
        let found = Rule::over(&[one, two], "mpv", "");
        assert_eq!((found.opacity, found.float), (Some(100), Some(true)));
    }

    #[test]
    fn negative_places_count_from_the_other_side() {
        let screen = Area::new((1920, 0).into(), (1000, 800).into());
        let rule = Rule {
            place: Some((-20, 30)),
            ..Rule::default()
        };
        let placed = rule.placed((300, 200).into(), screen);
        assert_eq!(placed.unwrap().loc, (1920 + 680, 30).into());
    }
}
