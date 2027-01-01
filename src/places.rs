use crate::aside::HIDDEN;
use crate::collapse::Renumbered;
use crate::control::names;
use crate::layouts::Tiles;
use crate::monitors::keep_inside;
use crate::programs::{Entries, Launch, line_of, name_of, names_in_line};
use crate::shutdown::{Program, Started};
use crate::state::State;
use crate::text;
use crate::tree::{Area, Tree};
use crate::watch::Left;
use crate::windows::{Mode, Pane};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smithay::desktop::Window;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const WAITED_FOR: Duration = Duration::from_secs(120);
const QUIET_FOR: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Place {
    pub class: String,
    pub title: String,
    pub launch: Option<usize>,
    pub by_startup: Option<String>,
    pub space: u32,
    pub floats: bool,
    pub is_fullscreen: bool,
    pub is_large: bool,
    pub tiles_again: bool,
    pub floating: (i32, i32, i32, i32),
    pub base: (i32, i32),
    pub aside: Option<u64>,
    pub came_from: u32,
    pub spot: usize,
    pub tab: usize,
    pub recent: usize,
    pub is_focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct SavedSpace {
    number: u32,
    home: String,
    tiles: Tiles<usize>,
    #[serde(skip_serializing)]
    tree: Option<Tree<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    pub(crate) socket: String,
    pub(crate) x11: Option<u32>,
    pointer: (f64, f64),
    screens: Vec<(String, u32)>,
    spaces: Vec<SavedSpace>,
    places: Vec<Place>,
    launches: Vec<Launch>,
    replaced: Vec<String>,
    pub(crate) left: Vec<Left>,
}

type Launched = Arc<Mutex<Vec<Option<Program>>>>;

pub(crate) struct Returning {
    pub arrangement: Arrangement,
    launched: Launched,
    filled: Vec<Option<Window>>,
    filled_at: Vec<Option<Instant>>,
}

pub(crate) struct Again {
    commands: Vec<Option<Command>>,
    launched: Launched,
}

impl Place {
    pub fn floating(&self) -> Area {
        let (x, y, width, height) = self.floating;
        Area::new((x, y).into(), (width, height).into())
    }

    fn returns(&self) -> bool {
        self.launch.is_some() || self.by_startup.is_some()
    }

    fn is_for(&self, class: &str) -> bool {
        !class.is_empty() && self.class.eq_ignore_ascii_case(class)
    }
}

fn choose_focus(places: &mut [Place]) {
    let mut focused = places.iter().filter(|place| place.is_focused);
    let Some(space) = focused
        .find(|place| !place.returns())
        .map(|place| place.space)
    else {
        return;
    };
    let shown = places
        .iter()
        .enumerate()
        .filter(|(at, place)| place.returns() && place.space == space && place.spot == *at);
    let newest = shown.min_by_key(|(_, place)| place.recent);
    if let Some((newest, _)) = newest {
        for (at, place) in places.iter_mut().enumerate() {
            place.is_focused = at == newest;
        }
    }
}

impl Returning {
    fn find(&self, class: &str, title: &str, line: &[u32]) -> Option<usize> {
        let launched = self.launched.lock().unwrap_or_else(PoisonError::into_inner);
        let program = |place: &Place| launched.get(place.launch?)?.as_ref();
        let is_own =
            |place: &Place| program(place).is_some_and(|program| line.contains(&program.id()));
        let is_left = |at: usize, place: &Place| {
            let has_ended = || program(place).is_some_and(|program| !program.is_running());
            place.launch.is_none() || (self.filled_at[at].is_none() && has_ended())
        };
        let places = self.arrangement.places.iter().enumerate();
        places
            .filter(|(at, place)| self.filled[*at].is_none() && place.is_for(class))
            .filter(|(at, place)| is_own(place) || is_left(*at, place))
            .min_by_key(|(at, place)| (!is_own(place), place.title != title, *at))
            .map(|(at, _)| at)
    }

    pub(crate) fn awaited_spaces(&self) -> impl Iterator<Item = u32> {
        let places = self.arrangement.places.iter().zip(&self.filled_at);
        places
            .filter(|(place, filled_at)| filled_at.is_none() && place.returns())
            .map(|(place, _)| match place.space {
                HIDDEN => place.came_from,
                space => space,
            })
    }

    pub(crate) fn renumber(&mut self, numbers: &Renumbered) {
        let Arrangement { spaces, places, .. } = &mut self.arrangement;
        spaces.retain(|space| !numbers.is_gone(space.number));
        for space in spaces {
            space.number = numbers.now(space.number);
        }
        for place in places {
            if numbers.is_gone(place.space) || numbers.is_gone(place.came_from) {
                place.class.clear();
            }
            place.space = numbers.now(place.space);
            place.came_from = numbers.now(place.came_from);
        }
    }

    fn at(&self, window: &Window) -> Option<(usize, &Place)> {
        let mut filled = self.filled.iter();
        let at = filled.position(|filled| filled.as_ref() == Some(window))?;
        Some((at, &self.arrangement.places[at]))
    }
}

impl Again {
    pub fn run(self, started: &Started) {
        for (at, command) in self.commands.into_iter().enumerate() {
            let program = command.and_then(|command| started.run(command));
            let mut launched = self.launched.lock().unwrap_or_else(PoisonError::into_inner);
            launched[at] = program.and_then(Program::of);
        }
    }
}

impl Arrangement {
    pub(crate) fn without_windows(self) -> Self {
        Self {
            places: Vec::new(),
            launches: Vec::new(),
            replaced: Vec::new(),
            ..self
        }
    }
}

impl State {
    pub fn arrangement(&self) -> Arrangement {
        self.arrangement_from(&Entries::read())
    }

    pub(crate) fn arrangement_from(&self, entries: &Entries) -> Arrangement {
        let mut panes: Vec<&Pane> = self.panes.iter().collect();
        panes.sort_by_key(|pane| pane.id);
        let number_of = |window: &Window| panes.iter().position(|pane| pane.window == *window);
        let startup: Vec<(&String, Vec<String>)> = self
            .config
            .startup
            .iter()
            .map(|(name, line)| (name, names_in_line(line)))
            .collect();
        let started_by = |command: &[String]| {
            let name = name_of(command)?;
            let mut lines = startup.iter();
            lines
                .find(|(_, names)| names.contains(&name))
                .map(|(line, _)| (*line).clone())
        };
        let mut launches = Vec::new();
        let mut replaced = Vec::new();
        let mut known: HashMap<u32, Option<usize>> = HashMap::new();
        let mut add = |launch: Launch| {
            launches.push(launch);
            launches.len() - 1
        };
        let mut places = Vec::new();
        for (at, pane) in panes.iter().enumerate() {
            let (title, class) = names(&pane.window);
            let id = self.program_of(&pane.window);
            let told = id.and_then(|id| self.told_commands.get(&id));
            let usual = entries.command_for(&class);
            let by_startup = usual.filter(|_| told.is_none()).and_then(started_by);
            let mut start = || {
                if let Some((_, command)) = told {
                    replaced.extend(started_by(&command.command));
                    return Some(add(command.clone()));
                }
                let usual = usual.filter(|_| by_startup.is_none())?;
                Some(add(Launch::of(id, usual)))
            };
            let launch = match id {
                Some(id) => *known.entry(id).or_insert_with(start),
                None => start(),
            };
            let shown = self.shown_tab_of(pane).unwrap_or(pane);
            let mut tabs = self.tabs_of(pane).iter();
            let mut newer = self.recent.iter().rev();
            let (floating, base) = (pane.floating(), pane.stand().base);
            places.push(Place {
                class,
                title,
                launch,
                by_startup,
                space: shown.space,
                floats: pane.mode == Mode::Floating,
                is_fullscreen: pane.is_fullscreen,
                is_large: pane.is_large,
                tiles_again: pane.tiles_again,
                floating: (
                    floating.loc.x,
                    floating.loc.y,
                    floating.size.w,
                    floating.size.h,
                ),
                base: (base.x, base.y),
                aside: pane.aside,
                came_from: pane.came_from,
                spot: number_of(&shown.window).unwrap_or(at),
                tab: tabs.position(|tab| tab.window == pane.window).unwrap_or(0),
                recent: newer
                    .position(|window| *window == pane.window)
                    .unwrap_or(usize::MAX),
                is_focused: self.focused() == Some(&pane.window),
            });
        }
        choose_focus(&mut places);
        let spaces = self.spaces.iter().map(|space| SavedSpace {
            number: space.number,
            home: space.home.to_string(),
            tiles: space.tiles.mapped(number_of),
            tree: None,
        });
        let screens = self.monitors.iter();
        let socket = self.socket.as_ref();
        Arrangement {
            socket: socket.map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            x11: self.x11_display,
            pointer: (self.pointer_at.x, self.pointer_at.y),
            screens: screens
                .map(|monitor| (monitor.name.to_string(), monitor.space))
                .collect(),
            spaces: spaces.collect(),
            places,
            launches,
            replaced,
            left: Vec::new(),
        }
    }

    pub(crate) fn told_of_returns(&self) -> Value {
        let arrangement = self.arrangement();
        let command = |place: &Place| match (&place.by_startup, place.launch) {
            (Some(name), _) => self.config.startup.get(name).cloned(),
            (None, Some(at)) => Some(arrangement.launches[at].command.join(" ")),
            (None, None) => None,
        };
        let told = arrangement.places.iter().map(|place| {
            let command = command(place);
            json!({
                "class": place.class,
                "title": place.title,
                "returns": command.is_some(),
                "command": command,
            })
        });
        told.collect()
    }

    pub fn take_up(&mut self, mut arrangement: Arrangement) -> Result<(), String> {
        for space in &mut arrangement.spaces {
            if let Some(tree) = space.tree.take() {
                space.tiles.tree = tree;
            }
        }
        for (screen, number) in &arrangement.screens {
            let Some(name) = self.monitor_named(screen).map(|own| own.name.clone()) else {
                continue;
            };
            self.make_space(*number, &name);
            if let Some(monitor) = self.monitor_mut(screen) {
                monitor.space = *number;
                monitor.switch = None;
            }
        }
        for space in &arrangement.spaces {
            let home = self.monitor_named(&space.home).map(|own| own.name.clone());
            if let Some(home) = home.filter(|_| self.space(space.number).is_none()) {
                self.make_space(space.number, &home);
            }
            if let Some(own) = self.space_mut(space.number) {
                own.tiles.takes_shape_of(&space.tiles);
            }
        }
        self.choose_spaces();
        self.arrange();
        let areas = self.areas();
        self.warp(keep_inside(&areas, arrangement.pointer.into()));
        let asides = arrangement.places.iter().filter_map(|place| place.aside);
        self.asides = asides.max().unwrap_or(0).max(self.asides);
        let (places, launches) = (arrangement.places.len(), arrangement.launches.len());
        self.returning = Some(Returning {
            arrangement,
            launched: Arc::new(Mutex::new((0..launches).map(|_| None).collect())),
            filled: vec![None; places],
            filled_at: vec![None; places],
        });
        self.handle
            .insert_source(Timer::from_duration(WAITED_FOR), |_, (), state| {
                state.returning = None;
                state.arrange();
                TimeoutAction::Drop
            })
            .map(drop)
            .map_err(text)
    }

    pub(crate) fn left_by_a_crash(&self) -> Vec<Left> {
        let before = self.returning.as_ref().filter(|_| self.follows_a_crash());
        before.map_or_else(Vec::new, |before| before.arrangement.left.clone())
    }

    pub(crate) fn again(&self) -> Option<Again> {
        let returning = self.returning.as_ref()?;
        let launches = returning.arrangement.launches.iter();
        let commands = launches.map(|launch| {
            let mut command = self.command(&launch.command)?;
            if let Some(folder) = launch.folder.as_ref().filter(|folder| folder.is_dir()) {
                command.current_dir(folder);
            }
            Some(command)
        });
        Some(Again {
            commands: commands.collect(),
            launched: returning.launched.clone(),
        })
    }

    pub(crate) fn is_replaced(&self, startup: &str) -> bool {
        self.returning.as_ref().is_some_and(|returning| {
            let mut replaced = returning.arrangement.replaced.iter();
            replaced.any(|name| name == startup)
        })
    }

    pub(crate) fn place_for(&self, window: &Window) -> Option<(usize, Place)> {
        let returning = self.returning.as_ref()?;
        if self.parent_of(window).is_some() {
            return None;
        }
        let (title, class) = names(window);
        let line = self.program_of(window).map(line_of).unwrap_or_default();
        let at = returning.find(&class, &title, &line)?;
        Some((at, returning.arrangement.places[at].clone()))
    }

    pub(crate) fn fill_place(&mut self, at: usize, window: &Window) {
        let id = self.program_of(window);
        let Some(returning) = &mut self.returning else {
            return;
        };
        returning.filled[at] = Some(window.clone());
        returning.filled_at[at] = Some(Instant::now());
        let Arrangement {
            places, launches, ..
        } = &returning.arrangement;
        let launch = places[at].launch.and_then(|at| launches.get(at));
        if let (Some(id), Some(launch)) = (id, launch.filter(|launch| launch.is_told))
            && let Some(program) = Program::of(id)
        {
            let told = self.told_commands.entry(id);
            told.or_insert_with(|| (program, launch.clone()));
        }
    }

    pub(crate) fn free_place(&mut self, window: &Window) {
        if let Some(returning) = &mut self.returning {
            for filled in &mut returning.filled {
                filled.take_if(|filled| filled == window);
            }
        }
    }

    fn shown_at_spot(&self, spot: usize) -> Option<&Pane> {
        let returning = self.returning.as_ref()?;
        let places = returning.arrangement.places.iter();
        let filled = places.zip(&returning.filled);
        let own = filled.filter(|(place, _)| place.spot == spot);
        own.filter_map(|(_, window)| self.pane(window.as_ref()?))
            .find(|pane| !pane.is_hidden())
    }

    pub(crate) fn tab_beside(&self, place: &Place) -> Option<Window> {
        self.shown_at_spot(place.spot)
            .map(|pane| pane.window.clone())
    }

    pub(crate) fn return_to_tree(&mut self, window: &Window, place: &Place) -> bool {
        let number = place.space;
        let Some(saved) = self.returning.as_ref().and_then(|returning| {
            let mut spaces = returning.arrangement.spaces.iter();
            spaces.find(|space| space.number == number)
        }) else {
            return false;
        };
        let wanted = saved.tiles.mapped(|spot| {
            if *spot == place.spot {
                return Some(window.clone());
            }
            let pane = self.shown_at_spot(*spot)?;
            (pane.is_in_tree() && pane.space == number).then(|| pane.window.clone())
        });
        self.space_mut(number)
            .is_some_and(|space| space.tiles.graft(window, &wanted))
    }

    pub(crate) fn takes_focus_again(&self, place: &Place, pane: &Pane) -> bool {
        let Some(returning) = &self.returning else {
            return false;
        };
        let focused = self.focused();
        let is_untouched = focused.is_none_or(|window| returning.at(window).is_some());
        let is_here = pane.space == self.active_monitor().space;
        is_untouched
            && self.is_shown(pane.space)
            && !self.is_covered(pane)
            && (place.is_focused || (focused.is_none() && is_here))
    }

    pub(crate) fn is_just_back(&self, window: &Window) -> bool {
        let returning = self.returning.as_ref();
        returning.is_some_and(|returning| {
            let own = returning.at(window).filter(|(_, own)| !own.is_focused);
            own.and_then(|(at, _)| returning.filled_at[at])
                .is_some_and(|since| since.elapsed() < QUIET_FOR)
        })
    }

    pub(crate) fn put_in_order(&mut self, window: &Window, place: &Place) {
        let Some(returning) = &self.returning else {
            return;
        };
        let is_newer = |other: &Window| {
            let other = returning.at(other);
            other.is_none_or(|(_, other)| other.recent < place.recent)
        };
        self.recent.retain(|known| known != window);
        let at = self.recent.iter().position(is_newer);
        let end = self.recent.len();
        self.recent.insert(at.unwrap_or(end), window.clone());
        if let Some(own) = self.panes.iter().position(|pane| pane.window == *window) {
            let pane = self.panes.remove(own);
            let at = self.panes.iter().position(|pane| is_newer(&pane.window));
            self.panes.insert(at.unwrap_or(self.panes.len()), pane);
        }
    }

    pub(crate) fn return_to_tabs(&mut self, window: &Window, beside: &Window, place: &Place) {
        self.tabs.join(beside, window);
        if let Some(returning) = &self.returning {
            self.tabs.sort_with(window, |tab| {
                returning.at(tab).map_or(usize::MAX, |(_, place)| place.tab)
            });
        }
        let is_shown = self
            .returning
            .as_ref()
            .and_then(|returning| returning.at(window))
            .is_some_and(|(at, _)| at == place.spot);
        if is_shown {
            self.turn_to_tab(window);
        }
        let takes_focus = place.is_focused
            && self
                .pane(window)
                .is_some_and(|pane| self.takes_focus_again(place, pane));
        if takes_focus {
            self.focus(Some(window.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_window_that_returns_gets_the_focus() {
        let place = |spot: usize, recent: usize, launch: Option<usize>, space: u32| Place {
            spot,
            recent,
            launch,
            space,
            is_focused: recent == 0,
            ..Place::default()
        };
        let focused = |mut places: Vec<Place>| {
            choose_focus(&mut places);
            places.iter().position(|place| place.is_focused)
        };
        let all = vec![
            place(0, 3, Some(0), 1),
            place(1, 2, Some(1), 1),
            place(2, 1, Some(2), 4),
            place(1, 1, Some(2), 1),
            place(4, 0, None, 1),
        ];
        assert_eq!(focused(all.clone()), Some(1));
        let mut same = all.clone();
        same[4].launch = Some(3);
        assert_eq!(focused(same), Some(4));
        let nothing = all.into_iter().map(|mut place| {
            place.launch = None;
            place
        });
        assert_eq!(focused(nothing.collect()), Some(4));
    }
}
