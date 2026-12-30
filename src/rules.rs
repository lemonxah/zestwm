use crate::tree::Area;
use serde::Deserialize;
use smithay::utils::{Logical, Point, Size};
use toml_edit::{Array, Value};
use zestshell_settings_protocol::{Choice, Field, Group, Page};

pub(crate) const TABLE: &str = "window.";
pub(crate) const NEW_APP: &str = "new.window-app";
pub(crate) const NEW_TITLE: &str = "new.window-title";
const REMOVE: &str = "remove";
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

pub(crate) fn removed(id: &str) -> Option<&str> {
    id.strip_suffix(REMOVE)?.strip_suffix('.')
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
        "workspace" | "opacity" => Ok(number()?.into()),
        "size" => both('x', "960x540"),
        "place" => both(',', "20, 20"),
        _ => match text {
            "true" => Ok(true.into()),
            "false" => Ok(false.into()),
            _ => Err(format!("{text} is not true or false")),
        },
    }
}

pub(crate) fn page(rules: &[Rule]) -> Page {
    let own = rules.iter().enumerate();
    let mut groups: Vec<Group> = own.map(|(index, rule)| rule.group(index)).collect();
    let new = vec![
        Field::text(NEW_APP, "App", "", "")
            .help("The class that zwmctl clients shows, such as mpv."),
        Field::text(NEW_TITLE, "Title", "", "").help("Such as *Picture-in-Picture*."),
    ];
    groups.push(
        Group::new("Add a rule", new).note("One of both is enough. The rest is set afterwards."),
    );
    Page::new("Window rules", groups).note(
        "For new windows. * stands for any text. If several rules fit a window, the later one counts.",
    )
}

impl Rule {
    fn name(&self) -> String {
        match (self.app.as_str(), self.title.as_str()) {
            (app, "") => app.to_owned(),
            ("", title) => title.to_owned(),
            (app, title) => format!("{app}, {title}"),
        }
    }

    fn group(&self, index: usize) -> Group {
        let text = |name: &str, label: &str, own: &str| {
            Field::text(&format!("{TABLE}{index}.{name}"), label, own, "")
        };
        let answer = |name: &str, label: &str, own: Option<bool>| {
            let own = own.map_or("", |own| if own { "true" } else { "false" });
            let options = Choice::list(&[("", "As usual"), ("true", "Yes"), ("false", "No")]);
            Field::choice(&format!("{TABLE}{index}.{name}"), label, own, "", options)
        };
        let number = |own: Option<String>| own.unwrap_or_default();
        let workspace = number(self.workspace.map(|own| own.to_string()));
        let opacity = number(self.opacity.map(|own| own.to_string()));
        let size = number(self.size.map(|(width, height)| format!("{width}x{height}")));
        let place = number(self.place.map(|(x, y)| format!("{x}, {y}")));
        let fields = vec![
            text("app", "App", &self.app),
            text("title", "Title", &self.title),
            text("workspace", "Workspace", &workspace),
            answer("float", "Float", self.float),
            text("size", "Size", &size).help("Such as 960x540. The window floats."),
            text("place", "Place", &place).help(
                "Such as 20, 20 from the left and the top, or -20, -20 from the right and the bottom. The window floats.",
            ),
            answer("fullscreen", "Fullscreen", self.fullscreen),
            answer("focus", "Focus when it opens", self.focus),
            answer("aside", "Put aside when it opens", self.aside),
            answer("bar", "Title bar in stacked mode", self.bar),
            answer("blur", "Blur behind it", self.blur),
            text("opacity", "Opacity", &opacity).help("10 to 100 percent."),
            answer("tearing", "Tearing in fullscreen", self.tearing),
            Field::action(&format!("{TABLE}{index}.{REMOVE}"), "Remove this rule", "Remove"),
        ];
        Group::new(&self.name(), fields)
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
