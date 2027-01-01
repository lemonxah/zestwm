use crate::aside::HIDDEN;
use crate::monitors::Name;
use crate::state::State;
use std::collections::BTreeMap;

const GONE: u32 = u32::MAX;

pub(crate) struct Renumbered(BTreeMap<u32, u32>);

impl Renumbered {
    pub fn now(&self, number: u32) -> u32 {
        self.0.get(&number).copied().unwrap_or(number)
    }

    pub fn is_gone(&self, number: u32) -> bool {
        self.now(number) == GONE
    }
}

impl State {
    pub(crate) fn collapse_spaces(&mut self) {
        if !self.config.layout.dynamic_workspaces {
            return;
        }
        let used = self.used_spaces();
        let mut numbers = BTreeMap::new();
        let mut emptied: Vec<(Name, u32)> = Vec::new();
        for monitor in &self.monitors {
            let listed = &monitor.spaces;
            let Some(spare) = listed.last().filter(|spare| !used.contains(spare)) else {
                continue;
            };
            let own = listed.iter().filter(|number| used.contains(number));
            let kept: Vec<u32> = own.chain([spare]).copied().collect();
            if kept.len() == 1 || kept.len() == listed.len() {
                continue;
            }
            if !kept.contains(&monitor.space) {
                let next = kept.iter().find(|number| **number > monitor.space);
                emptied.push((monitor.name.clone(), *next.unwrap_or(spare)));
            }
            numbers.extend(listed.iter().map(|number| {
                let at = kept.iter().position(|known| known == number);
                (*number, at.map_or(GONE, |at| listed[at]))
            }));
        }
        if numbers.is_empty() {
            return;
        }
        for (name, next) in &emptied {
            self.switch_space(name, *next);
        }
        self.renumber(&Renumbered(numbers));
        self.arrange();
        let active = self.active_monitor();
        let is_emptied = emptied.iter().any(|(name, _)| *name == active.name);
        if is_emptied && self.focused().is_none() && self.panel.is_none() {
            let next = self.last_used_in(active.space);
            self.focus(next);
        }
    }

    fn renumber(&mut self, numbers: &Renumbered) {
        self.spaces.retain(|space| !numbers.is_gone(space.number));
        for space in &mut self.spaces {
            space.number = numbers.now(space.number);
        }
        self.spaces.sort_by_key(|space| space.number);
        for pane in &mut self.panes {
            pane.space = numbers.now(pane.space);
            pane.came_from = if numbers.is_gone(pane.came_from) {
                HIDDEN
            } else {
                numbers.now(pane.came_from)
            };
        }
        for monitor in &mut self.monitors {
            monitor.space = numbers.now(monitor.space);
            if let Some(switch) = &mut monitor.switch {
                switch.from = switch.from.map(|from| numbers.now(from));
            }
        }
        for number in self.shown_before.values_mut() {
            *number = numbers.now(*number);
        }
        for ghost in &mut self.ghosts {
            ghost.renumber(numbers);
        }
        self.particles.renumber(numbers);
        if let Some(returning) = &mut self.returning {
            returning.renumber(numbers);
        }
    }
}
