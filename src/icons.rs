use crate::state::State;
use smithay::reexports::wayland_protocols::xdg::toplevel_icon::v1::server::xdg_toplevel_icon_manager_v1::{
    self, XdgToplevelIconManagerV1,
};
use smithay::reexports::wayland_protocols::xdg::toplevel_icon::v1::server::xdg_toplevel_icon_v1::{
    self, XdgToplevelIconV1,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::compositor::{Cacheable, with_states};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use std::sync::{Mutex, PoisonError};

const VERSION: u32 = 1;

pub(crate) struct Offer;
pub(crate) struct Manager;

#[derive(Default)]
struct Wanted {
    name: Option<String>,
    is_assigned: bool,
}

#[derive(Default)]
pub(crate) struct Icon(Mutex<Wanted>);

#[derive(Clone, Debug, Default)]
struct Named(Option<String>);

impl Cacheable for Named {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

pub(crate) fn icon_of(surface: &WlSurface) -> Option<String> {
    with_states(surface, |states| {
        if !states.cached_state.has::<Named>() {
            return None;
        }
        states.cached_state.get::<Named>().current().0.clone()
    })
}

impl State {
    pub(crate) fn offer_icons(&self) {
        self.display
            .create_global::<Self, XdgToplevelIconManagerV1, _>(VERSION, Offer);
    }
}

impl Icon {
    fn assign(&self) -> Option<String> {
        let mut wanted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.is_assigned = true;
        wanted.name.clone()
    }
}

impl GlobalDispatch2<XdgToplevelIconManagerV1, State> for Offer {
    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<XdgToplevelIconManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        data.init(manager, Manager).done();
    }
}

impl Dispatch2<XdgToplevelIconManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        _: &XdgToplevelIconManagerV1,
        request: xdg_toplevel_icon_manager_v1::Request,
        _: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        match request {
            xdg_toplevel_icon_manager_v1::Request::CreateIcon { id } => {
                data.init(id, Icon::default());
            }
            xdg_toplevel_icon_manager_v1::Request::SetIcon { toplevel, icon } => {
                let name = icon.and_then(|icon| icon.data::<Icon>()?.assign());
                if let Some(own) = state.protocols.shell.get_toplevel(&toplevel) {
                    with_states(own.wl_surface(), |states| {
                        states.cached_state.get::<Named>().pending().0 = name;
                    });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch2<XdgToplevelIconV1, State> for Icon {
    fn request(
        &self,
        _: &mut State,
        _: &Client,
        icon: &XdgToplevelIconV1,
        request: xdg_toplevel_icon_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        let xdg_toplevel_icon_v1::Request::SetName { icon_name } = request else {
            return;
        };
        let mut wanted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if wanted.is_assigned {
            icon.post_error(
                xdg_toplevel_icon_v1::Error::Immutable,
                "the icon already belongs to a window",
            );
        } else {
            wanted.name = Some(icon_name);
        }
    }
}
