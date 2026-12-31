use crate::control::{close, names};
use crate::css::{Mood, Style};
use crate::dress::{Facts, Over, Row, part_at, space_in};
use crate::icons::icon_of;
use crate::layouts::Way;
use crate::monitors::Monitor;
use crate::rules::Rule;
use crate::state::State;
use crate::style::{Button, Deed, Wheel};
use crate::tree::Area;
use crate::windows::{Pane, surface_of};
use smithay::desktop::{Window, WindowSurface};
use smithay::utils::{Logical, Point};
use smithay::xwayland::xwm::WmWindowType;
use std::sync::Arc;
use std::time::Duration;

const TWICE_WITHIN: Duration = Duration::from_millis(400);
const TWICE_NEAR: f64 = 6.0;

#[derive(Default)]
pub(crate) struct Bars {
    window: Option<Window>,
    over: Option<(Window, Over)>,
    pressed: Option<(u32, Window, Button)>,
    clicked: Option<(Window, Duration, Point<f64, Logical>)>,
    turned: f64,
}

impl Button {
    fn deed(self) -> Deed {
        match self {
            Self::Aside => Deed::Aside,
            Self::Maximise => Deed::Maximise,
            Self::Fullscreen => Deed::Fullscreen,
            Self::Tab => Deed::Tab,
            Self::Close => Deed::Close,
            Self::Icon | Self::Space => Deed::None,
        }
    }
}

fn has_own_bar(window: &Window) -> bool {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => {
            toplevel.with_pending_state(|state| state.decoration_mode.is_none())
        }
        WindowSurface::X11(surface) => {
            surface.is_decorated()
                || !matches!(
                    surface.window_type(),
                    None | Some(
                        WmWindowType::Normal | WmWindowType::Dialog | WmWindowType::Utility
                    )
                )
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn whole(length: f64) -> i32 {
    length.round() as i32
}

fn mood_of(way: Way) -> Mood {
    match way {
        Way::Tiled => Mood::Tiled,
        Way::Tabbed => Mood::Tabbed,
        Way::Stacked => Mood::Stacked,
    }
}

impl State {
    pub(crate) fn space_style(&self, monitor: &str, number: u32) -> Arc<Style> {
        let mut tree = crate::css::Tree::default();
        let way = mood_of(self.way_of(number));
        let at = space_in(&mut tree, monitor, number, &[way]);
        self.look.sheet.styles(&tree, at)
    }

    pub(crate) fn gap_in(&self, number: u32) -> i32 {
        let style = self.space_style(&self.home_of(number).name, number);
        whole(style.gap).max(0)
    }

    pub(crate) fn workarea(&self, number: u32) -> Area {
        self.workarea_on(self.home_of(number), number)
    }

    pub(crate) fn workarea_on(&self, monitor: &Monitor, number: u32) -> Area {
        let Area { loc, size } = monitor.free_area();
        let style = self.space_style(&monitor.name, number);
        let [top, right, bottom, left] = style.padding.map(|own| whole(own).max(0));
        let shrink = |length: i32, by: i32| (length - by).max(1);
        Area::new(
            loc + Point::from((left, top)),
            (shrink(size.w, left + right), shrink(size.h, top + bottom)).into(),
        )
    }

    fn has_bar(&self, window: &Window, space: u32, rule: &Rule, is_in_tree: bool) -> bool {
        let is_group = self.tabs.of(window).is_some() && self.look.bars.tabs;
        match self.way_of(space) {
            Way::Tiled => is_group,
            Way::Tabbed => is_group || is_in_tree,
            Way::Stacked => is_group || rule.bar.unwrap_or_else(|| !has_own_bar(window)),
        }
    }

    fn classes_of(&self, app: &str, title: &str) -> Vec<String> {
        let rules = Rule::fitting(&self.config.window, app, title);
        rules.map(|at| format!("rule-{at}")).collect()
    }

    pub(crate) fn sizes_for(
        &self,
        window: &Window,
        space: u32,
        rule: &Rule,
        is_in_tree: bool,
    ) -> (i32, i32) {
        let (title, app) = names(window);
        let way = self.way_of(space);
        let own = if is_in_tree {
            mood_of(way)
        } else {
            Mood::Floating
        };
        let row = Row {
            id: 0,
            title: title.clone(),
            app: app.clone(),
            icon: String::new(),
            is_shown: true,
        };
        let facts = Facts {
            monitor: self.home_of(space).name.to_string(),
            space,
            classes: self.classes_of(&app, &title),
            app,
            title,
            moods: vec![Mood::Focus, own],
            ways: vec![mood_of(way)],
            rows: vec![row],
            has_bar: self.has_bar(window, space, rule, is_in_tree),
            has_buttons: way == Way::Stacked,
            ..Facts::default()
        };
        let plan = facts.plan(&self.look.sheet);
        (plan.thickness(), plan.bar())
    }

    pub(crate) fn facts_of(&self, pane: &Pane) -> Facts {
        let (title, app) = names(&pane.window);
        let way = self.way_of(pane.space);
        let is_stacked = way == Way::Stacked;
        let has_bar = self.has_bar(&pane.window, pane.space, &pane.rule, pane.is_in_tree());
        let has_marks = !has_bar && self.tabs_of(pane).len() > 1;
        let row = |window: &Window| {
            let own = self.pane(window)?;
            let (title, app) = names(window);
            let icon = surface_of(window).and_then(|surface| icon_of(&surface));
            Some(Row {
                id: own.id,
                title,
                app,
                icon: icon.unwrap_or_default(),
                is_shown: *window == pane.window,
            })
        };
        let rows = if has_bar || has_marks {
            self.rows_of(pane)
        } else {
            Vec::new()
        };
        let over = self.bars.over.as_ref();
        let over = over.filter(|(window, _)| *window == pane.window);
        let over = over.map(|(_, over)| *over);
        let pressed = self.bars.pressed.as_ref();
        let pressed = pressed.filter(|(_, window, _)| *window == pane.window);
        let pressed = pressed.map(|(.., button)| *button);
        let is_large = pane.is_large && is_stacked && !pane.is_hidden();
        let is_dragged = self.drag.as_ref().is_some_and(|drag| {
            drag.window == pane.window && drag.edges.is_none() && drag.moved != Point::default()
        });
        let own = if pane.is_in_tree() {
            mood_of(way)
        } else {
            Mood::Floating
        };
        let moods = [
            (Mood::Focus, self.focused() == Some(&pane.window)),
            (Mood::Hover, self.bars.window.as_ref() == Some(&pane.window)),
            (Mood::Maximised, is_large && !pane.is_fullscreen),
            (Mood::Fullscreen, pane.is_fullscreen),
            (own, true),
            (Mood::Dragged, is_dragged),
        ];
        let moods = moods.into_iter().filter(|(_, is_set)| *is_set);
        Facts {
            monitor: self.monitor_of(pane.space).name.to_string(),
            space: pane.space,
            classes: self.classes_of(&app, &title),
            app,
            title,
            moods: moods.map(|(mood, _)| mood).collect(),
            ways: vec![mood_of(way)],
            rows: rows.iter().filter_map(row).collect(),
            has_bar,
            has_marks,
            has_buttons: is_stacked,
            is_large,
            over,
            down: pressed.filter(|button| over == Some(Over::Button(*button))),
        }
    }

    fn row_named(&self, id: u64) -> Option<Window> {
        let own = self.panes.iter().find(|pane| pane.id == id);
        own.map(|pane| pane.window.clone())
    }

    fn bar_under(&self, at: Point<f64, Logical>) -> Option<(Window, Over)> {
        self.window_under(at)?;
        let pane = self.pane_under(at).filter(|_| !self.is_below_a_menu(at))?;
        let bar = pane.bar_area()?.to_f64();
        if !bar.contains(at) {
            return None;
        }
        let placed = pane.look.dress.arranged(bar);
        Some((pane.window.clone(), part_at(&placed, bar, at)))
    }

    pub(crate) fn look_at_bars(&mut self, at: Option<Point<f64, Logical>>) {
        let window = at.and_then(|at| self.window_under(at).cloned());
        let over = at.and_then(|at| {
            self.bar_under(at).or_else(|| {
                let (owner, tab) = self.mark_under(at)?;
                Some((owner, Over::Row(self.pane(&tab)?.id)))
            })
        });
        if over != self.bars.over || window != self.bars.window {
            (self.bars.over, self.bars.window) = (over, window);
            self.redraw = true;
        }
    }

    pub(crate) fn press_on_bar(
        &mut self,
        button: u32,
        [left, middle, right]: [u32; 3],
        at: Point<f64, Logical>,
    ) -> bool {
        let Some((window, part)) = self.bar_under(at) else {
            return false;
        };
        self.close_menus_beside(at);
        let row = match part {
            Over::Row(id) => self.row_named(id),
            _ => None,
        };
        let row = row.unwrap_or_else(|| window.clone());
        match part {
            Over::Button(own) if button == left => {
                self.look_at_bars(Some(at));
                self.bars.pressed = Some((button, window, own));
                self.redraw = true;
            }
            Over::Button(_) => {}
            _ if button == left => {
                let now = self.now();
                let twice = self
                    .bars
                    .clicked
                    .take()
                    .is_some_and(|(before, when, place)| {
                        let near = (at.x - place.x).hypot(at.y - place.y) <= TWICE_NEAR;
                        before == row && near && now.saturating_sub(when) <= TWICE_WITHIN
                    });
                self.show(&row);
                let deed = self.look.bars.double_click;
                let is_stacked = self.pane(&row).is_some_and(|pane| pane.is_stacked);
                if twice && is_stacked && deed != Deed::None {
                    self.do_on_bar(deed, &row);
                } else {
                    self.bars.clicked = Some((row.clone(), now, at));
                    self.start_drag(&row, button, None);
                }
            }
            _ if button == middle && self.has_several_rows(&window) => close(&row),
            _ if button == middle => {
                self.do_on_bar(self.look.bars.middle_click, &row);
            }
            _ if button == right => {
                self.do_on_bar(self.look.bars.right_click, &row);
            }
            _ => {}
        }
        true
    }

    fn do_on_bar(&mut self, deed: Deed, window: &Window) {
        match deed {
            Deed::None => {}
            Deed::Maximise => self.maximise(window, None),
            Deed::Aside => self.put_aside(window),
            Deed::Fullscreen => self.choose_fullscreen(window, true),
            Deed::Tab => {
                self.focus(Some(window.clone()));
                self.turn_tab();
            }
            Deed::Close => close(window),
        }
    }

    pub(crate) fn forget_click(&mut self, moved: Point<i32, Logical>) {
        if f64::from(moved.x).hypot(moved.y.into()) > TWICE_NEAR {
            self.bars.clicked = None;
        }
    }

    fn has_several_rows(&self, window: &Window) -> bool {
        self.pane(window)
            .is_some_and(|pane| self.rows_of(pane).len() > 1)
    }

    pub(crate) fn release_on_bar(&mut self, button: u32, at: Point<f64, Logical>) {
        let pressed = self.bars.pressed.take_if(|(own, ..)| *own == button);
        let Some((_, window, own)) = pressed else {
            return;
        };
        self.redraw = true;
        if self.bar_under(at) != Some((window.clone(), Over::Button(own))) {
            return;
        }
        self.do_on_bar(own.deed(), &window);
        self.look_at_bars(Some(at));
    }

    pub(crate) fn scroll_on_bar(&mut self, at: Point<f64, Logical>, steps: f64) -> bool {
        let Some((window, _)) = self.bar_under(at) else {
            return false;
        };
        self.bars.turned += steps;
        if self.has_several_rows(&window) && self.bars.turned.abs() >= 1.0 {
            self.focus(Some(window));
            self.turn_tabs(if self.bars.turned > 0.0 { 1 } else { -1 });
            self.bars.turned = 0.0;
        } else if self.look.bars.wheel == Wheel::Maximise && self.bars.turned.abs() >= 1.0 {
            self.maximise(&window, Some(self.bars.turned < 0.0));
            self.bars.turned = 0.0;
        }
        true
    }
}
