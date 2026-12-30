use crate::bars::{Bar, Button, parts};
use crate::blur::Amount;
use crate::colour::lights_of;
use crate::config::{Opening, colour};
use crate::effects::{
    Cloth, Effects, Haze, Inner, Light, Piece, Shade, Shaded, Shape, Shaped, Snapshot, Strip,
};
use crate::extras::wants_blur;
use crate::hdr::{Glow, Sheet};
use crate::lens::Image;
use crate::looks::{Ghost, Origin, Ring, Spot, Stance, grown, growth, is_see_through};
use crate::monitors::Monitor;
use crate::picker::Drawn;
use crate::state::State;
use crate::tabs::marks_above;
use crate::text;
use crate::titles::{Sign, Wanted, changes, texture};
use crate::tree::Area;
use crate::windows::{Pane, surface_of};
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
use smithay::desktop::{LayerSurface, PopupManager};
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::Layer;
use std::rc::Rc;

type Surface = WaylandSurfaceRenderElement<GlesRenderer>;
type Pointer = MemoryRenderBufferRenderElement<GlesRenderer>;

pub const BACKGROUND: [f32; 4] = [0.02, 0.063, 0.075, 1.0];
const COVER: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const CLOTH_SPARE: i32 = 12;
const CLEAR: [f32; 4] = [0.0; 4];
const HAZE_IN_WINDOWS: f32 = 0.06;
const NOWHERE: f64 = 100_000.0;
const HAZE_IN_PANELS: f32 = 0.2;
const PADDING: f64 = 10.0;
const RED: [u8; 3] = [196, 43, 28];

smithay::backend::renderer::element::render_elements! {
    pub Element<=GlesRenderer>;
    Surface=Surface,
    Cropped=CropRenderElement<Surface>,
    Solid=SolidColorRenderElement,
    Picture=Picture,
    Pointer=Pointer,
    Shaped=Shaped,
    Shaded=Shaded,
    Snapshot=Snapshot,
    Strip=Strip,
    Cloth=Cloth,
    Sheet=Sheet,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Viewer {
    Screen,
    Picture,
    Preview(Option<i32>),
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

fn draw_onto(
    renderer: &mut GlesRenderer,
    texture: &mut GlesTexture,
    scene: &[Element],
    background: [f32; 4],
    size: Size<i32, Physical>,
    scale: f64,
) -> Result<(), String> {
    let mut target = renderer.bind(texture).map_err(text)?;
    OutputDamageTracker::new(size, scale, Transform::Normal)
        .render_output(renderer, &mut target, 0, scene, background)
        .map(drop)
        .map_err(text)
}

fn draw_destroyed(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    at: Point<f64, Logical>,
    scale: f64,
) -> Option<Surface> {
    let at = at.to_physical_precise_round::<_, i32>(scale).to_f64();
    with_states(surface, |states| {
        Surface::from_surface(renderer, surface, states, at, 1.0, Kind::Unspecified)
    })
    .ok()
    .flatten()
}

pub(crate) fn paint_picture(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    start: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
) -> Result<Option<GlesTexture>, String> {
    let at = Point::<i32, Logical>::default() - start;
    let kind = Kind::Unspecified;
    let mut drawn = draw_tree(renderer, surface, at.to_f64(), scale, 1.0, kind);
    if drawn.is_empty() {
        drawn.extend(draw_destroyed(renderer, surface, at.to_f64(), scale));
    }
    let size: Size<i32, Physical> = size.to_physical_precise_round(scale);
    if drawn.is_empty() || size.is_empty() {
        return Ok(None);
    }
    let scene = in_usual_light(renderer, surface, drawn, scale);
    let mut texture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .map_err(text)?;
    draw_onto(renderer, &mut texture, &scene, CLEAR, size, scale)?;
    Ok(Some(texture))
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
    draw_onto(renderer, &mut texture, scene, background, size, scale)?;
    let copy = {
        let target = renderer.bind(&mut texture).map_err(text)?;
        renderer
            .copy_framebuffer(&target, area, Fourcc::Abgr8888)
            .map_err(text)?
    };
    let pixels = renderer.map_texture(&copy).map_err(text)?.to_vec();
    let image = Image::new(size, pixels).ok_or("the picture of the screen is not complete")?;
    Ok((image, texture))
}

fn light_for(lights: &[(Id, Light)], id: &Id) -> Option<Light> {
    let mut known = lights.iter();
    known.find(|(own, _)| own == id).map(|(_, light)| *light)
}

fn in_usual_light(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    drawn: Vec<Surface>,
    scale: f64,
) -> Vec<Element> {
    let lights = lights_of(surface, None, false);
    let effects = Effects::of(renderer).filter(|_| !lights.is_empty());
    let Some(effects) = effects else {
        return drawn.into_iter().map(Element::from).collect();
    };
    let change = |element: Surface| {
        let Some(light) = light_for(&lights, element.id()) else {
            return Some(Element::from(element));
        };
        let area = element.geometry(scale.into());
        Some(Element::from(Shaped {
            effects: effects.clone(),
            inner: Inner::from_element(element, scale, area)?,
            from: area.to_f64(),
            to: area.to_f64(),
            shape: Shape {
                area: area.to_f64(),
                radius: 0.0,
            },
            haze: None,
            light: Some(light),
        }))
    };
    drawn.into_iter().filter_map(change).collect()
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
    alpha: f32,
    kind: Kind,
) -> Vec<Surface> {
    let at = at.to_physical_precise_round(scale);
    render_elements_from_surface_tree(renderer, surface, at, scale, alpha, kind)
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

    fn area(self, area: Area) -> Rectangle<i32, Physical> {
        self.spot(area.to_f64())
    }

    fn spot(self, mut area: Spot) -> Rectangle<i32, Physical> {
        area.loc -= self.loc.to_f64();
        area.to_physical_precise_round(self.scale)
    }
}

struct Brush {
    view: View,
    effects: Option<Rc<Effects>>,
    glow: Option<Glow>,
    is_on_cloth: bool,
}

impl Brush {
    fn moved(&self, by: Point<i32, Logical>) -> Self {
        Self {
            view: View {
                loc: self.view.loc - by,
                scale: self.view.scale,
            },
            effects: self.effects.clone(),
            glow: self.glow,
            is_on_cloth: self.is_on_cloth,
        }
    }
}

struct Frame<'a> {
    place: Spot,
    thickness: f64,
    ring: Ring,
    glow: f64,
    alpha: f64,
    part: f64,
    is_solid: bool,
    ids: [&'a Id; 3],
}

struct Painter<'a> {
    renderer: &'a mut GlesRenderer,
    pieces: Vec<Piece>,
}

impl Painter<'_> {
    fn put(&mut self, wanted: Wanted, area: Rectangle<i32, Physical>, alpha: f64) {
        if alpha > 0.0
            && !area.is_empty()
            && let Some(texture) = texture(self.renderer, wanted)
        {
            self.pieces.push(Piece {
                texture,
                area,
                alpha: short(alpha),
            });
        }
    }

    fn size_of(&mut self, wanted: &Wanted) -> Option<Size<i32, Buffer>> {
        texture(self.renderer, wanted.clone()).map(|texture| texture.size())
    }
}

struct Titled<'a> {
    bar: &'a Bar,
    id: &'a Id,
    shape: Shape,
    glow: f64,
    haze: Option<Haze>,
    alpha: f64,
}

struct Framed {
    hole: Rectangle<i32, Physical>,
    radius: f64,
    border: Option<Element>,
    shadows: Vec<Element>,
}

#[derive(Default)]
struct Layers {
    above: Vec<Element>,
    raised: Vec<Element>,
    floating: Vec<Element>,
    popups: Vec<Element>,
    tiled: Vec<Element>,
    shadows: Vec<Element>,
}

fn shrunk(place: Spot, by: f64) -> Spot {
    let size = (
        (place.size.w - 2.0 * by).max(1.0),
        (place.size.h - 2.0 * by).max(1.0),
    );
    Spot::new(place.loc + Point::from((by, by)), size.into())
}

fn split_at_bar(
    whole: Rectangle<i32, Physical>,
    bar: i32,
) -> (Rectangle<i32, Physical>, Rectangle<i32, Physical>) {
    let bar = bar.clamp(0, (whole.size.h - 1).max(0));
    let above = Rectangle::new(whole.loc, (whole.size.w, bar).into());
    let below = Rectangle::new(
        whole.loc + Point::from((0, bar)),
        (whole.size.w, whole.size.h - bar).into(),
    );
    (above, below)
}

#[allow(clippy::cast_possible_truncation)]
fn rounded(length: f64) -> i32 {
    length.round() as i32
}

fn flat(place: Spot) -> Rectangle<i32, Physical> {
    let end = place.loc + place.size.to_point();
    Rectangle::from_extremities(
        (rounded(place.loc.x), rounded(place.loc.y)),
        (rounded(end.x), rounded(end.y)),
    )
}

fn dyed(text: &str) -> [u8; 3] {
    let [red, green, blue, _] = colour(text).unwrap_or(COVER);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let part = |part: f32| (part * 255.0).round() as u8;
    [part(red), part(green), part(blue)]
}

#[allow(clippy::cast_possible_truncation)]
fn short(number: f64) -> f32 {
    number as f32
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
            draw_tree(renderer, popup.wl_surface(), at, view.scale, 1.0, kind)
        })
        .map(Element::from)
        .collect()
}

fn draw_popups_of(
    renderer: &mut GlesRenderer,
    pane: &Pane,
    mut view: View,
    by: Stance,
) -> Vec<Element> {
    view.loc -= by.offset.to_i32_round();
    let origin = pane.origin() + pane.window.geometry().loc;
    surface_of(&pane.window)
        .map(|surface| draw_popups(renderer, &surface, origin, view))
        .unwrap_or_default()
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

    pub fn elements(
        &self,
        renderer: &mut GlesRenderer,
        monitor: &Monitor,
        viewer: Viewer,
    ) -> Vec<Element> {
        if let Some(elements) = self.picker_elements(renderer, monitor) {
            return elements;
        }
        let mut elements = if self.picker.is_some() {
            Vec::new()
        } else {
            let mut elements = self.cursor_elements(renderer, monitor);
            elements.extend(self.carried_elements(renderer, monitor));
            elements
        };
        elements.extend(self.scene(renderer, monitor, viewer));
        elements
    }

    fn carried_elements(&self, renderer: &mut GlesRenderer, monitor: &Monitor) -> Vec<Element> {
        let Some((surface, at)) = self.picture_carried() else {
            return Vec::new();
        };
        let at = at - monitor.area.loc.to_f64();
        let kind = Kind::Unspecified;
        let drawn = draw_tree(renderer, surface, at, monitor.scale(), 1.0, kind);
        drawn.into_iter().map(Element::from).collect()
    }

    fn cursor_elements(&self, renderer: &mut GlesRenderer, monitor: &Monitor) -> Vec<Element> {
        if !monitor.is_near(self.pointer_at) {
            return Vec::new();
        }
        self.cursor_in(renderer, View::of(monitor))
    }

    fn cursor_in(&self, renderer: &mut GlesRenderer, view: View) -> Vec<Element> {
        if self.fingers.hide_pointer {
            return Vec::new();
        }
        let scale = view.scale;
        let at = self.pointer_at - view.loc.to_f64();
        match &self.cursor {
            CursorImageStatus::Surface(surface) => {
                let at = at - hotspot(surface).to_f64();
                let drawn = draw_tree(renderer, surface, at, scale, 1.0, Kind::Cursor);
                drawn.into_iter().map(Element::from).collect()
            }
            CursorImageStatus::Named(icon) if self.nested.is_none() => {
                let pointer = self.cursors.pointer(*icon, scale);
                let (pointer, _) = pointer.at(self.moment);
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

    pub(crate) fn window_alone(
        &self,
        renderer: &mut GlesRenderer,
        pane: &Pane,
        scale: f64,
        has_pointer: bool,
    ) -> Vec<Element> {
        let view = View {
            loc: pane.origin() + pane.window.geometry().loc,
            scale,
        };
        let stance = Stance::still(pane.space);
        let is_under_pointer = self.window_under(self.pointer_at) == Some(&pane.window);
        let mut elements = if has_pointer && is_under_pointer {
            self.cursor_in(renderer, view)
        } else {
            Vec::new()
        };
        elements.extend(draw_popups_of(renderer, pane, view, stance));
        if let Some(surface) = surface_of(&pane.window) {
            let at = view.at(pane.origin());
            let drawn = draw_tree(renderer, &surface, at, scale, 1.0, Kind::Unspecified);
            elements.extend(in_usual_light(renderer, &surface, drawn, scale));
        }
        elements
    }

    fn haze(&self, brush: &Brush, from: f32, alpha: f64) -> Option<Haze> {
        let effects = brush.effects.as_ref()?;
        effects.can_blur().then(|| Haze {
            amount: Amount::of(&self.config.blur),
            from,
            presence: short(alpha),
        })
    }

    fn frame(&self, brush: &Brush, frame: Frame<'_>) -> Framed {
        let (view, scale) = (brush.view, brush.view.scale);
        let border = frame.thickness * frame.part;
        let area = view.spot(frame.place).to_f64();
        let hole = view.spot(shrunk(frame.place, border));
        let radius = f64::from(self.config.windows.rounding) * scale * frame.part;
        let outer = if radius > 0.0 {
            radius + border * scale
        } else {
            0.0
        };
        let shape = Shape {
            area,
            radius: outer,
        };
        let shade = |id: &Id, shade: Shade, ring: Ring, alpha: f64| {
            let effects = brush.effects.clone()?;
            Some(Element::from(Shaded {
                effects,
                id: id.clone(),
                shade,
                shape,
                ring,
                alpha: short(alpha),
            }))
        };
        let below = f64::from(u8::from(frame.is_solid && frame.alpha >= 1.0));
        let ring = Shade::Border {
            hole: Rectangle::new(
                hole.loc.to_f64() + Point::from((below, below)),
                hole.size.to_f64() - Size::from((2.0 * below, 2.0 * below)),
            ),
            inner: (radius - below).max(0.0),
            angle: f64::from(self.config.gradient.angle).to_radians(),
        };
        let (shadow, glow) = (&self.config.shadow, &self.config.glow);
        let around = |id: &Id, text: &str, opacity: i32, size: [i32; 2], alpha: f64| {
            let mut shown = colour(text).unwrap_or(COVER);
            shown[3] = short(f64::from(opacity) / 100.0);
            let cast = Shade::Shadow {
                range: f64::from(size[0]) * scale,
                power: size[1].into(),
            };
            (alpha > 0.0)
                .then(|| shade(id, cast, [shown; 3], alpha))
                .flatten()
        };
        let alpha = frame.alpha * frame.part;
        let halo = glow.enabled.then(|| {
            let size = [glow.range, glow.falloff];
            around(
                frame.ids[2],
                &glow.colour,
                glow.opacity,
                size,
                alpha * frame.glow,
            )
        });
        let cast = shadow.enabled.then(|| {
            let size = [shadow.range, shadow.falloff];
            around(frame.ids[1], &shadow.colour, shadow.opacity, size, alpha)
        });
        Framed {
            hole,
            radius,
            border: (border > 0.0)
                .then(|| shade(frame.ids[0], ring, frame.ring, frame.alpha))
                .flatten(),
            shadows: halo.into_iter().chain(cast).flatten().collect(),
        }
    }

    fn haze_below(
        &self,
        brush: &Brush,
        pane: &Pane,
        surface: &WlSurface,
        alpha: f64,
    ) -> Option<Haze> {
        let wanted = pane.rule.blur.or_else(|| wants_blur(surface));
        let is_blurred = !pane.is_fullscreen && wanted.unwrap_or(self.config.blur.windows);
        is_blurred
            .then(|| self.haze(brush, HAZE_IN_WINDOWS, alpha))
            .flatten()
    }

    fn draw_wobbling(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        pane: &Pane,
        stance: Stance,
    ) -> Option<(Vec<Element>, Vec<Element>)> {
        let wobble = pane.look.wobble.as_ref().filter(|own| !own.is_flat())?;
        let effects = brush.effects.clone()?;
        let surface = surface_of(&pane.window)?;
        let (view, scale) = (brush.view, brush.view.scale);
        let mut place = pane.look.place.at(self.moment);
        place.loc += stance.offset;
        let spare = CLOTH_SPARE + self.config.shadow.range.max(self.config.glow.range);
        let start = place.loc.to_i32_floor::<i32>() - Point::from((spare, spare));
        let end = place.loc + place.size.to_point();
        let end = end.to_i32_ceil::<i32>() + Point::from((spare, spare));
        let size = (end - start).to_size().to_f64().to_physical(scale);
        let size: Size<i32, Physical> = size.to_i32_ceil();
        let own = Brush {
            view: View { loc: start, scale },
            effects: brush.effects.clone(),
            glow: brush.glow,
            is_on_cloth: true,
        };
        let (window, shadows) = self.draw_window(renderer, &own, pane, stance);
        let rest = Rectangle::new(
            (place.loc - view.loc.to_f64()).to_physical(scale),
            place.size.to_physical(scale),
        );
        let cloth: Point<i32, Physical> = view.at(start).to_physical_precise_round(scale);
        let cloth = Rectangle::new(cloth, size).to_f64();
        let format = if brush.glow.is_some() {
            Fourcc::Abgr16161616f
        } else {
            Fourcc::Abgr8888
        };
        let is_solid = pane.look.opacity.at(self.moment) >= 1.0 && !is_see_through(&surface);
        let alpha = pane.look.opening.at(self.moment).clamp(0.0, 1.0) * stance.alpha;
        let haze = self.haze_below(brush, pane, &surface, alpha);
        let drawn = wobble.drawn.get() + 1;
        wobble.drawn.set(drawn);
        let mut painted = |at: usize, scene: &[Element], haze: Option<Haze>| -> Option<Element> {
            let mut texture = match wobble.known_cloth(at, (size.w, size.h).into(), format) {
                Some(texture) => texture,
                None => renderer
                    .create_buffer(format, (size.w, size.h).into())
                    .ok()?,
            };
            draw_onto(renderer, &mut texture, scene, CLEAR, size, scale).ok()?;
            wobble.keep_cloth(at, texture.clone());
            let pulls = wobble.pulls().map(|pull| pull.map(|part| part * scale));
            Some(Element::from(Cloth {
                effects: effects.clone(),
                id: wobble.ids[at].clone(),
                drawn,
                texture,
                rest,
                cloth,
                pulls,
                haze,
            }))
        };
        let window = painted(0, &window, haze.filter(|_| !is_solid))?;
        let has_shadows = !shadows.is_empty();
        let shadows = has_shadows.then(|| painted(1, &shadows, None)).flatten();
        Some((vec![window], shadows.into_iter().collect()))
    }

    fn draw_window(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        pane: &Pane,
        stance: Stance,
    ) -> (Vec<Element>, Vec<Element>) {
        let Some(surface) = surface_of(&pane.window) else {
            return (Vec::new(), Vec::new());
        };
        let (view, scale, now) = (brush.view, brush.view.scale, self.moment);
        let look = &pane.look;
        let opening = look.opening.at(now);
        let part = look.frame.at(now).clamp(0.0, 1.0);
        let mut place = look.place.at(now);
        if self.config.animations.windows == Opening::Grow {
            place = grown(place, growth(opening));
        }
        place.loc += stance.offset;
        let alpha = opening.clamp(0.0, 1.0) * stance.alpha;
        let own = 1.0 + (look.opacity.at(now) - 1.0) * part;
        let is_solid = own >= 1.0 && !is_see_through(&surface);
        let framed = self.frame(
            brush,
            Frame {
                place,
                thickness: pane.thickness.into(),
                ring: look.ring.at(now),
                glow: look.glow.at(now),
                alpha,
                part,
                is_solid,
                ids: [&look.border, &look.shadow, &look.halo],
            },
        );
        let is_still = !look.changes_shape(now) && stance.is_still();
        let (wanted, drawn) = (pane.inside(), pane.drawn_size());
        let (from, origin) = if is_still || drawn == wanted.size {
            (wanted, pane.origin())
        } else {
            let origin = wanted.loc - pane.window.geometry().loc;
            (Area::new(wanted.loc, drawn), origin)
        };
        let is_covering = pane.is_fullscreen && is_still;
        let bar = self.look_of_bar(pane);
        let height = bar.as_ref().map_or(0.0, |bar| bar.height * part);
        let kind = if is_covering {
            Kind::ScanoutCandidate
        } else {
            Kind::Unspecified
        };
        let edge = view.area(from);
        let (whole, to) = if is_still {
            let above = edge.loc - view.area(pane.framed()).loc;
            let mut whole = edge;
            whole.loc.y -= above.y;
            whole.size.h += above.y;
            (whole, edge)
        } else {
            let height = (height * scale).round();
            (framed.hole, split_at_bar(framed.hole, rounded(height)).1)
        };
        let haze = self
            .haze_below(brush, pane, &surface, alpha)
            .filter(|_| !is_solid && !brush.is_on_cloth);
        let shape = Shape {
            area: whole.to_f64(),
            radius: framed.radius,
        };
        let root = Id::from_wayland_resource(&surface);
        let is_kept = brush.glow.is_some() && pane.is_fullscreen;
        let lights = lights_of(&surface, brush.glow, is_kept);
        let at = view.at(origin);
        let drawn = draw_tree(renderer, &surface, at, scale, short(own * alpha), kind);
        let mut elements: Vec<Element> = drawn
            .into_iter()
            .filter_map(|element| Inner::from_element(element, scale, edge))
            .map(|inner| {
                let haze = haze.filter(|_| *inner.id() == root);
                let light = light_for(&lights, inner.id());
                let is_plain =
                    shape.radius <= 0.0 && haze.is_none() && light.is_none() && edge == to;
                match &brush.effects {
                    Some(effects) if !is_plain => Element::from(Shaped {
                        effects: effects.clone(),
                        inner,
                        from: edge.to_f64(),
                        to: to.to_f64(),
                        shape,
                        haze,
                        light,
                    }),
                    _ => inner.into(),
                }
            })
            .collect();
        let titled = bar.as_ref().map(|bar| Titled {
            bar,
            id: &look.bar,
            shape,
            glow: look.glow.at(now),
            haze,
            alpha: own * alpha,
        });
        let above = split_at_bar(whole, whole.size.h - to.size.h).0;
        elements.extend(titled.and_then(|titled| self.draw_bar(renderer, brush, above, titled)));
        elements.extend(framed.border);
        let marks = self.draw_marks(brush, pane, place, alpha * part);
        elements.splice(0..0, marks);
        (elements, framed.shadows)
    }

    fn draw_bar(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        area: Rectangle<i32, Physical>,
        titled: Titled<'_>,
    ) -> Option<Element> {
        let effects = brush.effects.clone().filter(|_| !area.is_empty())?;
        let (own, bar, scale) = (&self.config.bars, titled.bar, brush.view.scale);
        let glow = titled.glow.clamp(0.0, 1.0);
        let whole = Spot::new(
            (f64::from(area.loc.x), f64::from(area.loc.y)).into(),
            (f64::from(area.size.w), f64::from(area.size.h)).into(),
        );
        let (rows, buttons) = parts(whole, bar.rows.len(), bar.has_buttons, bar.side);
        let [active, inactive] = [&own.active, &own.inactive].map(|text| dyed(text));
        let [text, quiet] = [&own.text, &own.inactive_text].map(|text| dyed(text));
        let has_rows = bar.rows.len() > 1;
        let mut painter = Painter {
            renderer,
            pieces: Vec::new(),
        };
        painter.put(Wanted::Fill(inactive), area, 1.0);
        if !has_rows {
            painter.put(Wanted::Fill(active), area, glow);
        }
        let line = scale.round().max(1.0);
        let fonts = changes();
        for (at, (row, place)) in bar.rows.iter().zip(rows).enumerate() {
            let place = flat(place);
            if has_rows && row.is_shown {
                painter.put(Wanted::Fill(active), place, 0.4 + 0.6 * glow);
            }
            let is_beside_shown = row.is_shown
                || at
                    .checked_sub(1)
                    .is_some_and(|before| bar.rows[before].is_shown);
            if at > 0 && !is_beside_shown {
                let inset = place.size.h / 4;
                let area = Rectangle::new(
                    place.loc + Point::from((0, inset)),
                    (rounded(line), place.size.h - 2 * inset).into(),
                );
                painter.put(Wanted::Fill(quiet), area, 0.35);
            }
            let bright = if row.is_shown { glow } else { 0.0 };
            for (colour, alpha) in [(quiet, 1.0 - bright), (text, bright)] {
                let title = Wanted::Title {
                    text: row.title.clone(),
                    colour,
                    height: place.size.h,
                    width: place.size.w - rounded(PADDING * scale) * 2,
                    fonts,
                };
                let Some(size) = painter.size_of(&title) else {
                    continue;
                };
                let start = place.loc + Point::from(((place.size.w - size.w) / 2, 0));
                painter.put(title, Rectangle::new(start, (size.w, size.h).into()), alpha);
            }
        }
        for (button, place) in buttons {
            let place = flat(place);
            let is_over = bar.over == Some(button);
            let is_close = button == Button::Close;
            if is_over {
                let (plate, alpha) = if is_close { (RED, 1.0) } else { (text, 0.18) };
                painter.put(Wanted::Sign(Sign::Plate, plate, place.size.h), place, alpha);
            }
            let sign = Sign::of(button, bar.is_large);
            let bright = if is_over { 1.0 } else { glow };
            for (colour, alpha) in [(quiet, 1.0 - bright), (text, bright)] {
                painter.put(Wanted::Sign(sign, colour, place.size.h), place, alpha);
            }
        }
        Some(Element::from(Strip {
            effects,
            id: titled.id.clone(),
            pieces: painter.pieces,
            area,
            shape: titled.shape,
            haze: titled.haze,
            alpha: short(titled.alpha),
        }))
    }

    fn draw_marks(&self, brush: &Brush, pane: &Pane, place: Spot, alpha: f64) -> Vec<Element> {
        let tabs = self.tabs_of(pane);
        let has_marks = tabs.len() > 1 && pane.bar == 0;
        let Some(effects) = brush.effects.as_ref().filter(|_| has_marks) else {
            return Vec::new();
        };
        let (windows, scale) = (&self.config.windows, brush.view.scale);
        let highest = f64::from(self.monitor_of(pane.space).area.loc.y);
        let marks = marks_above(place, tabs.len(), highest);
        let drawn = tabs.iter().zip(marks).map(|(tab, mark)| {
            let is_own = tab.window == pane.window;
            let shown = if is_own {
                &windows.active
            } else {
                &windows.inactive
            };
            let area = brush.view.spot(mark).to_f64();
            let far = Rectangle::new((-NOWHERE, -NOWHERE).into(), (1.0, 1.0).into());
            Element::from(Shaded {
                effects: effects.clone(),
                id: tab.mark.clone(),
                shade: Shade::Border {
                    hole: far,
                    inner: 0.0,
                    angle: 0.0,
                },
                shape: Shape {
                    area,
                    radius: mark.size.h * scale / 2.0,
                },
                ring: [colour(shown).unwrap_or(COVER); 3],
                alpha: short(alpha),
            })
        });
        drawn.collect()
    }

    fn draw_ghost(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        ghost: &Ghost,
        stance: Stance,
    ) -> (Vec<Element>, Vec<Element>) {
        let Some(effects) = brush.effects.clone() else {
            return (Vec::new(), Vec::new());
        };
        let left = ghost.fading.at(self.moment);
        let mut place = ghost.place;
        let (thickness, ring, glow, part) = match ghost.origin {
            Origin::Window {
                thickness,
                ring,
                glow,
                frame,
                grows,
                ..
            } => {
                if grows {
                    place = grown(place, growth(left));
                }
                (thickness, ring, glow, frame)
            }
            Origin::Panel(_) => (0.0, [CLEAR; 3], 0.0, 0.0),
        };
        place.loc += stance.offset;
        let alpha = left.clamp(0.0, 1.0) * stance.alpha;
        let is_panel = matches!(ghost.origin, Origin::Panel(_));
        let framed = self.frame(
            brush,
            Frame {
                place,
                thickness,
                ring,
                glow,
                alpha,
                part,
                is_solid: false,
                ids: [&ghost.border, &ghost.shadow, &ghost.halo],
            },
        );
        let (is_blurred, from) = if is_panel {
            (self.config.blur.panels, HAZE_IN_PANELS)
        } else {
            (self.config.blur.windows && part > 0.0, HAZE_IN_WINDOWS)
        };
        let is_clear = ghost.is_see_through || ghost.opacity < 1.0;
        let shape = Shape {
            area: framed.hole.to_f64(),
            radius: framed.radius,
        };
        let haze = (is_blurred && is_clear)
            .then(|| self.haze(brush, from, alpha))
            .flatten();
        let bar = ghost.bar.as_ref().filter(|_| part > 0.0);
        let height = bar.map_or(0.0, |bar| bar.height * part * brush.view.scale);
        let (above, below) = split_at_bar(framed.hole, rounded(height));
        let snapshot = Snapshot {
            effects,
            id: ghost.id.clone(),
            texture: ghost.texture.clone(),
            area: below,
            shape,
            haze,
            alpha: short(ghost.opacity * alpha),
        };
        let mut elements = vec![snapshot.into()];
        let titled = bar.map(|bar| Titled {
            bar,
            id: &ghost.title,
            shape,
            glow,
            haze,
            alpha: ghost.opacity * alpha,
        });
        elements.extend(titled.and_then(|titled| self.draw_bar(renderer, brush, above, titled)));
        elements.extend(framed.border);
        (elements, framed.shadows)
    }

    fn draw_panel(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        panel: &LayerSurface,
        loc: Point<i32, Logical>,
    ) -> Vec<Element> {
        let (surface, scale) = (panel.wl_surface(), brush.view.scale);
        let alpha = self.opening_of(panel);
        let is_blurred = wants_blur(surface).unwrap_or(self.config.blur.panels)
            && matches!(panel.layer(), Layer::Top | Layer::Overlay)
            && !self.config.panels.is_plain(panel.namespace())
            && is_see_through(surface);
        let haze = is_blurred
            .then(|| self.haze(brush, HAZE_IN_PANELS, alpha))
            .flatten();
        let root = Id::from_wayland_resource(surface);
        let kind = Kind::Unspecified;
        let drawn = draw_tree(renderer, surface, loc.to_f64(), scale, short(alpha), kind);
        let whole = |element: &Surface| element.geometry(scale.into());
        drawn
            .into_iter()
            .filter_map(|element| {
                let area = whole(&element);
                match (&brush.effects, haze) {
                    (Some(effects), Some(haze)) if *element.id() == root => {
                        Some(Element::from(Shaped {
                            effects: effects.clone(),
                            inner: Inner::from_element(element, scale, area)?,
                            from: area.to_f64(),
                            to: area.to_f64(),
                            shape: Shape {
                                area: area.to_f64(),
                                radius: 0.0,
                            },
                            haze: Some(haze),
                            light: None,
                        }))
                    }
                    _ => Some(element.into()),
                }
            })
            .collect()
    }

    fn draw_panels(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        monitor: &Monitor,
        layer: Layer,
        viewer: Viewer,
    ) -> Vec<Element> {
        let mut elements = Vec::new();
        if viewer == Viewer::Screen {
            let is_here = |ghost: &&Ghost| {
                ghost.on == monitor.name
                    && matches!(ghost.origin, Origin::Panel(known) if known == layer)
            };
            for ghost in self.ghosts.iter().filter(is_here) {
                let stance = Stance::still(monitor.space);
                elements.extend(self.draw_ghost(renderer, brush, ghost, stance).0);
            }
        }
        for (panel, loc) in monitor.panels_on(layer) {
            if let Viewer::Preview(by) = viewer
                && by.is_some()
                && self.owner_of(panel.wl_surface()) == by
            {
                continue;
            }
            let origin = monitor.area.loc + loc;
            elements.extend(draw_popups(
                renderer,
                panel.wl_surface(),
                origin,
                brush.view,
            ));
            elements.extend(self.draw_panel(renderer, brush, &panel, loc));
        }
        elements
    }

    fn draw_ghosts(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        monitor: &Monitor,
        stances: &[Stance],
        to: &mut Layers,
    ) {
        for ghost in self.ghosts.iter().rev() {
            let Origin::Window {
                space, is_floating, ..
            } = ghost.origin
            else {
                continue;
            };
            let stance = stances.iter().find(|stance| stance.space == space);
            let Some(stance) = stance.filter(|_| ghost.on == monitor.name) else {
                continue;
            };
            let (elements, shadows) = self.draw_ghost(renderer, brush, ghost, *stance);
            if is_floating {
                to.floating.extend(elements);
                to.floating.extend(shadows);
            } else {
                to.tiled.extend(elements);
                to.shadows.extend(shadows);
            }
        }
    }

    fn draw_panes(
        &self,
        renderer: &mut GlesRenderer,
        brush: &Brush,
        monitor: &Monitor,
        stances: &[Stance],
        is_covered: bool,
    ) -> Layers {
        let mut layers = Layers::default();
        self.draw_ghosts(renderer, brush, monitor, stances, &mut layers);
        let is_floating = |pane: &&Pane| !pane.is_tiled() && !pane.is_fullscreen;
        let is_above = |pane: &&Pane| self.is_above_tiles(pane);
        let lifted = self
            .panes
            .iter()
            .filter(|pane| is_above(pane) && !is_floating(pane));
        let floating = self.panes.iter().rev().filter(is_floating);
        let others = self.panes.iter().filter(|pane| !is_above(pane));
        for pane in lifted.chain(floating).chain(others) {
            if self.is_behind_a_tab(pane) {
                continue;
            }
            let known = stances.iter().find(|stance| stance.space == pane.space);
            let is_visitor = known.is_none()
                && !is_covered
                && is_above(&pane)
                && self.is_visible(pane)
                && self.drawn_area(pane).overlaps(monitor.area);
            let stance = match known {
                Some(stance) if !is_covered || self.is_visible(pane) => *stance,
                None if is_visitor => Stance::still(pane.space),
                _ => continue,
            };
            let brush = brush.moved(self.carried(pane).unwrap_or_default());
            let popups = draw_popups_of(renderer, pane, brush.view, stance);
            let (elements, shadows) = self
                .draw_wobbling(renderer, &brush, pane, stance)
                .unwrap_or_else(|| self.draw_window(renderer, &brush, pane, stance));
            let is_over = is_floating(&pane)
                && self.fullscreen_in(pane.space).is_some()
                && self.is_visible(pane);
            let is_raised = pane.is_fullscreen || pane.look.frame.is_moving(self.moment);
            let to = if is_over {
                &mut layers.above
            } else if is_raised {
                &mut layers.raised
            } else if is_above(&pane) {
                &mut layers.floating
            } else {
                layers.popups.extend(popups);
                layers.tiled.extend(elements);
                layers.shadows.extend(shadows);
                continue;
            };
            to.extend(popups);
            to.extend(elements);
            to.extend(shadows);
        }
        layers
    }

    pub fn scene(
        &self,
        renderer: &mut GlesRenderer,
        monitor: &Monitor,
        viewer: Viewer,
    ) -> Vec<Element> {
        let brush = Brush {
            view: View::of(monitor),
            effects: Effects::of(renderer),
            glow: monitor.glow.filter(|_| viewer == Viewer::Screen),
            is_on_cloth: false,
        };
        let (view, scale) = (brush.view, brush.view.scale);
        if let Some(lock) = &self.lock {
            let drawn = lock.screen_on(&monitor.name).map(|screen| {
                let (at, kind) = (Point::default(), Kind::Unspecified);
                draw_tree(renderer, screen.wl_surface(), at, scale, 1.0, kind)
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
        let stances = self.stances(monitor);
        let is_covered = stances.len() == 1
            && self
                .fullscreen_in(monitor.space)
                .is_some_and(|pane| !pane.look.changes_shape(self.moment));
        let mut elements = self.draw_panels(renderer, &brush, monitor, Layer::Overlay, viewer);
        for unmanaged in self.unmanaged.iter().rev() {
            let place = unmanaged.last_configure();
            if let Some(surface) = unmanaged.wl_surface()
                && place.overlaps(monitor.area)
            {
                let at = view.at(place.loc);
                let drawn = draw_tree(renderer, &surface, at, scale, 1.0, Kind::Unspecified);
                elements.extend(drawn.into_iter().map(Element::from));
            }
        }
        let layers = self.draw_panes(renderer, &brush, monitor, &stances, is_covered);
        elements.extend(layers.above);
        elements.extend(layers.raised);
        if is_covered {
            let (backdrop, kind) = (&monitor.backdrop, Kind::Unspecified);
            let element = SolidColorRenderElement::from_buffer(backdrop, (0, 0), scale, 1.0, kind);
            elements.push(element.into());
            return elements;
        }
        elements.extend(self.draw_panels(renderer, &brush, monitor, Layer::Top, viewer));
        elements.extend(layers.floating);
        elements.extend(layers.popups);
        elements.extend(layers.tiled);
        elements.extend(layers.shadows);
        for layer in [Layer::Bottom, Layer::Background] {
            elements.extend(self.draw_panels(renderer, &brush, monitor, layer, viewer));
        }
        elements
    }
}
