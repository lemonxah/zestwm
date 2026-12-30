use crate::focus::Focus;
use crate::monitors::Name;
use crate::state::State;
use smithay::backend::input::InputTime;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use std::collections::HashSet;

pub struct Lock {
    asked: Option<SessionLocker>,
    covered: HashSet<Name>,
    screens: Vec<(Name, LockSurface)>,
}

impl Lock {
    fn confirm(&mut self) {
        if let Some(asked) = self.asked.take() {
            asked.lock();
        }
    }

    pub(crate) fn screen_on(&self, monitor: &Name) -> Option<&LockSurface> {
        self.screens
            .iter()
            .rev()
            .find(|(name, screen)| name == monitor && screen.alive())
            .map(|(_, screen)| screen)
    }
}

impl State {
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    pub(crate) fn focus_of_lock(&self) -> Option<Focus> {
        let lock = self.lock.as_ref()?;
        lock.screen_on(&self.active_monitor().name)
            .or_else(|| {
                let mut monitors = self.monitors.iter();
                monitors.find_map(|monitor| lock.screen_on(&monitor.name))
            })
            .map(|screen| Focus::Lock(screen.wl_surface().clone()))
    }

    pub(crate) fn is_drawn(&mut self, monitor: &Name) {
        let is_moving = self
            .monitor_named(monitor)
            .is_some_and(|monitor| self.is_moving_on(monitor));
        if let Some(monitor) = self.monitor_mut(monitor) {
            monitor.drawn += 1;
            monitor.redraw |= is_moving;
        }
        let count = self.monitors.len();
        if let Some(lock) = &mut self.lock {
            lock.covered.insert(monitor.clone());
            if lock.covered.len() >= count {
                lock.confirm();
            }
        }
    }

    pub(crate) fn confirm_lock(&mut self) {
        if let Some(lock) = &mut self.lock {
            lock.confirm();
        }
    }

    pub(crate) fn size_lock_screens(&self) {
        for (name, screen) in self.lock.iter().flat_map(|lock| &lock.screens) {
            if let Some(monitor) = self.monitor_named(name)
                && screen.alive()
            {
                let size = monitor.area.size;
                let size = (size.w.unsigned_abs(), size.h.unsigned_abs());
                screen.with_pending_state(|state| state.size = Some(size.into()));
                self.set_scale_of(screen.wl_surface(), &monitor.output);
                screen.send_configure();
            }
        }
    }
}

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.protocols.lock
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        let is_held = |lock: &Lock| lock.screens.iter().any(|(_, screen)| screen.alive());
        if self.lock.as_ref().is_some_and(is_held) {
            return;
        }
        self.end_pick(Err("the screen was locked".into()));
        if self.drag.take().is_some_and(|drag| drag.edges.is_some()) {
            self.arrange();
        }
        let (keyboard, pointer) = (self.keyboard.clone(), self.pointer.clone());
        let serial = SERIAL_COUNTER.next_serial();
        self.release_keys();
        keyboard.unset_grab(self);
        pointer.unset_grab(self, serial, InputTime::now());
        self.lock = Some(Lock {
            asked: Some(confirmation),
            covered: HashSet::new(),
            screens: Vec::new(),
        });
        self.keep_the_lock();
        if !self.shows_frames() {
            self.confirm_lock();
        }
        self.give_keys();
        self.is_pointer_stale = true;
        self.redraw = true;
    }

    fn unlock(&mut self) {
        self.lock = None;
        self.give_keys();
        self.is_pointer_stale = true;
        self.redraw = true;
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let name = Output::from_resource(&output)
            .and_then(|output| Some(self.monitor_with(&output)?.name.clone()));
        if let (Some(lock), Some(name)) = (&mut self.lock, name) {
            lock.screens.retain(|(_, screen)| screen.alive());
            lock.screens.push((name, surface));
            self.size_lock_screens();
            self.give_keys();
        }
    }

    fn lock_destroyed(&mut self, lock: &ExtSessionLockV1) {
        let is_own = self
            .lock
            .as_ref()
            .and_then(|own| own.asked.as_ref())
            .is_some_and(|asked| asked.ext_session_lock() == lock);
        if is_own {
            self.unlock();
        }
    }
}
