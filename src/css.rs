mod named;
mod selectors;
mod styles;
mod syntax;
mod usual;
mod values;

pub use selectors::{Kind, Mood, Node, Tree};
pub use styles::{Animation, Case, Cast, Content, Layer, MOST_SHADOWS, Shift, Side, Style};
pub use usual::{section, usual};
pub use values::{Gradient, Size, Timing, Tint, at_stops, faded};

use crate::palette::Palette;
use selectors::Selector;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use styles::{Around, Frames, Known};
use syntax::{Line, Steps, Text};
use values::{Gradient as Slope, Variables, filled, tint, tokens};

const DEEPEST: usize = 8;
const MOST_KNOWN: usize = 4096;
const MOST_MISTAKES: usize = 12;
const SWITCHES: [&str; 3] = ["slide", "slide-vertical", "fade"];
const OWN_FRAMES: &str = "
@keyframes grow { from { opacity: 0; transform: scale(0.96) } }
@keyframes shrink { to { opacity: 0; transform: scale(0.96) } }
@keyframes fade-in { from { opacity: 0 } }
@keyframes fade-out { to { opacity: 0 } }
@keyframes spin { to { border-angle: 360deg } }
@keyframes slide {}
@keyframes slide-vertical {}
@keyframes fade {}
";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Off {
    pub shadows: bool,
    pub glow: bool,
    pub gradients: bool,
    pub blur_in_windows: bool,
    pub blur_in_panels: bool,
    pub wobble: bool,
}

impl Off {
    pub fn of_effects(self) -> Self {
        Self {
            wobble: self.wobble,
            ..Self::default()
        }
    }
}

struct Rule {
    selector: Selector,
    lines: Arc<Vec<Line>>,
    folder: Arc<Path>,
    layer: usize,
}

type Styles = HashMap<(u64, Vec<usize>), Arc<Style>>;

#[derive(Default)]
pub struct Sheet {
    rules: Vec<Rule>,
    fitting: HashMap<Kind, Vec<usize>>,
    off: Off,
    frames: Known,
    known: RefCell<Styles>,
    files: Vec<PathBuf>,
    mistakes: Vec<String>,
}

#[derive(Default)]
struct Loader {
    rules: Vec<Rule>,
    frames: Vec<(String, Steps)>,
    files: Vec<PathBuf>,
    mistakes: Vec<String>,
    is_light: bool,
}

impl Loader {
    fn read(&mut self, file: &Path, layer: usize, depth: usize) {
        self.files.push(file.to_owned());
        match std::fs::read_to_string(file) {
            Ok(text) => {
                let folder = file.parent().unwrap_or(Path::new("/"));
                let name = file.display().to_string();
                self.take(&text, &name, folder, layer, depth);
            }
            Err(error) => self.mistakes.push(format!("{}: {error}", file.display())),
        }
    }

    fn take(&mut self, text: &str, name: &str, folder: &Path, layer: usize, depth: usize) {
        let Text {
            blocks,
            frames,
            imports,
            mistakes,
        } = syntax::read(text, &name.into(), self.is_light);
        for (file, origin) in imports {
            if depth >= DEEPEST {
                self.mistakes
                    .push(format!("{origin}: this file imports itself"));
                continue;
            }
            let file = match file.strip_prefix("~/") {
                Some(rest) => {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest)
                }
                None => folder.join(file),
            };
            if file.is_file() {
                self.read(&file, layer, depth + 1);
            } else {
                self.files.push(file.clone());
                let file = file.display();
                self.mistakes.push(format!("{origin}: {file} is not there"));
            }
        }
        self.mistakes.extend(mistakes);
        self.frames.extend(frames);
        let folder: Arc<Path> = folder.into();
        for block in blocks {
            let lines = Arc::new(block.lines);
            self.rules
                .extend(block.selectors.into_iter().map(|selector| Rule {
                    selector,
                    lines: lines.clone(),
                    folder: folder.clone(),
                    layer,
                }));
        }
    }
}

impl Sheet {
    #[cfg(test)]
    pub fn new(usual: &str, files: &[PathBuf], is_light: bool, off: Off) -> Self {
        Self::layered(usual, files, &[], is_light, off)
    }

    pub fn layered(
        usual: &str,
        files: &[PathBuf],
        sections: &[String],
        is_light: bool,
        off: Off,
    ) -> Self {
        let mut loader = Loader {
            is_light,
            ..Loader::default()
        };
        loader.take(OWN_FRAMES, "zestwm", Path::new("/"), 0, 0);
        loader.take(usual, "settings", Path::new("/"), 0, 0);
        for (at, file) in files.iter().enumerate() {
            loader.read(file, at + 1, 0);
        }
        for (at, text) in sections.iter().enumerate() {
            let layer = files.len() + at + 1;
            loader.take(text, "title bars", Path::new("/"), layer, 0);
        }
        let Loader {
            mut rules,
            frames,
            files,
            mistakes,
            ..
        } = loader;
        rules.sort_by_key(|rule| (rule.layer, rule.selector.weight()));
        let fitting = |kind: Kind| {
            let all = rules.iter().enumerate();
            let own = all.filter(|(_, rule)| {
                let known = rule.selector.subject();
                known.is_none_or(|known| known == kind)
            });
            own.map(|(at, _)| at).collect()
        };
        let mut own = Self {
            fitting: Kind::ALL
                .iter()
                .map(|(kind, _)| (*kind, fitting(*kind)))
                .collect(),
            rules,
            off,
            files,
            mistakes,
            ..Self::default()
        };
        let variables = own.desktop().variables.clone();
        for (name, steps) in frames {
            let steps: Result<Vec<_>, String> = steps
                .iter()
                .map(|(at, lines)| {
                    let own = |line: &Line| {
                        let text = filled(&line.value, &variables);
                        let text = text.map_err(|error| format!("{}: {error}", line.origin))?;
                        Ok((line.name.clone(), text))
                    };
                    Ok((*at, lines.iter().map(own).collect::<Result<_, String>>()?))
                })
                .collect();
            match steps.and_then(|steps| Frames::read(&steps)) {
                Ok(frames) => {
                    own.frames.insert(name, Arc::new(frames));
                }
                Err(error) => own.mistakes.push(format!("@keyframes {name}: {error}")),
            }
        }
        own.known.borrow_mut().clear();
        own.check(&variables);
        own
    }

    fn check(&mut self, variables: &Variables) {
        let mut all = Variables::new();
        for line in self.rules.iter().flat_map(|rule| rule.lines.iter()) {
            if line.name.starts_with("--") {
                all.insert(line.name.clone(), line.value.clone());
            }
        }
        all.extend(variables.clone());
        let mut mistakes = Vec::new();
        for rule in &self.rules {
            let around = self.around(rule);
            for line in rule.lines.iter() {
                if line.name.starts_with("--") {
                    continue;
                }
                let kind = rule.selector.subject();
                let mut own = Style::default();
                let result = styles::check(&line.name, kind).and_then(|()| {
                    let text = filled(&line.value, &all)?;
                    own.set(&line.name, &text, &Style::default(), &around)
                        .map_err(|error| format!("{}: {error}", line.name))?;
                    let is_switch = |own: &Animation| SWITCHES.contains(&own.name.as_str());
                    if kind == Some(Kind::Workspace) && !own.animations.iter().all(is_switch) {
                        return Err(format!("workspaces have {}", SWITCHES.join(", ")));
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    let mistake = format!("{}: {error}", line.origin);
                    if !mistakes.contains(&mistake) {
                        mistakes.push(mistake);
                    }
                }
            }
        }
        self.mistakes.extend(mistakes);
    }

    fn around<'a>(&'a self, rule: &'a Rule) -> Around<'a> {
        Around {
            folder: &rule.folder,
            frames: &self.frames,
            is_firm: rule.layer > 0,
        }
    }

    pub fn problem(&self) -> Option<String> {
        let (all, most) = (&self.mistakes, MOST_MISTAKES);
        let mut told = all.iter().take(most).cloned().collect::<Vec<_>>();
        if all.len() > most {
            told.push(format!("and {} more", all.len() - most));
        }
        (!told.is_empty()).then(|| told.join("\n"))
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn sets(&self, name: &str) -> bool {
        let own = self.rules.iter().filter(|rule| rule.layer > 0);
        let mut lines = own.flat_map(|rule| rule.lines.iter());
        lines.any(|line| line.name == name && line.value.trim() != "none")
    }

    pub fn desktop(&self) -> Arc<Style> {
        let mut tree = Tree::default();
        let at = tree.add(Node::new(Kind::Desktop), None);
        self.style(&tree, at, &Arc::default())
    }

    pub fn palette(&self, usual: &Palette) -> Palette {
        let style = self.desktop();
        let mut own = usual.clone();
        own.follow(|name| {
            let text = style.variables.get(&format!("--{name}"))?;
            let all = tokens(&filled(text, &style.variables).ok()?).ok()?;
            let [token] = all.as_slice() else {
                return None;
            };
            let [red, green, blue, _] = tint(token, style.colour).ok()?;
            Some([red, green, blue])
        });
        own
    }

    pub fn style(&self, tree: &Tree, at: usize, parent: &Arc<Style>) -> Arc<Style> {
        let kind = tree.node(at).kind;
        let rules = self.fitting.get(&kind).into_iter().flatten().copied();
        let found: Vec<usize> = rules
            .filter(|own| tree.fits(&self.rules[*own].selector, at))
            .collect();
        let key = (parent.serial, found);
        if let Some(known) = self.known.borrow().get(&key) {
            return known.clone();
        }
        let mut own = self.computed(&key.1, parent);
        self.off.apply(kind, &mut own);
        let own = own.fresh();
        let mut known = self.known.borrow_mut();
        if known.len() >= MOST_KNOWN {
            known.clear();
        }
        known.insert(key, own.clone());
        own
    }

    pub fn styles(&self, tree: &Tree, at: usize) -> Arc<Style> {
        let start = Arc::new(Style::default());
        tree.path(at)
            .into_iter()
            .fold(start, |parent, at| self.style(tree, at, &parent))
    }

    fn computed(&self, found: &[usize], parent: &Style) -> Style {
        let mut own = Style::below(parent);
        let lines = |is_important: bool| {
            found.iter().flat_map(move |at| {
                let rule = &self.rules[*at];
                let lines = rule.lines.iter();
                lines
                    .filter(move |line| line.is_important == is_important)
                    .map(move |line| (rule, line))
            })
        };
        let all: Vec<_> = lines(false).chain(lines(true)).collect();
        let is_variable = |line: &Line| line.name.starts_with("--");
        let mut variables = all.iter().filter(|(_, line)| is_variable(line)).peekable();
        if variables.peek().is_some() {
            let mut whole = Variables::clone(&own.variables);
            let own_lines = variables.map(|(_, line)| (line.name.clone(), line.value.clone()));
            whole.extend(own_lines);
            own.variables = Arc::new(whole);
        }
        for (rule, line) in all.iter().filter(|(_, line)| !is_variable(line)) {
            if let Ok(text) = filled(&line.value, &own.variables) {
                let _ = own.set(&line.name, &text, parent, &self.around(rule));
            }
        }
        own
    }
}

impl Off {
    fn apply(self, kind: Kind, own: &mut Style) {
        if self.shadows && kind == Kind::Window {
            own.shadows.clear();
        }
        if self.glow {
            own.glow.clear();
        }
        if self.gradients
            && let Some(Slope { stops, .. }) = own.ring.take()
            && let Some((colour, _)) = stops.first()
        {
            own.border.iter_mut().for_each(|side| side.colour = *colour);
        }
        let is_clear = if kind == Kind::Panel {
            self.blur_in_panels
        } else {
            self.blur_in_windows
        };
        if is_clear {
            own.blur = None;
        }
        own.wobbles &= !self.wobble;
    }
}

pub fn file_beside(folder: &Path) -> PathBuf {
    folder.join("style.css")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::pictures::Pictures;
    use crate::style::Bars;

    fn sheet(own: &str) -> Sheet {
        let name = format!("zestwm-css-{}-{}", std::process::id(), own.len());
        let file = std::env::temp_dir().join(name).with_extension("css");
        std::fs::write(&file, own).unwrap();
        let palette = Palette::default();
        let (config, bars) = (Config::default(), Bars::default());
        let text = usual(&config, &bars, &palette, &Pictures::new());
        let sheet = Sheet::new(&text, std::slice::from_ref(&file), false, Off::default());
        std::fs::remove_file(file).unwrap();
        sheet
    }

    fn window(tree: &mut Tree, app: &str, has_focus: bool) -> usize {
        let desktop = tree.add(Node::new(Kind::Desktop), None);
        let monitor = tree.add(
            Node::new(Kind::Monitor).attribute("name", "DP-1"),
            Some(desktop),
        );
        let space = Node::new(Kind::Workspace).attribute("number", "2");
        let space = tree.add(space, Some(monitor));
        let window = Node::new(Kind::Window).attribute("app", app);
        tree.add(window.mood(Mood::Focus, has_focus), Some(space))
    }

    fn of(sheet: &Sheet, app: &str, has_focus: bool) -> Arc<Style> {
        let mut tree = Tree::default();
        let at = window(&mut tree, app, has_focus);
        sheet.styles(&tree, at)
    }

    #[test]
    fn the_settings_are_a_stylesheet_without_mistakes() {
        for (name, bars) in crate::style::own_bars() {
            let config = Config::read("[glow]\nenabled = true\n[gradient]\nenabled = true\n");
            let text = usual(
                &config.unwrap(),
                &bars,
                &Palette::default(),
                &Pictures::new(),
            );
            let sheet = Sheet::new(&text, &[], false, Off::default());
            assert_eq!(sheet.problem(), None, "{name}\n{text}");
            let own = of(&sheet, "a", true);
            assert_eq!(own.border[0].width, 2.0);
            assert_eq!(own.corners, [Size::Px(12.0); 4]);
            assert_eq!((own.shadows.len(), own.glow.len()), (1, 1));
            assert_eq!(own.glow[0].colour, [0, 217, 251, 33]);
            assert_eq!(own.shadows[0].colour, [0, 0, 0, 186]);
            assert_eq!(own.ring.as_ref().unwrap().stops.len(), 3);
            assert!(own.ring.as_ref().unwrap().radians() - 45_f64.to_radians() < 1e-9);
            assert!(of(&sheet, "a", false).glow.is_empty());
        }
    }

    #[test]
    fn own_rules_come_after_the_settings() {
        let own = sheet(
            "window { border-width: 5px }\n\
             window:focus { border-color: red; }\n\
             window[app=mpv] { border-radius: 0; &:focus { opacity: 50% } }\n\
             workspace[number=\"2\"] { gap: 30px; padding: 1px 2px }\n",
        );
        assert_eq!(own.problem(), None);
        let (one, other) = (of(&own, "a", true), of(&own, "mpv", true));
        assert_eq!(one.border[0].width, 5.0);
        assert_eq!(one.border[0].colour, [255, 0, 0, 255]);
        assert_eq!((one.opacity, other.opacity), (1.0, 0.5));
        assert_eq!(other.corners, [Size::Px(0.0); 4]);
        assert!(one == of(&own, "a", true), "known styles are used again");
        let mut tree = Tree::default();
        let at = window(&mut tree, "a", false);
        let space = own.styles(&tree, tree.path(at)[2]);
        assert_eq!((space.gap, space.padding), (30.0, [1.0, 2.0, 1.0, 2.0]));
    }

    #[test]
    fn variables_change_the_settings_too() {
        let own = sheet(":root { --accent: #ff0000 }\nwindow[app=b] { --accent: lime }\n");
        assert_eq!(of(&own, "a", true).border[0].colour, [255, 0, 0, 255]);
        assert_eq!(of(&own, "b", true).border[0].colour, [0, 255, 0, 255]);
        let palette = own.palette(&Palette::default());
        assert_eq!(palette.dyed("accent"), "#ff0000");
        assert_eq!(palette.dyed("text"), "#e6f1f3");
    }

    #[test]
    fn mistakes_have_a_place_and_the_rest_is_used() {
        let own = sheet(
            "window { colr: red; border-radius: 4em; border-width: 7px }\n\
             titlebar { gap: 3px }\nwindw { opacity: 1 }\n\
             window { border-color: var(--nothing) }\n\
             workspace { animation: grow 1s }\n",
        );
        let problem = own.problem().unwrap();
        for word in [
            ".css:1: colr is not known. Is it color?",
            ".css:1: border-radius: 4em is not in px or %",
            ".css:2: gap does nothing on titlebar",
            ".css:3: windw is not known",
            ".css:4: --nothing is not set",
            ".css:5: workspaces have slide",
        ] {
            assert!(problem.contains(word), "{word}\n{problem}");
        }
        assert_eq!(of(&own, "a", false).border[0].width, 7.0);
    }

    #[test]
    fn the_stylesheets_in_the_readme_have_no_mistakes() {
        let all = include_str!("../README.md").split("```css\n").skip(1);
        let all: Vec<&str> = all
            .filter_map(|part| Some(part.split_once("```")?.0))
            .collect();
        assert!(all.len() > 1);
        assert_eq!(sheet(&all.concat()).problem(), None);
    }

    #[test]
    fn effects_can_be_switched_off_for_every_sheet() {
        let text = "window { box-shadow: 0 0 9px red; glow: 0 0 9px red; \
                    border: 2px solid linear-gradient(red, blue); backdrop-filter: blur(9px) }";
        let off = Off {
            shadows: true,
            glow: true,
            gradients: true,
            blur_in_windows: true,
            ..Off::default()
        };
        let own = of(&Sheet::new(text, &[], false, off), "a", true);
        assert!(own.shadows.is_empty() && own.glow.is_empty() && own.ring.is_none());
        assert!(own.blur.is_none());
        assert_eq!(own.border[0].colour, [255, 0, 0, 255]);
        let own = of(&Sheet::new(text, &[], false, Off::default()), "a", true);
        assert!(own.ring.is_some() && own.blur.is_some() && own.glow.len() == 1);
    }

    #[test]
    fn frames_are_read_and_played() {
        let own = sheet(
            "@keyframes drop { from { opacity: 0; transform: translate(0, -40px) scale(0.5) } \
             50% { opacity: 1 } }\nwindow:opening { animation: drop 1s linear }\n\
             window:focus { animation: spin 4s linear infinite }\n",
        );
        assert_eq!(own.problem(), None);
        let mut tree = Tree::default();
        let at = window(&mut tree, "a", false);
        tree.node_mut(at).moods.push(Mood::Opening);
        let style = own.styles(&tree, at);
        let drop = style.once().unwrap();
        let shift = drop.at(0.25);
        assert_eq!(
            (shift.opacity, shift.by, shift.scale),
            (0.5, [0.0, -30.0], [0.625; 2])
        );
        assert_eq!(drop.at(0.75).opacity, 1.0);
        assert_eq!(drop.at(1.0), Shift::NONE);
        let turning = of(&own, "a", true);
        assert_eq!(
            turning.endless(std::time::Duration::from_secs(5)).turn,
            90.0
        );
    }
}
