use crate::lens::Image;
use crate::monitors::Monitor;
use crate::picker::Drawn;
use crate::state::State;
use crate::text;
use crate::tree::Area;
use crate::windows::{Mode, Pane, surface_of};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::element::{Element as Drawable, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::backend::renderer::{Bind, ExportMem, ImportMem, Offscreen, Texture};
use smithay::desktop::PopupManager;
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::Layer;

type Surface = WaylandSurfaceRenderElement<GlesRenderer>;
type Pointer = MemoryRenderBufferRenderElement<GlesRenderer>;

pub const BACKGROUND: [f32; 4] = [0.02, 0.063, 0.075, 1.0];
const COVER: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub Element<=GlesRenderer>;
    Surface=Surface,
    Cropped=CropRenderElement<Surface>,
    Solid=SolidColorRenderElement,
    Picture=Picture,
    Pointer=Pointer,
}

pub struct Picture {
    id: Id,
    texture: GlesTexture,
    place: Point<i32, Physical>,
    is_opaque: bool,
}

impl Drawable for Picture {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.texture.size().to_f64())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        let size = self.texture.size();
        Rectangle::new(self.place, (size.w, size.h).into())
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.is_opaque
            .then(|| Rectangle::from_size(self.geometry(scale).size))
            .into_iter()
            .collect()
    }
}

impl RenderElement<GlesRenderer> for Picture {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        from: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let normal = Transform::Normal;
        frame.render_texture_from_to(
            &self.texture,
            from,
            to,
            damage,
            opaque,
            normal,
            1.0,
            None,
            &[],
        )
    }
}

fn load(renderer: &mut GlesRenderer, image: &Image) -> Result<GlesTexture, GlesError> {
    let size = (image.size.w, image.size.h).into();
    renderer.import_memory(&image.pixels, Fourcc::Abgr8888, size, false)
}

pub fn photograph(
    renderer: &mut GlesRenderer,
    scene: &[Element],
    background: [f32; 4],
    size: Size<i32, Physical>,
    scale: f64,
) -> Result<(Image, GlesTexture), String> {
    let area: Rectangle<i32, Buffer> = Rectangle::from_size((size.w, size.h).into());
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, area.size)
        .map_err(text)?;
    let copy = {
        let mut target = renderer.bind(&mut texture).map_err(text)?;
        OutputDamageTracker::new(size, scale, Transform::Normal)
            .render_output(renderer, &mut target, 0, scene, background)
            .map_err(text)?;
        renderer
            .copy_framebuffer(&target, area, Fourcc::Abgr8888)
            .map_err(text)?
    };
    let pixels = renderer.map_texture(&copy).map_err(text)?.to_vec();
    let image = Image::new(size, pixels).ok_or("the picture of the screen is not complete")?;
    Ok((image, texture))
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

#[derive(Clone, Copy)]
struct View {
    loc: Point<i32, Logical>,
    scale: f64,
}

impl View {
    fn of(monitor: &Monitor) -> Self {
        Self {
            loc: monitor.area.loc,
            scale: monitor.scale(),
        }
    }

    fn at(self, at: Point<i32, Logical>) -> Point<f64, Logical> {
        (at - self.loc).to_f64()
    }

    fn area(self, mut area: Area) -> Rectangle<i32, Physical> {
        area.loc -= self.loc;
        area.to_physical_precise_round(self.scale)
    }
}

fn draw_popups(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    origin: Point<i32, Logical>,
    view: View,
) -> Vec<Element> {
    PopupManager::popups_for_surface(surface)
        .flat_map(|(popup, offset)| {
            let at = view.at(origin + offset - popup.geometry().loc);
            let kind = Kind::Unspecified;
            draw_tree(renderer, popup.wl_surface(), at, view.scale, kind)
        })
        .map(Element::from)
        .collect()
}

fn draw_popups_of(renderer: &mut GlesRenderer, pane: &Pane, view: View) -> Vec<Element> {
    let origin = pane.origin() + pane.window.geometry().loc;
    surface_of(&pane.window)
        .map(|surface| draw_popups(renderer, &surface, origin, view))
        .unwrap_or_default()
}

fn draw_window(renderer: &mut GlesRenderer, pane: &Pane, view: View) -> Vec<Element> {
    let scale = view.scale;
    let mut elements = Vec::new();
    if let Some(surface) = surface_of(&pane.window) {
        let edge = view.area(pane.inside());
        let kind = if pane.is_fullscreen {
            Kind::ScanoutCandidate
        } else {
            Kind::Unspecified
        };
        elements.extend(
            draw_tree(renderer, &surface, view.at(pane.origin()), scale, kind)
                .into_iter()
                .filter_map(|element| CropRenderElement::from_element(element, scale, edge))
                .map(Element::from),
        );
    }
    if !pane.is_fullscreen {
        elements.extend(pane.sides().iter().zip(&pane.border).map(|(side, buffer)| {
            let at = view.area(*side).loc;
            SolidColorRenderElement::from_buffer(buffer, at, scale, 1.0, Kind::Unspecified).into()
        }));
    }
    elements
}

fn draw_panels(
    renderer: &mut GlesRenderer,
    monitor: &Monitor,
    layers: &[Layer],
    view: View,
) -> Vec<Element> {
    let mut elements = Vec::new();
    for (panel, loc) in layers.iter().flat_map(|layer| monitor.panels_on(*layer)) {
        let surface = panel.wl_surface();
        elements.extend(draw_popups(renderer, surface, monitor.area.loc + loc, view));
        let kind = Kind::Unspecified;
        let drawn = draw_tree(renderer, surface, loc.to_f64(), view.scale, kind);
        elements.extend(drawn.into_iter().map(Element::from));
    }
    elements
}

impl State {
    fn picker_elements(
        &self,
        renderer: &mut GlesRenderer,
        monitor: &Monitor,
    ) -> Option<Vec<Element>> {
        let picker = self.picker()?;
        let frozen = picker
            .frozen()
            .filter(|frozen| frozen.monitor == monitor.name)?;
        let texture = frozen.texture.clone()?;
        let Drawn { lens, label } = picker.draw(self.config.picker.size, monitor.scale())?;
        let above = label
            .into_iter()
            .chain([lens])
            .filter_map(|(place, image)| {
                let texture = load(renderer, &image)
                    .inspect_err(|error| eprintln!("zestwm: the colour picker: {error}"))
                    .ok()?;
                Some(Picture {
                    id: Id::new(),
                    texture,
                    place,
                    is_opaque: false,
                })
            });
        let mut elements: Vec<Element> = above.map(Element::from).collect();
        elements.push(
            Picture {
                id: frozen.id.clone(),
                texture,
                place: Point::default(),
                is_opaque: true,
            }
            .into(),
        );
        Some(elements)
    }

    pub fn elements(&self, renderer: &mut GlesRenderer, monitor: &Monitor) -> Vec<Element> {
        if let Some(elements) = self.picker_elements(renderer, monitor) {
            return elements;
        }
        let mut elements = if self.picker.is_some() {
            Vec::new()
        } else {
            self.cursor_elements(renderer, monitor)
        };
        elements.extend(self.scene(renderer, monitor));
        elements
    }

    fn cursor_elements(&self, renderer: &mut GlesRenderer, monitor: &Monitor) -> Vec<Element> {
        let scale = monitor.scale();
        let at = self.pointer_at;
        if !monitor.is_near(at) {
            return Vec::new();
        }
        let at = at - monitor.area.loc.to_f64();
        match &self.cursor {
            CursorImageStatus::Surface(surface) => {
                let at = at - hotspot(surface).to_f64();
                let drawn = draw_tree(renderer, surface, at, scale, Kind::Cursor);
                drawn.into_iter().map(Element::from).collect()
            }
            CursorImageStatus::Named(icon) if self.nested.is_none() => {
                let pointer = self.cursors.pointer(*icon, scale);
                let at = (at - pointer.tip).to_physical(scale);
                let kind = Kind::Cursor;
                let size = Some(pointer.size);
                let at = at.to_i32_round::<i32>().to_f64();
                Pointer::from_buffer(renderer, at, &pointer.buffer, None, None, size, kind)
                    .inspect_err(|error| eprintln!("zestwm: the pointer: {error}"))
                    .map(Element::from)
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn window_alone(
        &self,
        renderer: &mut GlesRenderer,
        pane: &Pane,
        scale: f64,
    ) -> Vec<Element> {
        let view = View {
            loc: pane.origin() + pane.window.geometry().loc,
            scale,
        };
        let mut elements = draw_popups_of(renderer, pane, view);
        if let Some(surface) = surface_of(&pane.window) {
            let at = view.at(pane.origin());
            let drawn = draw_tree(renderer, &surface, at, scale, Kind::Unspecified);
            elements.extend(drawn.into_iter().map(Element::from));
        }
        elements
    }

    pub fn scene(&self, renderer: &mut GlesRenderer, monitor: &Monitor) -> Vec<Element> {
        let view = View::of(monitor);
        let scale = view.scale;
        if let Some(lock) = &self.lock {
            let drawn = lock.screen_on(&monitor.name).map(|screen| {
                let at = Point::default();
                draw_tree(renderer, screen.wl_surface(), at, scale, Kind::Unspecified)
            });
            let cover = SolidColorRenderElement::new(
                monitor.cover.clone(),
                view.area(monitor.area),
                CommitCounter::default(),
                COVER,
                Kind::Unspecified,
            );
            let drawn = drawn.into_iter().flatten().map(Element::from);
            return drawn.chain([cover.into()]).collect();
        }
        let is_fullscreen = self.fullscreen_in(monitor.space).is_some();
        let mut elements = draw_panels(renderer, monitor, &[Layer::Overlay], view);
        for unmanaged in self.unmanaged.iter().rev() {
            let place = unmanaged.last_configure();
            if let Some(surface) = unmanaged.wl_surface()
                && place.overlaps(monitor.area)
            {
                let at = view.at(place.loc);
                let drawn = draw_tree(renderer, &surface, at, scale, Kind::Unspecified);
                elements.extend(drawn.into_iter().map(Element::from));
            }
        }
        if !is_fullscreen {
            elements.extend(draw_panels(renderer, monitor, &[Layer::Top], view));
        }
        let (above, below): (Vec<&Pane>, Vec<&Pane>) = self
            .front_to_back()
            .filter(|pane| {
                self.monitor_of(pane.space).name == monitor.name
                    || (!is_fullscreen
                        && !pane.is_fullscreen
                        && pane.mode == Mode::Floating
                        && pane.area.overlaps(monitor.area))
            })
            .partition(|pane| pane.mode == Mode::Floating && !pane.is_fullscreen);
        for pane in above {
            elements.extend(draw_popups_of(renderer, pane, view));
            elements.extend(draw_window(renderer, pane, view));
        }
        for pane in &below {
            elements.extend(draw_popups_of(renderer, pane, view));
        }
        for pane in &below {
            elements.extend(draw_window(renderer, pane, view));
        }
        if is_fullscreen {
            let backdrop = &monitor.backdrop;
            let kind = Kind::Unspecified;
            let element = SolidColorRenderElement::from_buffer(backdrop, (0, 0), scale, 1.0, kind);
            elements.push(element.into());
        } else {
            let layers = [Layer::Bottom, Layer::Background];
            elements.extend(draw_panels(renderer, monitor, &layers, view));
        }
        elements
    }
}
