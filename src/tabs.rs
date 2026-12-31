use crate::aside::HIDDEN;
use crate::css::{Size as Length, Style};
use crate::layouts::Way;
use crate::state::State;
use crate::tree::Area;
use crate::windows::{Mode, Pane};
use smithay::backend::renderer::element::Id;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Size};
use std::sync::Arc;

const MARK: (f64, f64) = (24.0, 4.0);
const REACH: f64 = 5.0;

pub(crate) struct Tab {
    pub window: Window,
    pub mark: Id,
}

#[derive(Default)]
pub(crate) struct Tabs(Vec<Vec<Tab>>);

pub(crate) type Mark = Rectangle<f64, Logical>;

impl Tab {
    fn new(window: &Window) -> Self {
        Self {
            window: window.clone(),
            mark: Id::new(),
        }
    }
}

impl Tabs {
    pub fn of(&self, window: &Window) -> Option<&Vec<Tab>> {
        let mut groups = self.0.iter();
        groups.find(|group| group.iter().any(|tab| tab.window == *window))
    }

    fn beside(&self, window: &Window) -> Option<&Window> {
        let group = self.of(window)?;
        let at = group.iter().position(|tab| tab.window == *window)?;
        let next = &group[(at + 1) % group.len()].window;
        Some(next).filter(|next| *next != window)
    }

    pub fn join(&mut self, target: &Window, window: &Window) {
        let mut groups = self.0.iter_mut();
        match groups.find(|group| group.iter().any(|tab| tab.window == *target)) {
            Some(group) => group.push(Tab::new(window)),
            None => self.0.push(vec![Tab::new(target), Tab::new(window)]),
        }
    }

    pub fn sort_with(&mut self, window: &Window, order: impl Fn(&Window) -> usize) {
        let mut groups = self.0.iter_mut();
        if let Some(group) = groups.find(|group| group.iter().any(|tab| tab.window == *window)) {
            group.sort_by_key(|tab| order(&tab.window));
        }
    }

    pub fn leave(&mut self, window: &Window) {
        for group in &mut self.0 {
            group.retain(|tab| tab.window != *window);
        }
        self.0.retain(|group| group.len() > 1);
    }
}

fn size_of(style: &Style) -> (f64, f64) {
    let length = |own: Option<Length>, usual: f64| own.map_or(usual, |own| own.of(usual));
    (length(style.width, MARK.0), length(style.height, MARK.1))
}

pub(crate) fn marks_above(place: Mark, styles: &[Arc<Style>], highest: f64) -> Vec<Mark> {
    let wide = |style: &Arc<Style>| size_of(style).0 + style.margin[1] + style.margin[3];
    let whole: f64 = styles.iter().map(wide).sum();
    let mut x = place.loc.x + (place.size.w - whole) / 2.0;
    let mark = |style: &Arc<Style>| {
        let ((width, height), [_, right, bottom, left]) = (size_of(style), style.margin);
        let top = (place.loc.y - height - bottom).max(highest + 2.0);
        let own = Mark::new((x + left, top).into(), (width, height).into());
        x += left + width + right;
        own
    };
    styles.iter().map(mark).collect()
}

impl State {
    pub(crate) fn tabs_of(&self, pane: &Pane) -> &[Tab] {
        self.tabs.of(&pane.window).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn shown_tab_of(&self, pane: &Pane) -> Option<&Pane> {
        let mut group = self.tabs_of(pane).iter();
        group.find_map(|tab| self.pane(&tab.window).filter(|pane| !pane.is_hidden()))
    }

    pub(crate) fn space_to_list(&self, pane: &Pane) -> u32 {
        if pane.is_aside() {
            pane.came_from
        } else {
            self.shown_tab_of(pane).unwrap_or(pane).space
        }
    }

    pub(crate) fn turn_to_tab(&mut self, window: &Window) {
        let Some(hidden) = self.pane(window).filter(|pane| pane.is_hidden()) else {
            return;
        };
        let Some(shown) = self.shown_tab_of(hidden) else {
            return;
        };
        let (before, space, place) = (shown.window.clone(), shown.space, shown.stand());
        let had_focus = self.focused() == Some(&before);
        if let Some(space) = self.space_mut(space) {
            space.tiles.replace(&before, window);
        }
        if let Some(pane) = self.pane_mut(&before) {
            pane.space = HIDDEN;
            pane.is_fullscreen = false;
        }
        if let Some(pane) = self.pane_mut(window) {
            pane.space = space;
            pane.takes(place);
        }
        self.show_on_output(window);
        self.arrange();
        if had_focus {
            self.focus(Some(window.clone()));
        }
    }

    pub(crate) fn next_tab_after(&self, window: &Window) -> Option<Window> {
        let pane = self.pane(window).filter(|pane| !pane.is_hidden())?;
        self.tabs.beside(&pane.window).cloned()
    }

    pub(crate) fn rows_of(&self, pane: &Pane) -> Vec<Window> {
        let own = |window: &Window| match self.tabs.of(window) {
            Some(group) => group.iter().map(|tab| tab.window.clone()).collect(),
            None => vec![window.clone()],
        };
        let space = self.space(pane.space);
        let space = space.filter(|space| pane.is_tiled() && space.tiles.way == Way::Tabbed);
        match space {
            Some(space) => space.tiles.order().iter().flat_map(own).collect(),
            None => own(&pane.window),
        }
    }

    pub fn next_tab(&mut self) {
        self.turn_tabs(1);
    }

    pub(crate) fn turn_tabs(&mut self, by: isize) -> bool {
        let Some(pane) = self.focused().and_then(|window| self.pane(window)) else {
            return false;
        };
        let rows = self.rows_of(pane);
        let own = rows.iter().position(|window| *window == pane.window);
        let count = rows.len().cast_signed();
        if count < 2 {
            return false;
        }
        let own = own.unwrap_or_default().cast_signed();
        let next = (own + by).rem_euclid(count).unsigned_abs();
        self.show(&rows[next]);
        true
    }

    pub(crate) fn leave_tabs(&mut self, window: &Window) {
        let Some(next) = self.tabs.beside(window).cloned() else {
            return;
        };
        let is_shown = self.pane(window).is_some_and(|pane| !pane.is_hidden());
        if is_shown {
            self.turn_to_tab(&next);
        }
        self.tabs.leave(window);
        let Some(space) = self.pane(&next).map(|pane| pane.space) else {
            return;
        };
        if let Some(pane) = self.pane_mut(window) {
            pane.space = space;
            pane.look.opens_again();
        }
        if self.pane(window).is_some_and(Pane::is_in_tree) {
            let (bounds, gap) = (self.workarea(space), self.gap_in(space));
            if let Some(space) = self.space_mut(space) {
                space.tiles.insert(window, Some(&next), bounds, gap);
            }
        }
        self.show_on_output(window);
        self.arrange();
    }

    pub fn turn_tab(&mut self) {
        let Some(window) = self.focused().cloned() else {
            return;
        };
        if self.tabs.of(&window).is_some() {
            self.leave_tabs(&window);
            self.focus(Some(window));
            return;
        }
        let Some(own) = self
            .pane(&window)
            .filter(|pane| !pane.is_fullscreen && self.way_of(pane.space) != Way::Tabbed)
        else {
            return;
        };
        let space = own.space;
        let is_target =
            |pane: &&Pane| pane.space == space && pane.window != window && !pane.is_fullscreen;
        let mut recent = self.recent.iter().rev();
        let target = recent.find_map(|known| self.pane(known).filter(is_target));
        if let Some(target) = target.map(|pane| pane.window.clone()) {
            self.join(&target, &window);
        }
    }

    pub(crate) fn join(&mut self, target: &Window, window: &Window) {
        self.leave_tabs(window);
        let Some(number) = self.pane(window).map(|pane| pane.space) else {
            return;
        };
        if let Some(space) = self.space_mut(number) {
            space.tiles.remove(window);
        }
        if let Some(pane) = self.pane_mut(window) {
            pane.space = HIDDEN;
            pane.aside = None;
        }
        self.tabs.join(target, window);
        self.turn_to_tab(window);
        self.focus(Some(window.clone()));
    }

    pub(crate) fn marks_of(&self, pane: &Pane, place: Mark) -> Vec<(&Tab, Mark, Arc<Style>)> {
        let own = |tab: &Tab| self.pane(&tab.window).map(|pane| pane.id);
        let known = pane.look.dress.marks(self.moment);
        let tabs = self.tabs_of(pane).iter().filter_map(|tab| {
            let style = known.iter().find(|(id, _)| Some(*id) == own(tab))?;
            Some((tab, style.1.clone()))
        });
        let (tabs, styles): (Vec<&Tab>, Vec<Arc<Style>>) = tabs.unzip();
        let highest = f64::from(self.monitor_of(pane.space).area.loc.y);
        let marks = marks_above(place, &styles, highest);
        let both = tabs.into_iter().zip(marks).zip(styles);
        both.map(|((tab, mark), style)| (tab, mark, style))
            .collect()
    }

    pub(crate) fn mark_under(&self, at: Point<f64, Logical>) -> Option<(Window, Window)> {
        let monitor = self.monitor_at(at);
        if self.is_locked()
            || self.fullscreen_in(monitor.space).is_some()
            || self.is_below_a_menu(at)
        {
            return None;
        }
        let has_marks = |pane: &&Pane| self.tabs_of(pane).len() > 1 && self.is_visible(pane);
        let mut shown = self.panes.iter().filter(has_marks);
        shown.find_map(|pane| {
            let marks = self.marks_of(pane, pane.area.to_f64());
            let found = marks.into_iter().find(|(_, mark, style)| {
                let [_, right, _, left] = style.margin;
                let wide = Mark::new(
                    mark.loc - Point::from((left, REACH)),
                    mark.size + Size::from((left + right, 2.0 * REACH)),
                );
                wide.contains(at)
            });
            found.map(|(tab, ..)| (pane.window.clone(), tab.window.clone()))
        })
    }
}

pub(crate) struct Stand {
    pub area: Area,
    pub floating: Area,
    pub base: Point<i32, Logical>,
    pub mode: Mode,
    pub is_fullscreen: bool,
    pub is_stacked: bool,
    pub is_large: bool,
    pub aside: Option<u64>,
    pub spot: Mark,
    pub frame: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_stand_above_the_middle_of_the_window() {
        let place = Mark::new((100.0, 50.0).into(), (200.0, 100.0).into());
        let style = Style {
            margin: [0.0, 3.0, 4.0, 3.0],
            ..Style::default()
        };
        let style = Arc::new(style);
        let both = [style.clone(), style];
        let marks = marks_above(place, &both, 0.0);
        assert_eq!(marks[0], Mark::new((173.0, 42.0).into(), MARK.into()));
        assert_eq!(marks[1], Mark::new((203.0, 42.0).into(), MARK.into()));
        let high = marks_above(Mark::new((0.0, 0.0).into(), place.size), &both, 0.0);
        assert_eq!(high[0].loc.y, 2.0);
        assert!(marks_above(place, &[], 0.0).is_empty());
    }
}
