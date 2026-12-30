use crate::config::Side;
use crate::control::{close, names};
use crate::layouts::Way;
use crate::looks::Spot;
use crate::rules::Rule;
use crate::state::State;
use crate::windows::Pane;
use smithay::desktop::{Window, WindowSurface};
use smithay::utils::{Logical, Point};
use smithay::xwayland::xwm::WmWindowType;
use std::time::Duration;

const TWICE_WITHIN: Duration = Duration::from_millis(400);
const TWICE_NEAR: f64 = 6.0;
const NARROWEST: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Button {
    Aside,
    Large,
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part<T> {
    Row(T),
    Button(Button),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub title: String,
    pub is_shown: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub height: f64,
    pub rows: Vec<Row>,
    pub has_buttons: bool,
    pub side: Side,
    pub over: Option<Button>,
    pub is_large: bool,
}

#[derive(Default)]
pub(crate) struct Bars {
    pub over: Option<(Window, Button)>,
    pressed: Option<(u32, Window, Button)>,
    clicked: Option<(Window, Duration, Point<f64, Logical>)>,
    turned: f64,
}

impl Button {
    const ALL: [Self; 3] = [Self::Aside, Self::Large, Self::Close];
}

pub(crate) fn parts(
    bar: Spot,
    count: usize,
    has_buttons: bool,
    side: Side,
) -> (Vec<Spot>, Vec<(Button, Spot)>) {
    let width = bar.size.h;
    let all = f64::from(u32::try_from(Button::ALL.len()).unwrap_or(0)) * width;
    let has_buttons = has_buttons && bar.size.w > all + NARROWEST;
    let taken = if has_buttons { all } else { 0.0 };
    let (start, first) = match side {
        Side::Left => (bar.loc.x + taken, bar.loc.x),
        Side::Right => (bar.loc.x, bar.loc.x + bar.size.w - taken),
    };
    let count = u32::try_from(count).unwrap_or(1).max(1);
    let own = (bar.size.w - taken) / f64::from(count);
    let rows = (0..count).map(|at| {
        let x = start + f64::from(at) * own;
        Spot::new((x, bar.loc.y).into(), (own, bar.size.h).into())
    });
    let mut order = Button::ALL;
    if side == Side::Left {
        order.reverse();
    }
    let buttons = (0..3_u32).zip(order).filter(|_| has_buttons);
    let buttons = buttons.map(|(at, button)| {
        let x = first + f64::from(at) * width;
        (
            button,
            Spot::new((x, bar.loc.y).into(), (width, width).into()),
        )
    });
    (rows.collect(), buttons.collect())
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

impl State {
    pub(crate) fn bar_of(&self, window: &Window, space: u32, rule: &Rule, is_in_tree: bool) -> i32 {
        let own = &self.config.bars;
        let is_group = self.tabs.of(window).is_some() && own.tabs;
        let has_bar = match self.way_of(space) {
            Way::Tiled => is_group,
            Way::Tabbed => is_group || is_in_tree,
            Way::Stacked => is_group || rule.bar.unwrap_or_else(|| !has_own_bar(window)),
        };
        if has_bar { own.height } else { 0 }
    }

    pub(crate) fn look_of_bar(&self, pane: &Pane) -> Option<Bar> {
        if pane.bar == 0 {
            return None;
        }
        let rows = self.rows_of(pane);
        let row = |window: &Window| Row {
            title: names(window).0,
            is_shown: *window == pane.window,
        };
        let over = self.bars.over.as_ref();
        Some(Bar {
            height: pane.bar.into(),
            rows: rows.iter().map(row).collect(),
            has_buttons: pane.is_stacked,
            side: self.config.bars.buttons,
            over: over
                .filter(|(window, _)| *window == pane.window)
                .map(|(_, button)| *button),
            is_large: pane.is_large,
        })
    }

    fn bar_under(&self, at: Point<f64, Logical>) -> Option<(Window, Part<Window>)> {
        self.window_under(at)?;
        let pane = self.pane_under(at)?;
        let bar = pane.bar_area()?.to_f64();
        if !bar.contains(at) {
            return None;
        }
        let rows = self.rows_of(pane);
        let side = self.config.bars.buttons;
        let (places, buttons) = parts(bar, rows.len(), pane.is_stacked, side);
        let button = buttons.into_iter().find(|(_, place)| place.contains(at));
        let part = match button {
            Some((button, _)) => Part::Button(button),
            None => {
                let mut rows = rows.into_iter().zip(places);
                Part::Row(rows.find(|(_, place)| place.contains(at))?.0)
            }
        };
        Some((pane.window.clone(), part))
    }

    pub(crate) fn look_at_bars(&mut self, at: Option<Point<f64, Logical>>) {
        let over = at.and_then(|at| match self.bar_under(at)? {
            (window, Part::Button(button)) => Some((window, button)),
            _ => None,
        });
        if over != self.bars.over {
            self.bars.over = over;
            self.redraw = true;
        }
    }

    pub(crate) fn press_on_bar(
        &mut self,
        button: u32,
        [left, middle]: [u32; 2],
        at: Point<f64, Logical>,
    ) -> bool {
        let Some((window, part)) = self.bar_under(at) else {
            return false;
        };
        self.close_menus_beside(at);
        match part {
            Part::Button(own) if button == left => {
                self.look_at_bars(Some(at));
                self.bars.pressed = Some((button, window, own));
            }
            Part::Row(row) if button == left => {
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
                if twice && self.pane(&row).is_some_and(|pane| pane.is_stacked) {
                    self.maximise(&row, None);
                } else {
                    self.bars.clicked = Some((row.clone(), now, at));
                    self.start_drag(&row, button, None);
                }
            }
            Part::Row(row) if button == middle && self.has_several_rows(&window) => close(&row),
            _ => {}
        }
        true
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
        if self.bar_under(at) != Some((window.clone(), Part::Button(own))) {
            return;
        }
        match own {
            Button::Aside => self.put_aside(&window),
            Button::Large => self.maximise(&window, None),
            Button::Close => close(&window),
        }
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
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(width: f64) -> Spot {
        Spot::new((100.0, 50.0).into(), (width, 30.0).into())
    }

    #[test]
    fn the_rows_share_the_room_beside_the_buttons() {
        let (rows, buttons) = parts(bar(390.0), 2, true, Side::Right);
        let places: Vec<f64> = rows.iter().map(|row| row.loc.x).collect();
        assert_eq!(places, [100.0, 250.0]);
        assert_eq!(rows[1].size.w, 150.0);
        let order: Vec<Button> = buttons.iter().map(|(button, _)| *button).collect();
        assert_eq!(order, Button::ALL);
        assert_eq!(buttons[0].1.loc.x, 400.0);
        assert_eq!(buttons[2].1.loc.x + 30.0, 490.0);
    }

    #[test]
    fn buttons_on_the_left_start_with_close() {
        let (rows, buttons) = parts(bar(390.0), 1, true, Side::Left);
        assert_eq!(rows[0].loc.x, 190.0);
        assert_eq!(
            buttons[0],
            (
                Button::Close,
                Spot::new((100.0, 50.0).into(), (30.0, 30.0).into())
            )
        );
    }

    #[test]
    fn a_narrow_or_tiled_bar_has_no_buttons() {
        for (width, has_buttons) in [(120.0, true), (390.0, false)] {
            let (rows, buttons) = parts(bar(width), 1, has_buttons, Side::Right);
            assert!(buttons.is_empty());
            assert_eq!(rows, [bar(width)]);
        }
    }
}
