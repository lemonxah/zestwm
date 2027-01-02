use crate::monitors::Name;
use crate::state::{State, root};
use crate::windows::{Pane, surface_of};
use smithay::desktop::{PopupManager, Window};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Monotonic, Time};
use smithay::wayland::commit_timing::{CommitTimerBarrierStateUserData, CommitTimerStateUserData};
use smithay::wayland::compositor::{
    CompositorHandler, SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};
use smithay::wayland::fifo::FifoBarrierCachedState;
use std::collections::HashMap;
use std::sync::PoisonError;
use std::time::Duration;

const LONGEST_WAIT: Duration = Duration::from_secs(10);
const HALF_A_FRAME: Duration = Duration::from_millis(4);
const SLACK: Duration = Duration::from_millis(1);

fn with_popups(root: WlSurface) -> impl Iterator<Item = WlSurface> {
    let popups: Vec<WlSurface> = PopupManager::popups_for_surface(&root)
        .map(|(popup, _)| popup.wl_surface().clone())
        .collect();
    std::iter::once(root).chain(popups)
}

fn let_on(states: &SurfaceData, is_shown: bool, until: Time<Monotonic>) -> bool {
    let mut has_waited = false;
    if is_shown && states.cached_state.has::<FifoBarrierCachedState>() {
        let mut own = states.cached_state.get::<FifoBarrierCachedState>();
        if let Some(barrier) = own.current().barrier.take() {
            barrier.signal();
            has_waited = true;
        }
    }
    if let Some(timers) = states.data_map.get::<CommitTimerBarrierStateUserData>() {
        let mut timers = timers.lock().unwrap_or_else(PoisonError::into_inner);
        has_waited |= timers.signal_until(until);
    }
    has_waited
}

impl State {
    fn roots_on(&self, name: &Name) -> Vec<WlSurface> {
        let mut roots = Vec::new();
        if self.active_monitor().name == *name
            && let CursorImageStatus::Surface(surface) = &self.cursor
        {
            roots.push(surface.clone());
        }
        roots.extend(self.picture_carried().map(|(surface, _)| surface.clone()));
        if let Some(lock) = &self.lock {
            let screen = lock.screen_on(name);
            roots.extend(screen.map(|screen| screen.wl_surface().clone()));
            return roots;
        }
        let windows = self
            .panes_on(name)
            .filter_map(|pane| surface_of(&pane.window));
        roots.extend(windows.flat_map(with_popups));
        roots.extend(self.unmanaged_on(name));
        if let Some(monitor) = self.monitor_named(name) {
            let panels = monitor.panels().into_iter();
            roots.extend(panels.flat_map(|panel| with_popups(panel.wl_surface().clone())));
        }
        roots
    }

    fn let_surfaces_on(&self, roots: &[WlSurface], is_shown: bool, until: Time<Monotonic>) {
        let mut clients: HashMap<ClientId, Client> = HashMap::new();
        for root in roots {
            with_surface_tree_downward(
                root,
                (),
                |_, _, ()| TraversalAction::DoChildren(()),
                |surface, states, ()| {
                    if let_on(states, is_shown, until)
                        && let Some(client) = surface.client()
                    {
                        clients.insert(client.id(), client);
                    }
                },
                |_, _, ()| true,
            );
        }
        if clients.is_empty() {
            return;
        }
        self.handle.insert_idle(move |state| {
            let display = state.display.clone();
            for client in clients.into_values() {
                state
                    .client_compositor_state(&client)
                    .blocker_cleared(state, &display);
            }
        });
    }

    pub(crate) fn let_shown_on(&self, name: &Name) {
        self.let_surfaces_on(&self.roots_on(name), true, self.clock.now());
    }

    pub fn let_due_on(&self, name: &Name, next: Duration) {
        let until = Time::from(next + SLACK);
        self.let_surfaces_on(&self.roots_on(name), false, until);
    }

    fn lead_of(&self, surface: &WlSurface) -> Duration {
        let root = root(surface);
        let pane = self.pane_of(&root);
        let name = pane
            .map(|pane| self.monitor_of(pane.space).name.clone())
            .or_else(|| self.panel_of(&root).map(|(_, name)| name))
            .unwrap_or_else(|| self.active_monitor().name.clone());
        self.graphics
            .as_ref()
            .and_then(|graphics| graphics.frame_on(&name))
            .map_or(HALF_A_FRAME, |frame| frame.saturating_sub(SLACK))
    }

    pub(crate) fn let_hidden_on(&self) {
        let is_locked = self.is_locked();
        let panes = self.panes.iter();
        let hidden = panes.filter(|pane| is_locked || !self.is_visible(pane));
        let waiting = self.waiting.iter().map(|waiting| &waiting.window);
        let windows = hidden.map(|pane| &pane.window).chain(waiting);
        let roots: Vec<WlSurface> = windows
            .filter_map(surface_of)
            .flat_map(with_popups)
            .collect();
        self.let_surfaces_on(&roots, true, self.clock.now());
    }

    pub(crate) fn is_unseen(&self, pane: &Pane) -> bool {
        self.is_locked() || !self.is_visible(pane)
    }

    pub(crate) fn is_resting(&self, pane: &Pane) -> bool {
        self.is_unseen(pane) && !self.is_captured(pane.id) && !self.is_shutting_down()
    }

    pub(crate) fn tell_who_is_hidden(&self) {
        for pane in &self.panes {
            let toplevel = pane.window.toplevel();
            let Some(toplevel) = toplevel.filter(|own| own.is_initial_configure_sent()) else {
                continue;
            };
            let is_resting = self.is_resting(pane);
            let has_changed = toplevel.with_pending_state(|state| {
                if is_resting {
                    state.states.set(xdg_toplevel::State::Suspended)
                } else {
                    state.states.unset(xdg_toplevel::State::Suspended)
                }
            });
            if has_changed {
                toplevel.send_pending_configure();
            }
        }
    }

    pub(crate) fn let_window_on(&self, window: &Window) {
        let roots = surface_of(window).map(with_popups).into_iter().flatten();
        self.let_surfaces_on(&roots.collect::<Vec<_>>(), true, self.clock.now());
    }

    pub(crate) fn wait_for_the_time(&self, surface: &WlSurface) {
        let wanted = with_states(surface, |states| {
            let own = states.data_map.get::<CommitTimerStateUserData>()?;
            own.borrow().timestamp
        });
        let Some(wanted) = wanted.map(Time::<Monotonic>::from) else {
            return;
        };
        let (wanted, now) = (Duration::from(wanted), Duration::from(self.clock.now()));
        let lead = self.lead_of(surface);
        let wait = wanted.saturating_sub(now).saturating_sub(lead);
        let surface = surface.clone();
        let timer = Timer::from_duration(wait.min(LONGEST_WAIT));
        let waiting = self.handle.insert_source(timer, move |_, (), state| {
            if surface.is_alive() {
                state.let_surfaces_on(std::slice::from_ref(&surface), false, Time::from(wanted));
            }
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            eprintln!("zestwm: a picture is not shown at its time: {error}");
        }
    }
}
