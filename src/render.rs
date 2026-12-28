use crate::state::State;
use crate::windows::{Mode, Pane, surface_of};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::desktop::PopupManager;
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::with_states;

type Surface = WaylandSurfaceRenderElement<GlesRenderer>;

smithay::backend::renderer::element::render_elements! {
    pub Element<=GlesRenderer>;
    Surface=Surface,
    Cropped=CropRenderElement<Surface>,
    Solid=SolidColorRenderElement,
}

fn hotspot(surface: &WlSurface) -> Point<i32, Logical> {
    with_states(surface, |states| {
        let data = states.data_map.get::<CursorImageSurfaceData>()?;
        Some(data.lock().ok()?.hotspot)
    })
    .unwrap_or_default()
}

fn draw_tree(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    at: Point<f64, Logical>,
    scale: f64,
    kind: Kind,
) -> Vec<Surface> {
    let at = at.to_physical_precise_round(scale);
    render_elements_from_surface_tree(renderer, surface, at, scale, 1.0, kind)
}

fn draw_popups(renderer: &mut GlesRenderer, pane: &Pane, scale: f64) -> Vec<Element> {
    let Some(surface) = surface_of(&pane.window) else {
        return Vec::new();
    };
    let origin = pane.origin() + pane.window.geometry().loc;
    PopupManager::popups_for_surface(&surface)
        .flat_map(|(popup, offset)| {
            let at = (origin + offset - popup.geometry().loc).to_f64();
            draw_tree(renderer, popup.wl_surface(), at, scale, Kind::Unspecified)
        })
        .map(Element::from)
        .collect()
}

fn draw_window(renderer: &mut GlesRenderer, pane: &Pane, scale: f64) -> Vec<Element> {
    let mut elements = Vec::new();
    if let Some(surface) = surface_of(&pane.window) {
        let edge = pane.inside().to_physical_precise_round(scale);
        let kind = if pane.is_fullscreen {
            Kind::ScanoutCandidate
        } else {
            Kind::Unspecified
        };
        elements.extend(
            draw_tree(renderer, &surface, pane.origin().to_f64(), scale, kind)
                .into_iter()
                .filter_map(|element| CropRenderElement::from_element(element, scale, edge))
                .map(Element::from),
        );
    }
    if !pane.is_fullscreen {
        elements.extend(pane.sides().iter().zip(&pane.border).map(|(side, buffer)| {
            let at = side.loc.to_physical_precise_round(scale);
            SolidColorRenderElement::from_buffer(buffer, at, scale, 1.0, Kind::Unspecified).into()
        }));
    }
    elements
}

impl State {
    pub fn elements(&self, renderer: &mut GlesRenderer) -> Vec<Element> {
        let scale = self.scale();
        let mut elements = Vec::new();
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            let at = self.pointer.current_location() - hotspot(surface).to_f64();
            let drawn = draw_tree(renderer, surface, at, scale, Kind::Cursor);
            elements.extend(drawn.into_iter().map(Element::from));
        }
        for unmanaged in self.unmanaged.iter().rev() {
            if let Some(surface) = unmanaged.wl_surface() {
                let at = unmanaged.last_configure().loc.to_f64();
                let drawn = draw_tree(renderer, &surface, at, scale, Kind::Unspecified);
                elements.extend(drawn.into_iter().map(Element::from));
            }
        }
        let (above, below): (Vec<&Pane>, Vec<&Pane>) = self
            .front_to_back()
            .partition(|pane| pane.mode == Mode::Floating && !pane.is_fullscreen);
        for pane in above {
            elements.extend(draw_popups(renderer, pane, scale));
            elements.extend(draw_window(renderer, pane, scale));
        }
        for pane in &below {
            elements.extend(draw_popups(renderer, pane, scale));
        }
        for pane in &below {
            elements.extend(draw_window(renderer, pane, scale));
        }
        if self.fullscreen().is_some() {
            let element = SolidColorRenderElement::from_buffer(
                &self.backdrop,
                (0, 0),
                scale,
                1.0,
                Kind::Unspecified,
            );
            elements.push(element.into());
        }
        elements
    }
}
