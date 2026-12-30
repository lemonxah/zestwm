use crate::focus::Focus;
use crate::monitors::{Monitor, Name};
use crate::state::State;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{LayerSurface, PopupKind, WindowSurfaceType, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    ExclusiveZone, KeyboardInteractivity, Layer, LayerSurface as Role, LayerSurfaceData,
    WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;

fn is_shown(panel: &LayerSurface) -> bool {
    with_renderer_surface_state(panel.wl_surface(), |state| state.buffer().is_some())
        .unwrap_or(false)
}

fn wants_all_keys(panel: &LayerSurface) -> bool {
    panel.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
}

fn reserves_space(panel: &LayerSurface) -> bool {
    matches!(
        panel.cached_state().exclusive_zone,
        ExclusiveZone::Exclusive(_)
    )
}

impl Monitor {
    pub(crate) fn panels_on(&self, layer: Layer) -> Vec<(LayerSurface, Point<i32, Logical>)> {
        let map = layer_map_for_output(&self.output);
        map.layers_on(layer)
            .rev()
            .filter(|panel| is_shown(panel))
            .filter_map(|panel| Some((panel.clone(), map.layer_geometry(panel)?.loc)))
            .collect()
    }

    pub(crate) fn panels(&self) -> Vec<LayerSurface> {
        layer_map_for_output(&self.output)
            .layers()
            .cloned()
            .collect()
    }

    pub(crate) fn panel_under(
        &self,
        layer: Layer,
        at: Point<f64, Logical>,
        kinds: WindowSurfaceType,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.panels_on(layer).into_iter().find_map(|(panel, loc)| {
            let origin = self.area.loc + loc;
            let (surface, offset) = panel.surface_under(at - origin.to_f64(), kinds)?;
            Some((surface, (origin + offset).to_f64()))
        })
    }
}

impl State {
    pub(crate) fn panel_of(&self, surface: &WlSurface) -> Option<(LayerSurface, Name)> {
        self.monitors.iter().find_map(|monitor| {
            let map = layer_map_for_output(&monitor.output);
            let panel = map.layer_for_surface(surface, WindowSurfaceType::ALL)?;
            Some((panel.clone(), monitor.name.clone()))
        })
    }

    pub(crate) fn panel_with_keys(&self) -> Option<LayerSurface> {
        let above = [Layer::Overlay, Layer::Top];
        let exclusive = above.into_iter().find_map(|layer| {
            self.monitors.iter().find_map(|monitor| {
                let panels = monitor.panels_on(layer).into_iter();
                panels.map(|(panel, _)| panel).find(wants_all_keys)
            })
        });
        exclusive.or_else(|| {
            self.panel
                .clone()
                .filter(|panel| panel.alive() && is_shown(panel))
                .filter(LayerSurface::can_receive_keyboard_focus)
        })
    }

    fn panel_below_pointer(&self) -> Option<LayerSurface> {
        let monitor = self.monitor_at(self.pointer_at);
        let (surface, _) = self.panel_above(monitor, self.pointer_at)?;
        let (panel, _) = self.panel_of(&surface)?;
        let can_close = panel.can_receive_keyboard_focus() && !reserves_space(&panel);
        can_close.then_some(panel)
    }

    pub(crate) fn close_panel(&self) -> bool {
        let below = || self.panel_below_pointer();
        let Some(panel) = self.panel_with_keys().or_else(below) else {
            return false;
        };
        if !reserves_space(&panel) {
            panel.layer_surface().send_close();
        }
        true
    }

    pub(crate) fn commit_panel(&mut self, surface: &WlSurface) -> bool {
        let Some((panel, name)) = self.panel_of(surface) else {
            return false;
        };
        let Some(monitor) = self.monitor_named(&name) else {
            return false;
        };
        let is_introduced = with_states(panel.wl_surface(), |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .and_then(|data| Some(data.lock().ok()?.initial_configure_sent))
                .unwrap_or(false)
        });
        let output = monitor.output.clone();
        let free = monitor.free_area();
        layer_map_for_output(&output).arrange();
        if !is_introduced {
            self.set_scale_of(panel.wl_surface(), &output);
            panel.layer_surface().send_configure();
        }
        panel.with_surfaces(|surface, _| output.enter(surface));
        let is_changed = self
            .monitor_named(&name)
            .is_some_and(|monitor| monitor.free_area() != free);
        if is_changed {
            self.arrange();
        }
        self.redraw_monitor(&name);
        let shown = is_shown(&panel);
        let was_shown = self.shown_panels.contains(&panel);
        if shown && !was_shown {
            self.shown_panels.push(panel.clone());
            self.show_panel(&panel);
            let is_above = matches!(panel.layer(), Layer::Top | Layer::Overlay);
            if is_above && panel.can_receive_keyboard_focus() {
                self.panel = Some(panel);
            }
        } else if !shown && was_shown {
            self.shown_panels.retain(|known| *known != panel);
            self.hide_panel(&panel);
        }
        if shown != was_shown {
            self.is_pointer_stale = true;
        }
        let has_keys = self.keyboard.current_focus();
        let wanted = self.panel_with_keys().map(Focus::Panel);
        if wanted.is_some() && has_keys != wanted
            || wanted.is_none() && matches!(has_keys, Some(Focus::Panel(_)))
        {
            self.give_keys();
        }
        true
    }

    fn output_wanted(&self, wanted: Option<&WlOutput>) -> Output {
        wanted
            .and_then(Output::from_resource)
            .filter(|output| self.monitor_with(output).is_some())
            .unwrap_or_else(|| self.active_monitor().output.clone())
    }
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.protocols.panels
    }

    fn new_layer_surface(
        &mut self,
        surface: Role,
        output: Option<WlOutput>,
        _: Layer,
        namespace: String,
    ) {
        let output = self.output_wanted(output.as_ref());
        let panel = LayerSurface::new(surface, namespace);
        if let Err(error) = layer_map_for_output(&output).map_layer(&panel) {
            eprintln!("zestwm: a panel is not shown: {error}");
        }
    }

    fn new_popup(&mut self, _: Role, popup: PopupSurface) {
        self.keep_on_screen(&popup);
        let _ = self.popups.track_popup(PopupKind::Xdg(popup));
    }

    fn layer_destroyed(&mut self, surface: Role) {
        let found = self.monitors.iter().find_map(|monitor| {
            let map = layer_map_for_output(&monitor.output);
            let mut panels = map.layers();
            let panel = panels.find(|panel| *panel.layer_surface() == surface)?;
            Some((panel.clone(), monitor.output.clone()))
        });
        let Some((panel, output)) = found else {
            return;
        };
        self.hide_panel(&panel);
        layer_map_for_output(&output).unmap_layer(&panel);
        self.shown_panels.retain(|known| *known != panel);
        if self.panel.as_ref() == Some(&panel) {
            self.panel = None;
        }
        self.arrange();
        self.is_pointer_stale = true;
        self.give_keys();
    }
}
