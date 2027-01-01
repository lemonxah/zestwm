use crate::extras::is_trusted;
use crate::monitors::Name;
use crate::state::State;
use crate::taskbars::tell_outputs;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::workspace::v1::server::ext_workspace_group_handle_v1::{
    self, ExtWorkspaceGroupHandleV1, GroupCapabilities,
};
use smithay::reexports::wayland_protocols::ext::workspace::v1::server::ext_workspace_handle_v1::{
    self, ExtWorkspaceHandleV1, State as Mark, WorkspaceCapabilities,
};
use smithay::reexports::wayland_protocols::ext::workspace::v1::server::ext_workspace_manager_v1::{
    self, ExtWorkspaceManagerV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

const VERSION: u32 = 1;

struct Group {
    name: Name,
    handle: ExtWorkspaceGroupHandleV1,
    outputs: Vec<WlOutput>,
}

struct Entry {
    number: u32,
    handle: ExtWorkspaceHandleV1,
    home: Option<Name>,
    is_shown: Option<bool>,
}

struct Pager {
    manager: ExtWorkspaceManagerV1,
    groups: Vec<Group>,
    entries: Vec<Entry>,
    wanted: Option<u32>,
}

struct Listed {
    number: u32,
    home: Name,
    is_shown: bool,
}

#[derive(Default)]
pub(crate) struct Pagers(Vec<Pager>);

pub struct Offer;
pub struct Manager;
pub struct Grouped;
pub struct Numbered {
    number: u32,
    manager: ExtWorkspaceManagerV1,
}

impl Pager {
    fn group(&self, name: &Name) -> Option<&ExtWorkspaceGroupHandleV1> {
        let mut groups = self.groups.iter();
        let found = groups.find(|group| group.name == *name)?;
        Some(&found.handle).filter(|handle| handle.is_alive())
    }

    fn tell_groups(
        &mut self,
        display: &DisplayHandle,
        client: &Client,
        monitors: &[(Name, Output)],
    ) -> bool {
        let mut is_changed = false;
        for (name, output) in monitors {
            if !self.groups.iter().any(|group| group.name == *name) {
                let made = client.create_resource::<ExtWorkspaceGroupHandleV1, _, State>(
                    display,
                    self.manager.version(),
                    Grouped,
                );
                let Ok(handle) = made else {
                    continue;
                };
                self.manager.workspace_group(&handle);
                handle.capabilities(GroupCapabilities::empty());
                self.groups.push(Group {
                    name: name.clone(),
                    handle,
                    outputs: Vec::new(),
                });
                is_changed = true;
            }
            let mut groups = self.groups.iter_mut();
            if let Some(group) = groups.find(|group| group.name == *name)
                && group.handle.is_alive()
            {
                let handle = &group.handle;
                is_changed |= tell_outputs(
                    &mut group.outputs,
                    output.client_outputs(client).collect(),
                    |output| handle.output_enter(output),
                    |output| handle.output_leave(output),
                );
            }
        }
        is_changed
    }

    fn drop_groups(&mut self, monitors: &[(Name, Output)]) -> bool {
        let before = self.groups.len();
        self.groups.retain(|group| {
            let is_there = monitors.iter().any(|(name, _)| *name == group.name);
            if !is_there && group.handle.is_alive() {
                group.handle.removed();
            }
            is_there
        });
        self.groups.len() != before
    }

    fn drop_entries(&mut self, spaces: &[Listed]) -> bool {
        let (kept, gone): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|entry| spaces.iter().any(|space| space.number == entry.number));
        self.entries = kept;
        for entry in gone.iter().filter(|entry| entry.handle.is_alive()) {
            if let Some(group) = entry.home.as_ref().and_then(|home| self.group(home)) {
                group.workspace_leave(&entry.handle);
            }
            entry.handle.removed();
        }
        !gone.is_empty()
    }

    fn add_entries(&mut self, display: &DisplayHandle, client: &Client, spaces: &[Listed]) {
        for space in spaces {
            if self
                .entries
                .iter()
                .any(|entry| entry.number == space.number)
            {
                continue;
            }
            let about = Numbered {
                number: space.number,
                manager: self.manager.clone(),
            };
            let version = self.manager.version();
            let made =
                client.create_resource::<ExtWorkspaceHandleV1, _, State>(display, version, about);
            let Ok(handle) = made else {
                continue;
            };
            self.manager.workspace(&handle);
            handle.id(space.number.to_string());
            handle.name(space.number.to_string());
            handle.coordinates(space.number.to_ne_bytes().to_vec());
            handle.capabilities(WorkspaceCapabilities::Activate);
            self.entries.push(Entry {
                number: space.number,
                handle,
                home: None,
                is_shown: None,
            });
        }
    }

    fn tell_entries(&mut self, spaces: &[Listed]) -> bool {
        let mut is_changed = false;
        for space in spaces {
            let mut entries = self.entries.iter();
            let Some(at) = entries.position(|entry| entry.number == space.number) else {
                continue;
            };
            let entry = &self.entries[at];
            if !entry.handle.is_alive() {
                continue;
            }
            if entry.home.as_ref() != Some(&space.home) {
                let before = entry.home.as_ref().and_then(|home| self.group(home));
                if let Some(group) = before {
                    group.workspace_leave(&entry.handle);
                }
                if let Some(group) = self.group(&space.home) {
                    group.workspace_enter(&entry.handle);
                }
                self.entries[at].home = Some(space.home.clone());
                is_changed = true;
            }
            let entry = &mut self.entries[at];
            if entry.is_shown != Some(space.is_shown) {
                entry.is_shown = Some(space.is_shown);
                let mark = if space.is_shown {
                    Mark::Active
                } else {
                    Mark::empty()
                };
                entry.handle.state(mark);
                is_changed = true;
            }
        }
        is_changed
    }

    fn tell(&mut self, display: &DisplayHandle, monitors: &[(Name, Output)], spaces: &[Listed]) {
        let Some(client) = self.manager.client() else {
            return;
        };
        let mut is_changed = self.tell_groups(display, &client, monitors);
        is_changed |= self.drop_entries(spaces);
        self.add_entries(display, &client, spaces);
        is_changed |= self.tell_entries(spaces);
        is_changed |= self.drop_groups(monitors);
        if is_changed {
            self.manager.done();
        }
    }
}

impl Pagers {
    fn with(&mut self, manager: &ExtWorkspaceManagerV1) -> Option<&mut Pager> {
        self.0.iter_mut().find(|pager| pager.manager == *manager)
    }
}

impl State {
    pub(crate) fn offer_pagers(&self) {
        self.display
            .create_global::<Self, ExtWorkspaceManagerV1, _>(VERSION, Offer);
    }

    pub(crate) fn tell_pagers(&mut self) {
        if self.pagers.0.is_empty() {
            return;
        }
        let monitors = self.monitors.iter();
        let monitors: Vec<(Name, Output)> = monitors
            .map(|monitor| (monitor.name.clone(), monitor.output.clone()))
            .collect();
        let spaces = self.spaces.iter();
        let spaces: Vec<Listed> = spaces
            .filter(|space| self.is_listed(space.number))
            .map(|space| Listed {
                number: space.number,
                home: self.monitor_of(space.number).name.clone(),
                is_shown: self.is_shown(space.number),
            })
            .collect();
        for pager in &mut self.pagers.0 {
            pager.tell(&self.display, &monitors, &spaces);
        }
    }
}

impl GlobalDispatch2<ExtWorkspaceManagerV1, State> for Offer {
    fn bind(
        &self,
        state: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ExtWorkspaceManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        let manager = data.init(manager, Manager);
        state.pagers.0.push(Pager {
            manager,
            groups: Vec::new(),
            entries: Vec::new(),
            wanted: None,
        });
    }

    fn can_view(&self, client: &Client) -> bool {
        is_trusted(client)
    }
}

impl Dispatch2<ExtWorkspaceManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        manager: &ExtWorkspaceManagerV1,
        request: ext_workspace_manager_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        use ext_workspace_manager_v1::Request;
        match request {
            Request::Commit => {
                let pager = state.pagers.with(manager);
                if let Some(number) = pager.and_then(|pager| pager.wanted.take())
                    && state.space(number).is_some()
                {
                    state.go_to_space(number);
                }
            }
            Request::Stop => {
                state.pagers.0.retain(|pager| pager.manager != *manager);
                manager.finished();
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, manager: &ExtWorkspaceManagerV1) {
        state.pagers.0.retain(|pager| pager.manager != *manager);
    }
}

impl Dispatch2<ExtWorkspaceGroupHandleV1, State> for Grouped {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        _: &ExtWorkspaceGroupHandleV1,
        _: ext_workspace_group_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch2<ExtWorkspaceHandleV1, State> for Numbered {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &ExtWorkspaceHandleV1,
        request: ext_workspace_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if matches!(request, ext_workspace_handle_v1::Request::Activate)
            && let Some(pager) = state.pagers.with(&self.manager)
        {
            pager.wanted = Some(self.number);
        }
    }
}
