use crate::blur::{Amount, Behind, Passes};
use crate::css::{Gradient, Tint};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    Capability, GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture,
    Uniform, UniformName, UniformType, UniformValue, ffi,
};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Frame, Texture};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

const TEXTURE_START: &str = concat!(
    "#version 100\n",
    "//",
    "_DEFINES_\n",
    "#if defined(EXTERNAL)\n#extension GL_OES_EGL_image_external : require\n#endif\n"
);
const INNER: &str = "#define INNER\n";
const NOTHING_BEHIND: f32 = 2.0;
const ALL_BEHIND: f32 = -1.0;
const STOPS: usize = 8;
const FAR: f64 = 100_000.0;
const SAME: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

pub(crate) type Inner = CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>;
pub(crate) type Place = Rectangle<f64, Physical>;

pub(crate) struct Effects {
    surface: GlesTexProgram,
    inner: GlesTexProgram,
    paint: GlesPixelProgram,
    shadow: GlesPixelProgram,
    finish: GlesTexProgram,
    wobble: GlesTexProgram,
    pub speck: GlesPixelProgram,
    passes: Option<Passes>,
}

struct Known(Option<Rc<Effects>>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Light {
    pub kind: f32,
    pub power: f32,
    pub knee: f32,
    pub press: f32,
    pub gamut: [f32; 9],
    pub is_native: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub area: Place,
    pub corners: [f64; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ramp {
    colours: [[f32; 4]; STOPS],
    places: [f32; STOPS],
    angle: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Haze {
    pub amount: Amount,
    pub from: f32,
    pub presence: f32,
}

pub(crate) struct Shaped {
    pub effects: Rc<Effects>,
    pub inner: Inner,
    pub from: Place,
    pub to: Place,
    pub shape: Shape,
    pub haze: Option<Haze>,
    pub light: Option<Light>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shade {
    Slope(Ramp),
    Ring(Shape, Ramp),
    Sides(Shape, [[f32; 4]; 4]),
    Shadow {
        thrown: Shape,
        range: f64,
        power: f64,
        colour: [f32; 4],
    },
}

pub(crate) struct Shaded {
    pub effects: Rc<Effects>,
    pub id: Id,
    pub shade: Shade,
    pub shape: Shape,
    pub alpha: f32,
}

pub(crate) enum Piece {
    Glass(GlesTexture, Shape),
    Picture {
        texture: GlesTexture,
        area: Rectangle<i32, Physical>,
        within: Shape,
        alpha: f32,
    },
    Paint {
        shade: Box<Shade>,
        shape: Shape,
        alpha: f32,
    },
}

pub(crate) struct Strip {
    pub effects: Rc<Effects>,
    pub id: Id,
    pub pieces: Vec<Piece>,
    pub area: Rectangle<i32, Physical>,
    pub shape: Shape,
    pub haze: Option<Haze>,
    pub alpha: f32,
    pub is_opaque: bool,
}

pub(crate) struct Snapshot {
    pub effects: Rc<Effects>,
    pub id: Id,
    pub texture: GlesTexture,
    pub area: Rectangle<i32, Physical>,
    pub shape: Shape,
    pub haze: Option<Haze>,
    pub alpha: f32,
}

pub(crate) struct Cloth {
    pub effects: Rc<Effects>,
    pub id: Id,
    pub drawn: usize,
    pub texture: GlesTexture,
    pub rest: Place,
    pub cloth: Place,
    pub pulls: [[f64; 2]; 16],
    pub haze: Option<Haze>,
}

pub(crate) fn uniform(name: &'static str, value: UniformValue) -> Uniform<'static> {
    Uniform::new(name, value)
}

#[derive(Clone, Copy)]
pub(crate) struct Colours<'a> {
    pub gamut: Option<[f32; 9]>,
    pub ramp: Option<&'a GlesTexture>,
    pub profile: Option<&'a GlesTexture>,
}

fn matrix(values: [f32; 9]) -> UniformValue {
    UniformValue::Matrix3x3 {
        matrices: vec![values],
        transpose: false,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn four(area: Place) -> UniformValue {
    let Rectangle { loc, size } = area;
    UniformValue::_4f(loc.x as f32, loc.y as f32, size.w as f32, size.h as f32)
}

impl Effects {
    fn new(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        let named = |names: &[(&'static str, UniformType)]| -> Vec<UniformName<'static>> {
            names
                .iter()
                .map(|(name, kind)| UniformName::new(*name, *kind))
                .collect()
        };
        let surface = named(&[
            ("behind", UniformType::_1i),
            ("place", UniformType::Matrix3x3),
            ("shape", UniformType::_4f),
            ("corners", UniformType::_4f),
            ("behind_area", UniformType::_4f),
            ("behind_from", UniformType::_1f),
            ("presence", UniformType::_1f),
            ("gamut", UniformType::Matrix3x3),
            ("light", UniformType::_4f),
        ]);
        let inner: Vec<_> = surface
            .iter()
            .cloned()
            .chain(named(&[
                ("inner", UniformType::_4f),
                ("inner_corners", UniformType::_4f),
            ]))
            .collect();
        let paint = named(&[
            ("shape", UniformType::_4f),
            ("corners", UniformType::_4f),
            ("hole", UniformType::_4f),
            ("inner", UniformType::_4f),
            ("clip", UniformType::_4f),
            ("clip_corners", UniformType::_4f),
            ("early", UniformType::Matrix4x4),
            ("late", UniformType::Matrix4x4),
            ("first", UniformType::_4f),
            ("last", UniformType::_4f),
            ("across", UniformType::_3f),
            ("is_sided", UniformType::_1f),
        ]);
        let shadow = named(&[
            ("colour", UniformType::_4f),
            ("shape", UniformType::_4f),
            ("corners", UniformType::_4f),
            ("thrown", UniformType::_4f),
            ("thrown_corners", UniformType::_4f),
            ("clip", UniformType::_4f),
            ("clip_corners", UniformType::_4f),
            ("range", UniformType::_1f),
            ("power", UniformType::_1f),
        ]);
        let finish = named(&[
            ("gamut", UniformType::Matrix3x3),
            ("ramp", UniformType::_1i),
            ("has_ramp", UniformType::_1f),
            ("profile", UniformType::_1i),
            ("has_profile", UniformType::_1f),
            ("is_hdr", UniformType::_1f),
        ]);
        let wobble = named(&[
            ("behind", UniformType::_1i),
            ("place", UniformType::Matrix3x3),
            ("rest", UniformType::_4f),
            ("cloth", UniformType::_4f),
            ("across", UniformType::Matrix4x4),
            ("down", UniformType::Matrix4x4),
            ("behind_area", UniformType::_4f),
            ("behind_from", UniformType::_1f),
            ("presence", UniformType::_1f),
        ]);
        let speck = named(&[
            ("colour", UniformType::_4f),
            ("centre", UniformType::_2f),
            ("axis", UniformType::_2f),
            ("radius", UniformType::_2f),
            ("make", UniformType::_3f),
        ]);
        let whole = |source: &str| format!("{TEXTURE_START}{source}");
        let is_new = |renderer: &GlesRenderer| {
            let known = renderer.capabilities();
            known.contains(&Capability::Blit) && known.contains(&Capability::Instancing)
        };
        let passes = if is_new(renderer) {
            renderer
                .with_context(Passes::new)
                .and_then(|made| made)
                .inspect_err(|error| eprintln!("zestwm: there is no blur: {error}"))
                .ok()
        } else {
            None
        };
        Ok(Self {
            surface: renderer.compile_custom_texture_shader(
                whole(include_str!("shaders/surface.frag")),
                &surface,
            )?,
            inner: renderer.compile_custom_texture_shader(
                whole(&format!("{INNER}{}", include_str!("shaders/surface.frag"))),
                &inner,
            )?,
            paint: renderer
                .compile_custom_pixel_shader(include_str!("shaders/paint.frag"), &paint)?,
            shadow: renderer
                .compile_custom_pixel_shader(include_str!("shaders/shadow.frag"), &shadow)?,
            finish: renderer.compile_custom_texture_shader(
                whole(include_str!("shaders/finish.frag")),
                &finish,
            )?,
            wobble: renderer.compile_custom_texture_shader(
                whole(include_str!("shaders/wobble.frag")),
                &wobble,
            )?,
            speck: renderer
                .compile_custom_pixel_shader(include_str!("shaders/speck.frag"), &speck)?,
            passes,
        })
    }

    pub fn of(renderer: &mut GlesRenderer) -> Option<Rc<Self>> {
        if let Some(Known(known)) = renderer.egl_context().user_data().get::<Known>() {
            return known.clone();
        }
        let made = Self::new(renderer)
            .inspect_err(|error| eprintln!("zestwm: there are no effects: {error}"))
            .ok()
            .map(Rc::new);
        let context = renderer.egl_context();
        context
            .user_data()
            .insert_if_missing(|| Known(made.clone()));
        made
    }

    pub fn sweep(renderer: &mut GlesRenderer) {
        let known = renderer.egl_context().user_data().get::<Known>();
        let effects = known.and_then(|Known(known)| known.clone());
        if let Some(passes) = effects.as_ref().and_then(|effects| effects.passes.as_ref()) {
            let _ = renderer.with_context(|gl| passes.sweep(gl));
        }
    }

    pub fn can_blur(&self) -> bool {
        self.passes.is_some()
    }

    fn capture(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        haze: Option<Haze>,
        to: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        let (Some(haze), Some(passes)) = (haze, &self.passes) else {
            return Ok(());
        };
        let raster = Raster::of(frame);
        cache.insert_if_missing(|| RefCell::new(passes.behind()));
        let Some(behind) = cache.get::<RefCell<Behind>>() else {
            return Ok(());
        };
        let area = raster.area(to);
        frame.with_context(|gl| {
            let mut behind = behind.borrow_mut();
            behind.fill(gl, passes, area, raster.screen, haze.amount);
        })
    }

    pub fn finish(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        texture: &GlesTexture,
        from: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        colours: Colours<'_>,
    ) -> Result<(), GlesError> {
        let Colours {
            gamut,
            ramp,
            profile,
        } = colours;
        let is = |there: bool| UniformValue::_1f(if there { 1.0 } else { 0.0 });
        let uniforms = [
            uniform("gamut", matrix(gamut.unwrap_or(SAME))),
            uniform("ramp", UniformValue::_1i(1)),
            uniform("has_ramp", is(ramp.is_some())),
            uniform("profile", UniformValue::_1i(2)),
            uniform("has_profile", is(profile.is_some())),
            uniform("is_hdr", is(gamut.is_some())),
        ];
        attach_smooth(frame, ffi::TEXTURE1, ramp)?;
        attach_smooth(frame, ffi::TEXTURE2, profile)?;
        let drawn = frame.render_texture_from_to(
            texture,
            from,
            to,
            damage,
            &[Rectangle::from_size(to.size)],
            Transform::Normal,
            1.0,
            Some(&self.finish),
            &uniforms,
        );
        attach_to(frame, ffi::TEXTURE2, None)?;
        attach(frame, None)?;
        drawn
    }
}

fn below(cache: Option<&UserDataMap>) -> Option<u32> {
    let behind = cache?.get::<RefCell<Behind>>()?;
    behind.borrow().texture()
}

fn attach(frame: &mut GlesFrame<'_, '_>, texture: Option<u32>) -> Result<(), GlesError> {
    attach_to(frame, ffi::TEXTURE1, texture)
}

#[allow(unsafe_code)]
fn attach_to(
    frame: &mut GlesFrame<'_, '_>,
    unit: u32,
    texture: Option<u32>,
) -> Result<(), GlesError> {
    frame.with_context(|gl| unsafe {
        gl.ActiveTexture(unit);
        gl.BindTexture(ffi::TEXTURE_2D, texture.unwrap_or(0));
        gl.ActiveTexture(ffi::TEXTURE0);
    })
}

#[allow(unsafe_code, clippy::cast_possible_wrap)]
fn attach_smooth(
    frame: &mut GlesFrame<'_, '_>,
    unit: u32,
    texture: Option<&GlesTexture>,
) -> Result<(), GlesError> {
    attach_to(frame, unit, texture.map(GlesTexture::tex_id))?;
    if texture.is_none() {
        return Ok(());
    }
    frame.with_context(|gl| unsafe {
        gl.ActiveTexture(unit);
        for filter in [ffi::TEXTURE_MIN_FILTER, ffi::TEXTURE_MAG_FILTER] {
            gl.TexParameteri(ffi::TEXTURE_2D, filter, ffi::LINEAR as i32);
        }
        gl.ActiveTexture(ffi::TEXTURE0);
    })
}

struct Raster {
    screen: Size<i32, Physical>,
    across: [f64; 2],
    down: [f64; 2],
    start: [f64; 2],
}

impl Raster {
    fn of(frame: &GlesFrame<'_, '_>) -> Self {
        let screen = frame.transformation().transform_size(frame.output_size());
        let known = frame.projection().map(f64::from);
        let half = [f64::from(screen.w) / 2.0, f64::from(screen.h) / 2.0];
        let pair = |at: usize| [known[at] * half[0], known[at + 1] * half[1]];
        let start = pair(6);
        Self {
            screen,
            across: pair(0),
            down: pair(3),
            start: [start[0] + half[0], start[1] + half[1]],
        }
    }

    fn to_screen(&self, at: Point<f64, Physical>) -> [f64; 2] {
        std::array::from_fn(|part| {
            self.across[part] * at.x + self.down[part] * at.y + self.start[part]
        })
    }

    #[allow(clippy::cast_possible_truncation)]
    fn area(&self, area: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        let area = area.to_f64();
        let one = self.to_screen(area.loc);
        let other = self.to_screen(area.loc + area.size.to_point());
        let low = |part: usize| one[part].min(other[part]).round() as i32;
        let high = |part: usize| one[part].max(other[part]).round() as i32;
        let whole = Rectangle::from_size(self.screen);
        let found = Rectangle::from_extremities((low(0), low(1)), (high(0).max(1), high(1).max(1)));
        found.intersection(whole).unwrap_or(whole)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn back(&self) -> [f32; 9] {
        let ([a, b], [c, d], [x, y]) = (self.across, self.down, self.start);
        let whole = a * d - b * c;
        let (across, down) = ([d / whole, -b / whole], [-c / whole, a / whole]);
        [
            across[0],
            across[1],
            0.0,
            down[0],
            down[1],
            0.0,
            -(across[0] * x + down[0] * y),
            -(across[1] * x + down[1] * y),
            1.0,
        ]
        .map(|value| value as f32)
    }
}

fn cover([red, green, blue, alpha]: Tint) -> [f32; 4] {
    let part = |part: u8| f32::from(part) / 255.0;
    let alpha = part(alpha);
    [
        part(red) * alpha,
        part(green) * alpha,
        part(blue) * alpha,
        alpha,
    ]
}

impl Ramp {
    pub fn flat(colour: Tint) -> Self {
        Self {
            colours: [cover(colour); STOPS],
            places: std::array::from_fn(|at| at as f32),
            angle: 0.0,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn of(gradient: &Gradient, area: Place, scale: f64, turn: f64) -> Self {
        let angle = gradient.radians() + turn.to_radians();
        let reach = angle.cos().abs() * area.size.w + angle.sin().abs() * area.size.h;
        let mut stops = gradient.placed((reach / scale).max(1.0));
        while stops.len() > STOPS {
            let spare = stops.len() / 2;
            stops.remove(spare);
        }
        let last = stops[stops.len() - 1];
        let stop = |at: usize| match stops.get(at) {
            Some((colour, place)) => (cover(*colour), *place as f32),
            None => (cover(last.0), last.1 as f32 + at as f32),
        };
        Self {
            colours: std::array::from_fn(|at| stop(at).0),
            places: std::array::from_fn(|at| stop(at).1),
            angle,
        }
    }

    pub fn is_solid(&self) -> bool {
        self.colours.iter().all(|colour| colour[3] >= 1.0)
    }

    pub fn is_clear(&self) -> bool {
        self.colours.iter().all(|colour| colour[3] <= 0.0)
    }

    pub fn without_gaps(mut self) -> Self {
        for colour in &mut self.colours {
            let alpha = colour[3];
            if alpha > 0.0 {
                *colour = colour.map(|part| part / alpha);
            } else {
                *colour = [0.0, 0.0, 0.0, 1.0];
            }
        }
        self
    }

    fn note(&self, all: &mut DefaultHasher) {
        for number in self.colours.iter().flatten().chain(&self.places) {
            number.to_bits().hash(all);
        }
        self.angle.to_bits().hash(all);
    }
}

fn four_by_four(four: &[[f32; 4]]) -> UniformValue {
    UniformValue::Matrix4x4 {
        matrices: vec![std::array::from_fn(|at| four[at / 4][at % 4])],
        transpose: false,
    }
}

impl Shade {
    fn reach(&self, shape: &Shape) -> Rectangle<i32, Physical> {
        let own = match self {
            Self::Shadow { thrown, range, .. } => {
                let mut area = thrown.area;
                area.loc -= Point::from((*range, *range));
                area.size += Size::from((2.0 * range, 2.0 * range));
                area
            }
            _ => shape.area,
        };
        own.to_i32_up()
    }

    fn note(&self, shape: &Shape, alpha: f32, all: &mut DefaultHasher) {
        shape.note(all);
        alpha.to_bits().hash(all);
        match self {
            Self::Slope(ramp) => ramp.note(all),
            Self::Ring(hole, ramp) => {
                hole.note(all);
                ramp.note(all);
            }
            Self::Sides(hole, sides) => {
                hole.note(all);
                for number in sides.iter().flatten() {
                    number.to_bits().hash(all);
                }
            }
            Self::Shadow {
                thrown,
                range,
                power,
                colour,
            } => {
                thrown.note(all);
                [range.to_bits(), power.to_bits()].hash(all);
                colour.map(f32::to_bits).hash(all);
            }
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::too_many_arguments)]
    fn draw(
        &self,
        effects: &Effects,
        frame: &mut GlesFrame<'_, '_>,
        shape: Shape,
        clip: Option<Shape>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        alpha: f32,
        by: Point<f64, Physical>,
    ) -> Result<(), GlesError> {
        let by = by - to.loc.to_f64();
        let clip = clip.unwrap_or(Shape {
            area: Place::new((-FAR, -FAR).into(), (3.0 * FAR, 3.0 * FAR).into()),
            corners: [0.0; 4],
        });
        let away = Shape {
            area: Place::new((-FAR, -FAR).into(), (1.0, 1.0).into()),
            corners: [0.0; 4],
        };
        let mut uniforms = shape.moved(by).uniforms("shape", "corners").to_vec();
        let paint = |hole: Shape, colours: &[[f32; 4]], ramp: Option<&Ramp>| {
            let places = ramp.map_or([0.0; STOPS], |ramp| ramp.places);
            let angle = ramp.map_or(0.0, |ramp| ramp.angle);
            let reach =
                angle.cos().abs() * shape.area.size.w + angle.sin().abs() * shape.area.size.h;
            let across = [
                angle.cos() as f32,
                angle.sin() as f32,
                reach.max(1.0) as f32,
            ];
            let late = colours.get(4..8).unwrap_or(&colours[..4]);
            let four = |at: usize| {
                UniformValue::_4f(places[at], places[at + 1], places[at + 2], places[at + 3])
            };
            let hole = hole.uniforms("hole", "inner");
            hole.into_iter().chain([
                uniform("early", four_by_four(&colours[..4])),
                uniform("late", four_by_four(late)),
                uniform("first", four(0)),
                uniform("last", four(4)),
                uniform("across", UniformValue::_3f(across[0], across[1], across[2])),
                uniform(
                    "is_sided",
                    UniformValue::_1f(if ramp.is_none() { 1.0 } else { 0.0 }),
                ),
            ])
        };
        let program = match self {
            Self::Slope(ramp) => {
                uniforms.extend(paint(away, &ramp.colours, Some(ramp)));
                &effects.paint
            }
            Self::Ring(hole, ramp) => {
                uniforms.extend(paint(hole.moved(by), &ramp.colours, Some(ramp)));
                &effects.paint
            }
            Self::Sides(hole, sides) => {
                uniforms.extend(paint(hole.moved(by), sides, None));
                &effects.paint
            }
            Self::Shadow {
                thrown,
                range,
                power,
                colour: [red, green, blue, cover],
            } => {
                uniforms.extend(thrown.moved(by).uniforms("thrown", "thrown_corners"));
                uniforms.extend([
                    uniform("colour", UniformValue::_4f(*red, *green, *blue, *cover)),
                    uniform("range", UniformValue::_1f(*range as f32)),
                    uniform("power", UniformValue::_1f(*power as f32)),
                ]);
                &effects.shadow
            }
        };
        uniforms.extend(clip.moved(by).uniforms("clip", "clip_corners"));
        let size: Size<i32, Buffer> = (to.size.w, to.size.h).into();
        let from = Rectangle::from_size(size.to_f64());
        frame.render_pixel_shader_to(program, from, to, size, Some(damage), alpha, &uniforms)
    }

    pub fn shadow(thrown: Shape, range: f64, power: f64, colour: Tint) -> Self {
        Self::Shadow {
            thrown,
            range,
            power,
            colour: cover(colour),
        }
    }

    pub fn sides(hole: Shape, colours: [Tint; 4]) -> Self {
        Self::Sides(hole, colours.map(cover))
    }
}

impl Shape {
    fn note(&self, all: &mut DefaultHasher) {
        let Place { loc, size } = self.area;
        for number in [loc.x, loc.y, size.w, size.h].iter().chain(&self.corners) {
            number.to_bits().hash(all);
        }
    }

    fn moved(mut self, by: Point<f64, Physical>) -> Self {
        self.area.loc += by;
        self
    }

    pub fn is_round(&self) -> bool {
        self.corners.iter().any(|corner| *corner > 0.0)
    }

    fn opaque(&self, geometry: Rectangle<i32, Physical>) -> Vec<Rectangle<i32, Physical>> {
        #[allow(clippy::cast_possible_truncation)]
        let corner = self.corners.into_iter().fold(0.0, f64::max).ceil() as i32;
        let whole: Rectangle<i32, Physical> = Rectangle::from_extremities(
            self.area.loc.to_i32_ceil::<i32>(),
            (self.area.loc + self.area.size.to_point()).to_i32_floor::<i32>(),
        );
        let bands = [
            Rectangle::new(
                whole.loc + Point::from((corner, 0)),
                (whole.size.w - 2 * corner, whole.size.h).into(),
            ),
            Rectangle::new(
                whole.loc + Point::from((0, corner)),
                (corner, whole.size.h - 2 * corner).into(),
            ),
            Rectangle::new(
                whole.loc + Point::from((whole.size.w - corner, corner)),
                (corner, whole.size.h - 2 * corner).into(),
            ),
        ];
        bands
            .into_iter()
            .filter(|band| band.size.w > 0 && band.size.h > 0)
            .filter_map(|band| band.intersection(geometry))
            .collect()
    }

    fn uniforms(&self, area: &'static str, corners: &'static str) -> [Uniform<'static>; 2] {
        #[allow(clippy::cast_possible_truncation)]
        let [one, two, three, last] = self.corners.map(|corner| corner as f32);
        [
            uniform(area, four(self.area)),
            uniform(corners, UniformValue::_4f(one, two, three, last)),
        ]
    }
}

fn surface_uniforms(
    raster: &Raster,
    shape: &Shape,
    light: Option<Light>,
    haze: Option<Haze>,
    to: Rectangle<i32, Physical>,
) -> Vec<Uniform<'static>> {
    let area = raster.area(to);
    let (from, presence) = haze.map_or((NOTHING_BEHIND, 1.0), |haze| (haze.from, haze.presence));
    let (gamut, light) = light.map_or((SAME, UniformValue::_4f(0.0, 1.0, 0.0, 0.0)), |light| {
        let Light {
            kind,
            power,
            knee,
            press,
            gamut,
            ..
        } = light;
        (gamut, UniformValue::_4f(kind, power, knee, press))
    });
    let mut all = vec![
        uniform("behind", UniformValue::_1i(1)),
        uniform("place", matrix(raster.back())),
        uniform("behind_area", four(area.to_f64())),
        uniform("behind_from", UniformValue::_1f(from)),
        uniform("presence", UniformValue::_1f(presence)),
        uniform("gamut", matrix(gamut)),
        uniform("light", light),
    ];
    all.extend(shape.uniforms("shape", "corners"));
    all
}

impl Shaped {
    pub fn is_ready_for_hdr(&self) -> bool {
        self.light.is_some_and(|light| light.is_native)
            && self.haze.is_none()
            && self.from == self.to
            && !self.shape.is_round()
            && self.inner.alpha() >= 1.0
    }

    fn mapped(&self, area: Place) -> Place {
        if self.from == self.to {
            return area;
        }
        let across = self.to.size.w / self.from.size.w.max(1.0);
        let down = self.to.size.h / self.from.size.h.max(1.0);
        Rectangle::new(
            (
                self.to.loc.x + (area.loc.x - self.from.loc.x) * across,
                self.to.loc.y + (area.loc.y - self.from.loc.y) * down,
            )
                .into(),
            (area.size.w * across, area.size.h * down).into(),
        )
    }

    fn rounded(area: Place) -> Rectangle<i32, Physical> {
        let end = area.loc + area.size.to_point();
        Rectangle::from_extremities(area.loc.to_i32_round::<i32>(), end.to_i32_round::<i32>())
    }
}

impl Element for Shaped {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        Self::rounded(self.mapped(self.inner.geometry(scale).to_f64()))
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let damage = self.inner.damage_since(scale, commit);
        if self.from == self.to {
            return damage;
        }
        let start = self.inner.geometry(scale).loc;
        let own = self.geometry(scale).loc;
        damage
            .into_iter()
            .map(|mut one| {
                one.loc += start;
                let mut one = self.mapped(one.to_f64()).to_i32_up::<i32>();
                one.loc -= own;
                one
            })
            .collect()
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let start = self.inner.geometry(scale).loc;
        let geometry = self.geometry(scale);
        let solid = self.shape.opaque(geometry);
        let regions = self.inner.opaque_regions(scale);
        let regions = regions.into_iter().map(|mut region| {
            region.loc += start;
            self.mapped(region.to_f64()).to_i32_down::<i32>()
        });
        regions
            .flat_map(|region| {
                solid
                    .iter()
                    .filter_map(|band| band.intersection(region))
                    .collect::<Vec<_>>()
            })
            .map(|mut region| {
                region.loc -= geometry.loc;
                region
            })
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.haze.is_some()
    }
}

impl RenderElement<GlesRenderer> for Shaped {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        from: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let behind = below(cache).filter(|_| self.haze.is_some());
        let uniforms = surface_uniforms(
            &Raster::of(frame),
            &self.shape,
            self.light,
            self.haze.filter(|_| behind.is_some()),
            to,
        );
        attach(frame, behind)?;
        frame.override_default_tex_program(self.effects.surface.clone(), uniforms);
        let drawn = self.inner.draw(frame, from, to, damage, opaque, None);
        frame.clear_tex_program_override();
        attach(frame, None)?;
        drawn
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        self.effects.capture(frame, self.haze, to, cache)
    }
}

impl Element for Shaded {
    fn id(&self) -> &Id {
        &self.id
    }

    #[allow(clippy::cast_possible_truncation)]
    fn current_commit(&self) -> CommitCounter {
        let mut all = DefaultHasher::new();
        self.shade.note(&self.shape, self.alpha, &mut all);
        CommitCounter::from(all.finish() as usize)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.shade.reach(&self.shape).size.to_f64();
        Rectangle::from_size((size.w, size.h).into())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        self.shade.reach(&self.shape)
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }
}

impl RenderElement<GlesRenderer> for Shaded {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let by = (to.loc - self.shade.reach(&self.shape).loc).to_f64();
        let (shape, alpha) = (self.shape, self.alpha);
        self.shade
            .draw(&self.effects, frame, shape, None, to, damage, alpha, by)
    }
}

impl Element for Strip {
    fn id(&self) -> &Id {
        &self.id
    }

    #[allow(clippy::cast_possible_truncation)]
    fn current_commit(&self) -> CommitCounter {
        let mut all = DefaultHasher::new();
        self.shape.note(&mut all);
        for piece in &self.pieces {
            match piece {
                Piece::Glass(_, shape) => shape.note(&mut all),
                Piece::Picture {
                    texture,
                    area: Rectangle { loc, size },
                    within,
                    alpha,
                } => {
                    texture.tex_id().hash(&mut all);
                    [loc.x, loc.y, size.w, size.h].hash(&mut all);
                    within.note(&mut all);
                    alpha.to_bits().hash(&mut all);
                }
                Piece::Paint {
                    shade,
                    shape,
                    alpha,
                } => shade.note(shape, *alpha, &mut all),
            }
        }
        CommitCounter::from(all.finish() as usize)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.area.size.to_f64();
        Rectangle::from_size((size.w, size.h).into())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        self.area
    }

    fn opaque_regions(&self, _: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let is_opaque = self.is_opaque && self.alpha >= 1.0;
        let bands = is_opaque.then(|| self.shape.opaque(self.area));
        let bands = bands.into_iter().flatten().map(|mut band| {
            band.loc -= self.area.loc;
            band
        });
        bands.collect()
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.haze.is_some()
    }
}

impl RenderElement<GlesRenderer> for Strip {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let behind = below(cache).filter(|_| self.haze.is_some());
        let haze = self.haze.filter(|_| behind.is_some());
        let raster = Raster::of(frame);
        let by = to.loc - self.area.loc;
        attach(frame, behind)?;
        let mut drawn = Ok(());
        for piece in &self.pieces {
            let mut area = match piece {
                Piece::Glass(_, shape) => shape.area.to_i32_up(),
                Piece::Picture { area, .. } => *area,
                Piece::Paint { shade, shape, .. } => shade.reach(shape),
            };
            area.loc += by;
            let hit: Vec<Rectangle<i32, Physical>> = damage
                .iter()
                .filter_map(|one| {
                    let mut one = *one;
                    one.loc += to.loc;
                    let mut hit = one.intersection(area)?;
                    hit.loc -= area.loc;
                    Some(hit)
                })
                .collect();
            if hit.is_empty() || drawn.is_err() {
                continue;
            }
            let (texture, within, alpha, haze) = match piece {
                Piece::Paint {
                    shade,
                    shape,
                    alpha,
                } => {
                    let (alpha, by) = (self.alpha * alpha, by.to_f64());
                    let clip = Some(self.shape);
                    drawn = shade.draw(&self.effects, frame, *shape, clip, area, &hit, alpha, by);
                    continue;
                }
                Piece::Glass(texture, shape) => {
                    let Some(haze) = haze else { continue };
                    let from = ALL_BEHIND;
                    (texture, *shape, 1.0, Some(Haze { from, ..haze }))
                }
                Piece::Picture {
                    texture,
                    within,
                    alpha,
                    ..
                } => (texture, *within, self.alpha * alpha, None),
            };
            let mut uniforms = surface_uniforms(&raster, &self.shape, None, haze, to);
            uniforms.extend(within.uniforms("inner", "inner_corners"));
            drawn = frame.render_texture_from_to(
                texture,
                Rectangle::from_size(texture.size().to_f64()),
                area,
                &hit,
                &[],
                Transform::Normal,
                alpha,
                Some(&self.effects.inner),
                &uniforms,
            );
        }
        attach(frame, None)?;
        drawn
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        self.effects.capture(frame, self.haze, to, cache)
    }
}

impl Cloth {
    fn bounds(&self) -> Place {
        let edge = |side: usize, choose: fn(f64, f64) -> f64| {
            let pulls = self.pulls.iter().map(|pull| pull[side]);
            pulls.fold(0.0, choose)
        };
        let low = Point::from((edge(0, f64::min), edge(1, f64::min)));
        let high = Point::from((edge(0, f64::max), edge(1, f64::max)));
        let start = self.cloth.loc + low;
        let end = self.cloth.loc + self.cloth.size.to_point() + high;
        Place::new(start, (end - start).to_size())
    }

    #[allow(clippy::cast_possible_truncation)]
    fn matrix(&self, side: usize) -> UniformValue {
        UniformValue::Matrix4x4 {
            matrices: vec![std::array::from_fn(|at| {
                let (column, row) = (at / 4, at % 4);
                self.pulls[row * 4 + column][side] as f32
            })],
            transpose: false,
        }
    }
}

impl Element for Cloth {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::from(self.drawn)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.texture.size().to_f64())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        self.bounds().to_i32_up()
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.haze.is_some()
    }
}

impl RenderElement<GlesRenderer> for Cloth {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        from: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let behind = below(cache).filter(|_| self.haze.is_some());
        let raster = Raster::of(frame);
        let haze = self.haze.filter(|_| behind.is_some());
        let (behind_from, presence) =
            haze.map_or((NOTHING_BEHIND, 1.0), |haze| (haze.from, haze.presence));
        let by = (to.loc - self.geometry(1.0.into()).loc).to_f64();
        let moved = |area: Place| four(Place::new(area.loc + by, area.size));
        let uniforms = [
            uniform("behind", UniformValue::_1i(1)),
            uniform("place", matrix(raster.back())),
            uniform("rest", moved(self.rest)),
            uniform("cloth", moved(self.cloth)),
            uniform("across", self.matrix(0)),
            uniform("down", self.matrix(1)),
            uniform("behind_area", four(raster.area(to).to_f64())),
            uniform("behind_from", UniformValue::_1f(behind_from)),
            uniform("presence", UniformValue::_1f(presence)),
        ];
        attach(frame, behind)?;
        let drawn = frame.render_texture_from_to(
            &self.texture,
            from,
            to,
            damage,
            &[],
            Transform::Normal,
            1.0,
            Some(&self.effects.wobble),
            &uniforms,
        );
        attach(frame, None)?;
        drawn
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        self.effects.capture(frame, self.haze, to, cache)
    }
}

impl Element for Snapshot {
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
        self.area
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.haze.is_some()
    }
}

impl RenderElement<GlesRenderer> for Snapshot {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        from: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let behind = below(cache).filter(|_| self.haze.is_some());
        let haze = self.haze.filter(|_| behind.is_some());
        let uniforms = surface_uniforms(&Raster::of(frame), &self.shape, None, haze, to);
        attach(frame, behind)?;
        let drawn = frame.render_texture_from_to(
            &self.texture,
            from,
            to,
            damage,
            &[],
            Transform::Normal,
            self.alpha,
            Some(&self.effects.surface),
            &uniforms,
        );
        attach(frame, None)?;
        drawn
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        self.effects.capture(frame, self.haze, to, cache)
    }
}
