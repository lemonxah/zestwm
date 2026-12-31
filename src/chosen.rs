use crate::state::State;
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Serial;
use smithay::wayland::shell::xdg::ToplevelConfigure;
use std::time::Duration;

const SETTLES: Duration = Duration::from_secs(1);
const ANSWERS: u32 = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Chosen {
    told: Option<Serial>,
    taken: Option<Duration>,
    answers: u32,
}

impl Chosen {
    fn holds(&self, now: Duration) -> bool {
        let is_fresh = |taken| now.saturating_sub(taken) < SETTLES;
        self.answers < ANSWERS && self.taken.is_none_or(is_fresh)
    }
}

impl State {
    pub fn choose_fullscreen(&mut self, window: &Window, is_fullscreen: bool) {
        self.set_fullscreen(window, is_fullscreen);
        self.keep_choice(window);
    }

    pub(crate) fn keep_choice(&mut self, window: &Window) {
        let now = self.now();
        let Some(pane) = self.pane_mut(window).filter(|pane| pane.is_fullscreen) else {
            return;
        };
        pane.chosen = Some(Chosen {
            told: pane.asked.map(|(serial, _)| serial),
            taken: window.is_x11().then_some(now),
            answers: 0,
        });
    }

    pub(crate) fn has_taken(&mut self, surface: &WlSurface, configure: &ToplevelConfigure) {
        let states = &configure.state.states;
        if !states.contains(xdg_toplevel::State::Fullscreen) {
            return;
        }
        let now = self.now();
        let window = self.pane_of(surface).map(|pane| pane.window.clone());
        if let Some(chosen) = window
            .and_then(|window| self.pane_mut(&window))
            .and_then(|pane| pane.chosen.as_mut())
            && chosen.told.is_none_or(|told| configure.serial >= told)
        {
            chosen.taken.get_or_insert(now);
        }
    }

    pub(crate) fn leaves_fullscreen(&mut self, window: &Window) {
        let now = self.now();
        let chosen = self
            .pane_mut(window)
            .filter(|pane| pane.is_fullscreen)
            .and_then(|pane| pane.chosen.as_mut())
            .filter(|chosen| chosen.holds(now));
        let Some(chosen) = chosen else {
            self.set_fullscreen(window, false);
            return;
        };
        chosen.answers += 1;
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_configure();
        }
    }
}
