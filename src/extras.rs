use crate::focus::Focus;
use crate::state::{Client as Owner, State};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::background_effect::{
    BackgroundEffectSurfaceCachedState, Capability, ExtBackgroundEffectHandler,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::pointer_warp::PointerWarpHandler;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
};
use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};
use smithay::wayland::xdg_system_bell::XdgSystemBellHandler;
use smithay::wayland::xdg_toplevel_icon::{ToplevelIconCachedState, XdgToplevelIconHandler};
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagHandler;
use smithay::wayland::xwayland_keyboard_grab::XWaylandKeyboardGrabHandler;
use std::sync::Arc;

pub(crate) fn is_trusted(client: &Client) -> bool {
    client
        .get_data::<Owner>()
        .is_none_or(|owner| owner.sandbox.is_none())
}

pub(crate) fn wants_blur(surface: &WlSurface) -> Option<bool> {
    with_states(surface, |states| {
        if !states
            .cached_state
            .has::<BackgroundEffectSurfaceCachedState>()
        {
            return None;
        }
        let mut own = states
            .cached_state
            .get::<BackgroundEffectSurfaceCachedState>();
        let region = own.current().blur_region.as_ref();
        region.map(|region| !region.rects.is_empty())
    })
}

pub(crate) fn icon_of(surface: &WlSurface) -> Option<String> {
    with_states(surface, |states| {
        if !states.cached_state.has::<ToplevelIconCachedState>() {
            return None;
        }
        let mut own = states.cached_state.get::<ToplevelIconCachedState>();
        own.current().icon_name().map(str::to_owned)
    })
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, about: SecurityContext) {
        let app = about.app_id.unwrap_or_default();
        let added = self.handle.insert_source(source, move |stream, (), state| {
            let owner = Owner {
                sandbox: Some(app.clone()),
                ..Owner::default()
            };
            let display = &mut state.display;
            if let Err(error) = display.insert_client(stream, Arc::new(owner)) {
                eprintln!("zestwm: a program in a sandbox could not connect: {error}");
            }
        });
        if let Err(error) = added {
            eprintln!("zestwm: a sandbox could not be started: {error}");
        }
    }
}

impl XdgForeignHandler for State {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.protocols.foreign
    }
}

impl XdgToplevelIconHandler for State {}

impl XdgToplevelTagHandler for State {
    fn set_tag(&mut self, toplevel: XdgToplevel, tag: String) {
        let shell = &self.protocols.shell;
        let surface = shell
            .get_toplevel(&toplevel)
            .map(|own| own.wl_surface().clone());
        if let Some(surface) = surface {
            self.tags.insert(surface, tag);
        }
    }
}

impl XdgSystemBellHandler for State {
    fn ring(&mut self, _: Option<WlSurface>) {
        let command = self.config.keyboard.bell.clone();
        if !command.is_empty() {
            self.spawn(&["sh", "-c", &command]);
        }
    }
}

impl ExtBackgroundEffectHandler for State {
    fn capabilities(&self) -> Capability {
        Capability::Blur
    }
}

impl PointerWarpHandler for State {
    fn warp_pointer(
        &mut self,
        surface: WlSurface,
        _: WlPointer,
        to: Point<f64, Logical>,
        _: Serial,
    ) {
        let under = self.surface_under(self.pointer.current_location());
        let Some((_, origin)) = under.filter(|(under, _)| *under == surface) else {
            return;
        };
        let at = origin + to;
        let is_inside = self
            .surface_under(at)
            .is_some_and(|(under, _)| under == surface);
        if is_inside && self.drag.is_none() && self.picker.is_none() {
            self.warp(at);
        }
    }
}

impl XWaylandKeyboardGrabHandler for State {
    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<Focus> {
        if let Some(pane) = self.pane_of(surface) {
            return Some(Focus::Window(pane.window.clone()));
        }
        let mut unmanaged = self.unmanaged.iter();
        let own = unmanaged.find(|own| own.wl_surface().as_ref() == Some(surface));
        own.cloned().map(Focus::Unmanaged)
    }
}
