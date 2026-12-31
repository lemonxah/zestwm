use crate::control::{close, names};
use crate::extras::is_trusted;
use crate::state::State;
use crate::windows::Pane;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1::{
    self, State as Mark, ZwlrForeignToplevelHandleV1,
};
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_manager_v1::{
    self, ZwlrForeignToplevelManagerV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

const VERSION: u32 = 3;
const WITH_FULLSCREEN: u32 = 2;
const WITH_PARENT: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
struct Told {
    title: String,
    app: String,
    marks: Vec<Mark>,
    parent: Option<u64>,
}

struct Listed {
    pane: u64,
    told: Told,
    output: Output,
}

struct Row {
    manager: ZwlrForeignToplevelManagerV1,
    handle: ZwlrForeignToplevelHandleV1,
    pane: u64,
    told: Option<Told>,
    outputs: Vec<WlOutput>,
}

#[derive(Default)]
pub(crate) struct Taskbars {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    rows: Vec<Row>,
}

pub struct Offer;
pub struct Manager;
pub struct Handle(u64);

pub(crate) fn tell_outputs(
    told: &mut Vec<WlOutput>,
    now: Vec<WlOutput>,
    enter: impl Fn(&WlOutput),
    leave: impl Fn(&WlOutput),
) -> bool {
    if *told == now {
        return false;
    }
    for gone in told.iter().filter(|output| !now.contains(output)) {
        if gone.is_alive() {
            leave(gone);
        }
    }
    for new in now.iter().filter(|output| !told.contains(output)) {
        enter(new);
    }
    *told = now;
    true
}

fn is_told(mark: Mark, version: u32) -> bool {
    mark != Mark::Fullscreen || version >= WITH_FULLSCREEN
}

impl Row {
    fn is_needed(&self) -> bool {
        self.handle.is_alive() || self.manager.is_alive()
    }

    fn tell(&mut self, new: &Listed, parent: Option<&ZwlrForeignToplevelHandleV1>) {
        let Some(client) = self.handle.client() else {
            return;
        };
        let version = self.handle.version();
        let before = self.told.replace(new.told.clone());
        let is_new =
            |part: fn(&Told) -> &String| before.as_ref().map(part) != Some(part(&new.told));
        let has_title = is_new(|told| &told.title);
        let has_app = is_new(|told| &told.app);
        if has_title {
            self.handle.title(new.told.title.clone());
        }
        if has_app {
            self.handle.app_id(new.told.app.clone());
        }
        let has_marks = before.as_ref().map(|told| &told.marks) != Some(&new.told.marks);
        if has_marks {
            let marks = new.told.marks.iter();
            let marks = marks.filter(|mark| is_told(**mark, version));
            let bytes = marks.flat_map(|mark| (*mark as u32).to_ne_bytes());
            self.handle.state(bytes.collect());
        }
        let has_parent = version >= WITH_PARENT
            && before.as_ref().and_then(|told| told.parent) != new.told.parent;
        if has_parent {
            self.handle.parent(parent);
        }
        let handle = &self.handle;
        let is_moved = tell_outputs(
            &mut self.outputs,
            new.output.client_outputs(&client).collect(),
            |output| handle.output_enter(output),
            |output| handle.output_leave(output),
        );
        if has_title || has_app || has_marks || has_parent || is_moved {
            self.handle.done();
        }
    }
}

impl Taskbars {
    fn is_unused(&self) -> bool {
        self.managers.is_empty() && self.rows.is_empty()
    }

    fn add(&mut self, display: &DisplayHandle, manager: &ZwlrForeignToplevelManagerV1, pane: u64) {
        let is_known = |row: &Row| row.pane == pane && row.manager == *manager;
        let Some(client) = manager.client().filter(|_| !self.rows.iter().any(is_known)) else {
            return;
        };
        let made = client.create_resource::<ZwlrForeignToplevelHandleV1, _, State>(
            display,
            manager.version(),
            Handle(pane),
        );
        if let Ok(handle) = made {
            manager.toplevel(&handle);
            self.rows.push(Row {
                manager: manager.clone(),
                handle,
                pane,
                told: None,
                outputs: Vec::new(),
            });
        }
    }

    fn tell(&mut self, display: &DisplayHandle, all: &[Listed]) {
        self.rows.retain(|row| {
            let is_open = all.iter().any(|listed| listed.pane == row.pane);
            if !is_open && row.handle.is_alive() {
                row.handle.closed();
            }
            is_open && row.is_needed()
        });
        for manager in self.managers.clone() {
            for listed in all {
                self.add(display, &manager, listed.pane);
            }
        }
        for at in 0..self.rows.len() {
            let (pane, manager) = (self.rows[at].pane, self.rows[at].manager.clone());
            let Some(new) = all.iter().find(|listed| listed.pane == pane) else {
                continue;
            };
            let parent = new.told.parent.and_then(|parent| {
                let mut rows = self.rows.iter();
                let row = rows.find(|row| row.pane == parent && row.manager == manager)?;
                row.handle.is_alive().then(|| row.handle.clone())
            });
            self.rows[at].tell(new, parent.as_ref());
        }
    }
}

impl State {
    pub(crate) fn offer_taskbars(&self) {
        self.display
            .create_global::<Self, ZwlrForeignToplevelManagerV1, _>(VERSION, Offer);
    }

    fn listed(&self, pane: &Pane) -> Listed {
        let (title, app) = names(&pane.window);
        let marks = [
            (Mark::Activated, self.focused() == Some(&pane.window)),
            (Mark::Fullscreen, pane.is_fullscreen),
            (Mark::Minimized, pane.is_aside()),
            (Mark::Maximized, pane.fills_the_screen()),
        ];
        let marks = marks.into_iter().filter(|(_, is_set)| *is_set);
        let space = self.space_to_list(pane);
        Listed {
            pane: pane.id,
            told: Told {
                title,
                app,
                marks: marks.map(|(mark, _)| mark).collect(),
                parent: self.parent_of(&pane.window).map(|parent| parent.id),
            },
            output: self.monitor_of(space).output.clone(),
        }
    }

    pub(crate) fn tell_taskbars(&mut self) {
        if self.taskbars.is_unused() {
            return;
        }
        let all: Vec<Listed> = self.panes.iter().map(|pane| self.listed(pane)).collect();
        self.taskbars.tell(&self.display, &all);
    }

    fn window_numbered(&self, id: u64) -> Option<Window> {
        let mut panes = self.panes.iter();
        panes
            .find(|pane| pane.id == id)
            .map(|pane| pane.window.clone())
    }
}

impl GlobalDispatch2<ZwlrForeignToplevelManagerV1, State> for Offer {
    fn bind(
        &self,
        state: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwlrForeignToplevelManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        let manager = data.init(manager, Manager);
        state.taskbars.managers.push(manager);
    }

    fn can_view(&self, client: &Client) -> bool {
        is_trusted(client)
    }
}

impl Dispatch2<ZwlrForeignToplevelManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        manager: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if matches!(request, zwlr_foreign_toplevel_manager_v1::Request::Stop) {
            state.taskbars.managers.retain(|known| known != manager);
            manager.finished();
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, manager: &ZwlrForeignToplevelManagerV1) {
        state.taskbars.managers.retain(|known| known != manager);
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, State> for Handle {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        let Some(window) = state.window_numbered(self.0) else {
            return;
        };
        match request {
            Request::Activate { .. } => state.show(&window),
            Request::Close => close(&window),
            Request::SetMinimized => state.put_aside(&window),
            Request::UnsetMinimized => {
                state.take_back(&window);
                state.tell_it_is_shown(&window);
            }
            Request::SetMaximized => state.maximise(&window, Some(true)),
            Request::UnsetMaximized => state.maximise(&window, Some(false)),
            Request::SetFullscreen { output } => {
                let output = output.as_ref().and_then(Output::from_resource);
                let monitor =
                    output.and_then(|output| Some(state.monitor_with(&output)?.name.clone()));
                state.set_fullscreen_on(&window, monitor);
                state.keep_choice(&window);
            }
            Request::UnsetFullscreen => state.choose_fullscreen(&window, false),
            _ => {}
        }
    }
}
