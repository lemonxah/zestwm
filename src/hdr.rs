use crate::displays::Hdr;
use crate::effects::{Colours, Effects, Light};
use crate::gamma::Ramp;
use crate::monitors::Monitor;
use crate::profiles::Cube;
use crate::render::{BACKGROUND, Element};
use crate::text;
use crate::zoom::View;
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::DrmDevice;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::{
    Element as Drawable, Id, RenderElement, RenderElementStates,
};
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::{
    CommitCounter, DamageBag, DamageSet, DamageSnapshot, OpaqueRegions,
};
use smithay::backend::renderer::{Bind, Offscreen, Texture};
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{AtomicCommitFlags, Device as _, connector, property};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Size, Transform};
use std::rc::Rc;

pub(crate) const BRIGHTEST: f64 = 10_000.0;
pub(crate) const USUAL_WHITE: f64 = 203.0;
pub(crate) const BT709: Primaries = [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06], D65];
pub(crate) const BT2020: Primaries = [[0.708, 0.292], [0.17, 0.797], [0.131, 0.046], D65];
const D65: [f64; 2] = [0.3127, 0.329];
const LUMINANCE: [f64; 3] = [0.2126, 0.7152, 0.0722];
const BRADFORD: Matrix = Matrix([
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
]);
const EXTENSION: u8 = 0x02;
const EXTENDED: u8 = 7;
const COLORIMETRY: u8 = 5;
const HDR_METADATA: u8 = 6;
const BT2020_RGB: u8 = 0x80;
const PQ: u8 = 0x04;
const PQ_CURVE: u8 = 2;
const DEPTH: u64 = 10;
const KNEE: f64 = 0.75;
const CLOSE: f64 = 1.05;
const USUAL_PEAK: f64 = 400.0;
const METADATA: &str = "HDR_OUTPUT_METADATA";
const COLOURS: &str = "Colorspace";
const DEPTHS: &str = "max bpc";

pub(crate) type Primaries = [[f64; 2]; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrix(pub [[f64; 3]; 3]);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Panel {
    pub peak: f64,
    pub average: f64,
    pub darkest: f64,
    pub primaries: Primaries,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glow {
    pub white: f64,
    pub saturation: f64,
    pub panel: Panel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Curve {
    Power(f64),
    Pq,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Content {
    pub curve: Curve,
    pub primaries: Primaries,
    pub unit: f64,
    pub white: f64,
    pub peak: f64,
    pub is_absolute: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Metadata {
    kind: u32,
    curve: u8,
    descriptor: u8,
    primaries: [[u16; 2]; 3],
    white: [u16; 2],
    peak: u16,
    darkest: u16,
    brightest_pixel: u16,
    brightest_frame: u16,
}

impl Matrix {
    pub fn times(self, other: Self) -> Self {
        let cell = |row: usize, column: usize| {
            (0..3)
                .map(|at| self.0[row][at] * other.0[at][column])
                .sum::<f64>()
        };
        Self(std::array::from_fn(|row| {
            std::array::from_fn(|column| cell(row, column))
        }))
    }

    pub fn scaled(self, by: f64) -> Self {
        Self(self.0.map(|row| row.map(|cell| cell * by)))
    }

    pub fn on(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        self.0.map(|row| row[0] * x + row[1] * y + row[2] * z)
    }

    fn diagonal([x, y, z]: [f64; 3]) -> Self {
        Self([[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]])
    }

    pub fn inverse(self) -> Self {
        let m = self.0;
        let minor = |row: usize, column: usize| {
            let (r1, r2) = ((row + 1) % 3, (row + 2) % 3);
            let (c1, c2) = ((column + 1) % 3, (column + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let whole: f64 = (0..3).map(|at| m[0][at] * minor(0, at)).sum();
        if whole.abs() < 1e-12 {
            return Self::diagonal([1.0; 3]);
        }
        Self(std::array::from_fn(|row| {
            std::array::from_fn(|column| minor(column, row) / whole)
        }))
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn columns(self) -> [f32; 9] {
        std::array::from_fn(|at| self.0[at % 3][at / 3] as f32)
    }

    fn to_xyz(primaries: Primaries) -> Self {
        let [red, green, blue, white] = primaries.map(xyz);
        let sides = Self(std::array::from_fn(|row| [red[row], green[row], blue[row]]));
        sides.times(Self::diagonal(sides.inverse().on(white)))
    }

    pub fn between(from: Primaries, to: Primaries) -> Self {
        let (own, wanted) = (BRADFORD.on(xyz(from[3])), BRADFORD.on(xyz(to[3])));
        let parts = std::array::from_fn(|at| wanted[at] / own[at]);
        let adapted = BRADFORD
            .inverse()
            .times(Self::diagonal(parts))
            .times(BRADFORD);
        Self::to_xyz(to)
            .inverse()
            .times(adapted)
            .times(Self::to_xyz(from))
    }

    pub fn saturation(amount: f64) -> Self {
        Self(std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                let own = if row == column { amount } else { 0.0 };
                LUMINANCE[column] * (1.0 - amount) + own
            })
        }))
    }
}

fn xyz([x, y]: [f64; 2]) -> [f64; 3] {
    let y = y.max(1e-6);
    [x / y, 1.0, (1.0 - x - y) / y]
}

impl Panel {
    pub fn usual() -> Self {
        Self {
            peak: USUAL_PEAK,
            average: USUAL_PEAK,
            darkest: 0.05,
            primaries: BT2020,
        }
    }
}

impl Glow {
    pub fn new(hdr: Hdr, panel: Panel) -> Self {
        Self {
            white: hdr.brightness.into(),
            saturation: f64::from(hdr.saturation) / 100.0,
            panel,
        }
    }

    pub fn output(self) -> [f32; 9] {
        Matrix::between(BT709, BT2020)
            .times(Matrix::saturation(self.saturation))
            .scaled(self.white / BRIGHTEST)
            .columns()
    }
}

impl Content {
    #[allow(clippy::cast_possible_truncation)]
    pub fn light(self, glow: Option<Glow>, is_kept: bool) -> Light {
        let (kind, power) = match self.curve {
            Curve::Power(power) => (1.0, power),
            Curve::Pq => (2.0, 1.0),
            Curve::Linear => (3.0, 1.0),
        };
        let white = match glow {
            Some(glow) if self.is_absolute => glow.white,
            _ => self.white,
        };
        let limit = glow.map_or(1.0, |glow| (glow.panel.peak / glow.white).max(1.0));
        let (peak, knee) = (self.peak / white, limit * KNEE);
        let press = if peak > limit * CLOSE && !is_kept {
            1.0 / (limit - knee) - 1.0 / (peak - knee)
        } else {
            0.0
        };
        let colours = Matrix::between(self.primaries, BT709).scaled(self.unit / white);
        let gamut = match glow {
            Some(glow) => Matrix::saturation(1.0 / glow.saturation).times(colours),
            None => colours,
        };
        Light {
            kind,
            power: power as f32,
            knee: knee as f32,
            press: press as f32,
            gamut: gamut.columns(),
            is_native: self.curve == Curve::Pq && self.primaries == BT2020,
        }
    }
}

pub(crate) fn panel_of(edid: &[u8]) -> Option<Panel> {
    let mut light = None;
    let mut has_colours = false;
    for part in edid.as_chunks::<128>().0.iter().skip(1) {
        if part[0] != EXTENSION {
            continue;
        }
        let end = usize::from(part[2]).min(127);
        let mut at = 4;
        while at < end {
            let length = usize::from(part[at] & 0x1f);
            let block = part.get(at + 1..=at + length).unwrap_or_default();
            if part[at] >> 5 == EXTENDED {
                match block {
                    [COLORIMETRY, known, ..] => has_colours = known & BT2020_RGB != 0,
                    [HDR_METADATA, curves, _, rest @ ..] if curves & PQ != 0 => {
                        light = Some(rest.to_vec());
                    }
                    _ => {}
                }
            }
            at += length + 1;
        }
    }
    let codes = light.filter(|_| has_colours)?;
    let code = |at: usize| {
        codes
            .get(at)
            .copied()
            .filter(|code| *code > 0)
            .map(f64::from)
    };
    let nits = |code: f64| 50.0 * (code / 32.0).exp2();
    let peak = code(0).map_or(USUAL_PEAK, nits);
    Some(Panel {
        peak,
        average: code(1).map_or(peak, nits),
        darkest: code(2).map_or(0.05, |code| peak * (code / 255.0).powi(2) / 100.0),
        primaries: primaries(edid)?,
    })
}

fn primaries(edid: &[u8]) -> Option<Primaries> {
    let low = [*edid.get(25)?, *edid.get(26)?];
    let high = edid.get(27..35)?;
    let part = |at: usize| {
        let rest = low[at / 4] >> (6 - 2 * (at % 4)) & 3;
        f64::from(u16::from(high[at]) << 2 | u16::from(rest)) / 1024.0
    };
    Some(std::array::from_fn(|at| [part(at * 2), part(at * 2 + 1)]))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(number: f64) -> u16 {
    number.round().clamp(0.0, u16::MAX.into()) as u16
}

impl Metadata {
    fn of(panel: Panel) -> Self {
        let place = |place: [f64; 2]| place.map(|part| whole(part * 50_000.0));
        let [red, green, blue, white] = panel.primaries.map(place);
        Self {
            kind: 0,
            curve: PQ_CURVE,
            descriptor: 0,
            primaries: [red, green, blue],
            white,
            peak: whole(panel.peak),
            darkest: whole(panel.darkest * 10_000.0),
            brightest_pixel: whole(panel.peak),
            brightest_frame: whole(panel.average),
        }
    }
}

struct Known {
    metadata: property::Handle,
    colours: property::Handle,
    wide: u64,
    depth: Option<(property::Handle, u64)>,
}

fn known(device: &DrmDevice, connector: connector::Handle) -> Option<Known> {
    let (mut metadata, mut colours, mut depth) = (None, None, None);
    for (id, value) in device.get_properties(connector).ok()? {
        let Ok(info) = device.get_property(id) else {
            continue;
        };
        match (info.name().to_str(), info.value_type()) {
            (Ok(METADATA), _) => metadata = Some(id),
            (Ok(COLOURS), property::ValueType::Enum(names)) => {
                let (_, names) = names.values();
                let mut names = names.iter();
                colours = names
                    .find(|name| name.name().to_str() == Ok("BT2020_RGB"))
                    .map(|name| (id, name.value()));
            }
            (Ok(DEPTHS), property::ValueType::UnsignedRange(_, most)) if value < DEPTH => {
                depth = Some((id, DEPTH.min(most)));
            }
            _ => {}
        }
    }
    let (colours, wide) = colours?;
    Some(Known {
        metadata: metadata?,
        colours,
        wide,
        depth,
    })
}

pub(crate) fn can_switch(device: &DrmDevice, connector: connector::Handle) -> bool {
    device.is_atomic() && known(device, connector).is_some()
}

pub(crate) fn switch(
    device: &DrmDevice,
    connector: connector::Handle,
    panel: Option<Panel>,
) -> Result<(), String> {
    let known = known(device, connector).ok_or("the graphics driver does not offer it")?;
    let mut request = AtomicModeReq::new();
    let blob = match panel {
        Some(panel) => {
            let blob = device
                .create_property_blob(&Metadata::of(panel))
                .map_err(text)?;
            Some(u64::from(blob))
        }
        None => None,
    };
    request.add_raw_property(connector.into(), known.metadata, blob.unwrap_or(0));
    let wide = panel.map_or(0, |_| known.wide);
    request.add_raw_property(connector.into(), known.colours, wide);
    if let Some((depth, bits)) = known.depth.filter(|_| panel.is_some()) {
        request.add_raw_property(connector.into(), depth, bits);
    }
    let done = device
        .atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
        .map_err(text);
    if let Some(blob) = blob {
        let _ = device.destroy_property_blob(blob);
    }
    done
}

pub(crate) struct Canvas {
    texture: GlesTexture,
    tracker: OutputDamageTracker,
    damage: DamageBag<i32, Physical>,
    id: Id,
    size: Size<i32, Physical>,
    scale: f64,
    glow: Option<Glow>,
    ramp: Option<(Rc<Ramp>, GlesTexture)>,
    profile: Option<(Rc<Cube>, GlesTexture)>,
    view: Option<View>,
}

#[derive(Clone, Default)]
pub(crate) struct Finish {
    pub glow: Option<Glow>,
    pub ramp: Option<Rc<Ramp>>,
    pub profile: Option<Rc<Cube>>,
    pub view: Option<View>,
}

pub struct Sheet {
    effects: Rc<Effects>,
    texture: GlesTexture,
    damage: DamageSnapshot<i32, Physical>,
    id: Id,
    size: Size<i32, Physical>,
    view: Option<View>,
    gamut: Option<[f32; 9]>,
    ramp: Option<GlesTexture>,
    profile: Option<GlesTexture>,
}

fn keep<T>(
    known: &mut Option<(Rc<T>, GlesTexture)>,
    wanted: Option<Rc<T>>,
    make: impl FnOnce(&T) -> Result<GlesTexture, String>,
) -> Result<bool, String> {
    if known.as_ref().map(|(own, _)| Rc::as_ptr(own)) == wanted.as_ref().map(Rc::as_ptr) {
        return Ok(false);
    }
    *known = match wanted {
        Some(wanted) => {
            let texture = make(&wanted)?;
            Some((wanted, texture))
        }
        None => None,
    };
    Ok(true)
}

impl Finish {
    pub fn is_needed(&self) -> bool {
        self.glow.is_some() || self.ramp.is_some() || self.profile.is_some() || self.view.is_some()
    }
}

impl Canvas {
    pub fn new(
        renderer: &mut GlesRenderer,
        size: Size<i32, Physical>,
        scale: f64,
        glow: Option<Glow>,
    ) -> Result<Self, String> {
        let texture = renderer
            .create_buffer(Fourcc::Abgr16161616f, (size.w, size.h).into())
            .map_err(text)?;
        Ok(Self {
            texture,
            tracker: OutputDamageTracker::new(size, scale, Transform::Normal),
            damage: DamageBag::default(),
            id: Id::new(),
            size,
            scale,
            glow,
            ramp: None,
            profile: None,
            view: None,
        })
    }

    pub fn fits(&self, size: Size<i32, Physical>, scale: f64, glow: Option<Glow>) -> bool {
        self.size == size && self.scale.to_bits() == scale.to_bits() && self.glow == glow
    }

    pub fn use_colours(
        &mut self,
        renderer: &mut GlesRenderer,
        ramp: Option<Rc<Ramp>>,
        profile: Option<Rc<Cube>>,
    ) -> Result<(), String> {
        let has_other_ramp = keep(&mut self.ramp, ramp, |ramp| ramp.texture(renderer))?;
        let has_other_profile = keep(&mut self.profile, profile, |cube| cube.texture(renderer))?;
        if has_other_ramp || has_other_profile {
            self.damage.add([Rectangle::from_size(self.size)]);
        }
        Ok(())
    }

    pub fn draw(
        &mut self,
        renderer: &mut GlesRenderer,
        scene: &[Element],
        background: [f32; 4],
        view: Option<View>,
    ) -> Result<(Sheet, RenderElementStates), String> {
        let effects = Effects::of(renderer).ok_or("the shaders do not work")?;
        let states = {
            let mut target = renderer.bind(&mut self.texture).map_err(text)?;
            let drawn = self
                .tracker
                .render_output(renderer, &mut target, 1, scene, background)
                .map_err(text)?;
            let has_moved = std::mem::replace(&mut self.view, view) != view;
            if has_moved || (view.is_some() && drawn.damage.is_some()) {
                self.damage.add([Rectangle::from_size(self.size)]);
            } else if let Some(damage) = drawn.damage {
                self.damage.add(damage.iter().copied());
            }
            drawn.states
        };
        let sheet = Sheet {
            effects,
            texture: self.texture.clone(),
            damage: self.damage.snapshot(),
            id: self.id.clone(),
            size: self.size,
            view,
            gamut: self.glow.map(|glow| glow.output()),
            ramp: self.ramp.as_ref().map(|(_, texture)| texture.clone()),
            profile: self.profile.as_ref().map(|(_, texture)| texture.clone()),
        };
        Ok((sheet, states))
    }
}

pub(crate) fn drawn(
    canvas: &mut Option<Canvas>,
    renderer: &mut GlesRenderer,
    scene: Vec<Element>,
    monitor: &Monitor,
    finish: Finish,
) -> Result<(Vec<Element>, Option<RenderElementStates>), String> {
    let Finish {
        glow,
        ramp,
        profile,
        view,
    } = finish;
    let profile = profile.filter(|_| glow.is_none());
    let scene = match (&ramp, glow, view) {
        (None, Some(_), None) => match direct(scene) {
            Ok(scene) => return Ok((scene, None)),
            Err(scene) => scene,
        },
        _ => scene,
    };
    let (size, scale) = (monitor.shown_size(), monitor.scale());
    let mut own = match canvas.take() {
        Some(canvas) if canvas.fits(size, scale, glow) => canvas,
        _ => Canvas::new(renderer, size, scale, glow)?,
    };
    own.use_colours(renderer, ramp, profile)?;
    let (sheet, states) = own.draw(renderer, &scene, BACKGROUND, view)?;
    *canvas = Some(own);
    Ok((vec![sheet.into()], Some(states)))
}

fn direct(mut scene: Vec<Element>) -> Result<Vec<Element>, Vec<Element>> {
    let is_alone = matches!(
        scene.as_slice(),
        [Element::Shaped(shaped), Element::Solid(_)] if shaped.is_ready_for_hdr()
    );
    if !is_alone {
        return Err(scene);
    }
    let below = scene.pop();
    let above = scene.pop().map(|element| match element {
        Element::Shaped(shaped) => shaped.inner.into(),
        other => other,
    });
    Ok(above.into_iter().chain(below).collect())
}

impl Drawable for Sheet {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.damage.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.view.map_or_else(
            || Rectangle::from_size(self.texture.size().to_f64()),
            |view| {
                Rectangle::new(
                    (view.loc.x, view.loc.y).into(),
                    (view.size.w, view.size.h).into(),
                )
            },
        )
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        Rectangle::from_size(self.size)
    }

    fn damage_since(
        &self,
        _: Scale<f64>,
        since: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.damage
            .damage_since(since)
            .unwrap_or_else(|| DamageSet::from_slice(&[Rectangle::from_size(self.size)]))
    }

    fn opaque_regions(&self, _: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.size)])
    }
}

impl RenderElement<GlesRenderer> for Sheet {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _: Rectangle<f64, Buffer>,
        to: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        self.effects.finish(
            frame,
            &self.texture,
            self.src(),
            to,
            damage,
            Colours {
                gamut: self.gamut,
                ramp: self.ramp.as_ref(),
                profile: self.profile.as_ref(),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Kind;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::{ExportMem, Renderer};

    fn near(one: [f64; 3], other: [f64; 3]) {
        for (one, other) in one.into_iter().zip(other) {
            assert!((one - other).abs() < 2e-3, "{one} is not {other}");
        }
    }

    #[test]
    fn colours_are_the_same_in_other_primaries() {
        let wide = Matrix::between(BT709, BT2020);
        near(wide.on([1.0; 3]), [1.0; 3]);
        near(wide.on([1.0, 0.0, 0.0]), [0.6274, 0.0691, 0.0164]);
        near(wide.inverse().on([0.6274, 0.0691, 0.0164]), [1.0, 0.0, 0.0]);
        let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.314, 0.351]];
        near(Matrix::between(p3, BT709).on([1.0; 3]), [1.0; 3]);
    }

    #[test]
    fn saturation_keeps_grey_and_can_be_undone() {
        let more = Matrix::saturation(1.45);
        near(more.on([0.4; 3]), [0.4; 3]);
        let colour = [0.8, 0.3, 0.1];
        near(Matrix::saturation(1.0 / 1.45).on(more.on(colour)), colour);
        assert!(more.on(colour)[0] > 0.8);
    }

    #[test]
    fn a_screen_tells_how_bright_it_is() {
        let mut data = vec![0; 256];
        data[25..35].copy_from_slice(&[0xf4, 0x55, 0xae, 0x4d, 0x3e, 0xae, 0x27, 0x11, 0x50, 0x54]);
        data[128] = EXTENSION;
        data[130] = 15;
        data[132..136].copy_from_slice(&[0xe3, COLORIMETRY, 0xe3, 0x01]);
        data[136..143].copy_from_slice(&[0xe6, HDR_METADATA, 0x07, 0x01, 0x53, 0x53, 0x1c]);
        let panel = panel_of(&data).unwrap();
        assert!((panel.peak - 301.8).abs() < 0.1);
        assert!((panel.darkest - 0.036).abs() < 0.001);
        assert!((panel.primaries[0][0] - 0.6835).abs() < 0.01);
        data[134] = 0x03;
        assert_eq!(panel_of(&data), None);
        data[134] = 0xe3;
        data[138] = 0x01;
        assert_eq!(panel_of(&data), None);
        assert_eq!(panel_of(&data[..128]), None);
    }

    #[test]
    fn the_message_for_the_screen_has_the_right_shape() {
        assert_eq!(std::mem::size_of::<Metadata>(), 32);
        let panel = Panel {
            peak: 301.8,
            average: 301.8,
            darkest: 0.036,
            primaries: BT2020,
        };
        let metadata = Metadata::of(panel);
        assert_eq!(
            (metadata.kind, metadata.curve, metadata.descriptor),
            (0, 2, 0)
        );
        assert_eq!(metadata.primaries[0], [35_400, 14_600]);
        assert_eq!((metadata.peak, metadata.darkest), (302, 360));
    }

    #[test]
    fn bright_content_is_only_pressed_when_the_screen_is_darker() {
        let content = Content {
            curve: Curve::Pq,
            primaries: BT2020,
            unit: BRIGHTEST,
            white: USUAL_WHITE,
            peak: 1000.0,
            is_absolute: true,
        };
        let glow = |peak: f64| Glow {
            white: 200.0,
            saturation: 1.0,
            panel: Panel {
                peak,
                ..Panel::usual()
            },
        };
        assert!(content.light(Some(glow(1200.0)), false).press == 0.0);
        assert!(content.light(Some(glow(980.0)), false).press == 0.0);
        assert!(content.light(Some(glow(300.0)), true).press == 0.0);
        for (glow, peak, limit) in [
            (Some(glow(400.0)), 5.0, 2.0),
            (None, 1000.0 / USUAL_WHITE, 1.0),
        ] {
            let light = content.light(glow, false);
            let (knee, press) = (f64::from(light.knee), f64::from(light.press));
            let over = peak - knee;
            assert!((knee + over / (1.0 + over * press) - limit).abs() < 1e-5);
        }
    }

    #[test]
    fn a_fullscreen_game_is_as_bright_below_the_pointer_as_without_it() {
        let game = Content {
            curve: Curve::Pq,
            primaries: BT2020,
            unit: BRIGHTEST,
            white: USUAL_WHITE,
            peak: 4000.0,
            is_absolute: true,
        };
        let glow = Glow {
            white: 245.0,
            saturation: 1.08,
            panel: Panel {
                peak: 301.8,
                ..Panel::usual()
            },
        };
        let light = game.light(Some(glow), true);
        assert!(light.press == 0.0);
        let matrix = |columns: [f32; 9]| {
            Matrix(std::array::from_fn(|row| {
                std::array::from_fn(|column| columns[column * 3 + row].into())
            }))
        };
        let both = matrix(glow.output()).times(matrix(light.gamut));
        for colour in [[1.0; 3], [0.02, 0.01, 0.4], [0.0, 0.05, 0.0]] {
            for (shown, sent) in both.on(colour).into_iter().zip(colour) {
                assert!((shown - sent).abs() < 1e-4, "{shown} is not {sent}");
            }
        }
    }

    fn nits(code: u32) -> f64 {
        let power = (f64::from(code) / 1023.0).powf(1.0 / 78.84375);
        let linear = (power - 0.835_937_5).max(0.0) / (18.851_562_5 - 18.6875 * power);
        linear.powf(1.0 / 0.159_301_757_812_5) * BRIGHTEST
    }

    fn codes(
        renderer: &mut GlesRenderer,
        colour: [f32; 4],
        glow: Option<Glow>,
        ramp: Option<Ramp>,
    ) -> [u32; 3] {
        let ramp = ramp.map(Rc::new);
        let finish = Finish {
            glow,
            ramp,
            ..Finish::default()
        };
        finished(renderer, colour, finish)
    }

    fn finished(renderer: &mut GlesRenderer, colour: [f32; 4], finish: Finish) -> [u32; 3] {
        let pixels = drawn_pixels(renderer, colour, &[], finish);
        pixels[8 * 16 + 8]
    }

    fn drawn_pixels(
        renderer: &mut GlesRenderer,
        colour: [f32; 4],
        scene: &[Element],
        finish: Finish,
    ) -> Vec<[u32; 3]> {
        let size = Size::from((16, 16));
        let mut canvas = Canvas::new(renderer, size, 1.0, finish.glow).unwrap();
        canvas
            .use_colours(renderer, finish.ramp, finish.profile)
            .unwrap();
        let (sheet, _) = canvas.draw(renderer, scene, colour, finish.view).unwrap();
        let mut texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr2101010, (16, 16).into())
            .unwrap();
        let mut target = renderer.bind(&mut texture).unwrap();
        let sync = OutputDamageTracker::new(size, 1.0, Transform::Normal)
            .render_output(
                renderer,
                &mut target,
                0,
                &[Element::from(sheet)],
                BACKGROUND,
            )
            .unwrap()
            .sync
            .clone();
        renderer.wait(&sync).unwrap();
        let area = Rectangle::from_size((16, 16).into());
        let copy = renderer
            .copy_framebuffer(&target, area, Fourcc::Abgr2101010)
            .unwrap();
        let pixels = renderer.map_texture(&copy).unwrap();
        let pixels = pixels.as_chunks::<4>().0.iter();
        pixels
            .map(|pixel| [0, 10, 20].map(|shift| u32::from_le_bytes(*pixel) >> shift & 1023))
            .collect()
    }

    fn shown(renderer: &mut GlesRenderer, colour: [f32; 4], glow: Glow) -> [f64; 3] {
        codes(renderer, colour, Some(glow), None).map(nits)
    }

    #[test]
    fn a_ramp_changes_the_drawn_colours() {
        let mut renderer = match crate::headless::renderer() {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!("not tested: {error}");
                return;
            }
        };
        let parts = [1.0, 0.6, 0.25];
        let ramp = |size: usize| Some(Ramp::dimmed(size, parts));
        for size in [2, 256, 1024, 4096] {
            for grey in [0.0_f32, 0.1, 0.5, 1.0] {
                let colour = [grey, grey, grey, 1.0];
                let found = codes(&mut renderer, colour, None, ramp(size));
                for (found, part) in found.into_iter().zip(parts) {
                    let wanted = f64::from(grey) * part * 1023.0;
                    assert!(
                        (f64::from(found) - wanted).abs() < 1.5,
                        "{found} is not {wanted}"
                    );
                }
            }
        }
        let glow = Glow {
            white: 200.0,
            saturation: 1.0,
            panel: Panel::usual(),
        };
        let parts = [0.6; 3];
        for bright in [0.5_f32, 1.0, 1.5] {
            let colour = [bright, bright, bright, 1.0];
            let ramp = Some(Ramp::dimmed(256, parts));
            let wanted = 200.0 * (f64::from(bright) * 0.6).powf(2.2);
            for found in codes(&mut renderer, colour, Some(glow), ramp).map(nits) {
                assert!(
                    (found / wanted - 1.0).abs() < 0.02,
                    "{found} is not {wanted}"
                );
            }
        }
    }

    #[test]
    fn a_profile_changes_the_drawn_colours() {
        let Ok(mut renderer) = crate::headless::renderer() else {
            return;
        };
        let profile = Rc::new(Cube::wide(None));
        for (colour, wanted) in [
            ([200.0, 100.0, 50.0], [177.25, 99.94, 56.12]),
            ([12.0, 200.0, 240.0], [113.03, 198.68, 238.01]),
            ([128.0, 128.0, 128.0], [126.99, 127.0, 126.99]),
            ([255.0, 255.0, 255.0], [255.0, 255.0, 255.0]),
        ] {
            let [red, green, blue] = colour.map(|part: f32| part / 255.0);
            let finish = Finish {
                profile: Some(profile.clone()),
                ..Finish::default()
            };
            let found = finished(&mut renderer, [red, green, blue, 1.0], finish);
            for (found, wanted) in found.into_iter().zip(wanted) {
                let found = f64::from(found) * 255.0 / 1023.0;
                assert!((found - wanted).abs() < 1.5, "{found} is not {wanted}");
            }
        }
    }

    #[test]
    fn a_view_shows_a_part_of_the_screen_larger() {
        let Ok(mut renderer) = crate::headless::renderer() else {
            return;
        };
        let spot = Rectangle::new((4, 8).into(), (2, 2).into());
        let white = SolidColorRenderElement::new(
            Id::new(),
            spot,
            CommitCounter::default(),
            Color32F::new(1.0, 1.0, 1.0, 1.0),
            Kind::Unspecified,
        );
        let scene = [Element::from(white)];
        let view = View::new((3.0, 6.0).into(), (4.0, 4.0).into());
        let mut lit = |view: Option<View>| -> Vec<(usize, usize)> {
            let finish = Finish {
                view,
                ..Finish::default()
            };
            let pixels = drawn_pixels(&mut renderer, [0.0, 0.0, 0.0, 1.0], &scene, finish);
            let lit = (0..256).filter(|at| pixels[*at][0] > 512);
            lit.map(|at| (at % 16, at / 16)).collect()
        };
        let area = |from: (usize, usize), size: usize| -> Vec<(usize, usize)> {
            (0..size * size)
                .map(|at| (from.0 + at % size, from.1 + at / size))
                .collect()
        };
        assert_eq!(lit(None), area((4, 8), 2));
        let corners = [(4, 8), (11, 8), (4, 15), (11, 15)];
        let mut wanted = area((4, 8), 8);
        wanted.retain(|at| !corners.contains(at));
        assert_eq!(lit(Some(view)), wanted);
    }

    #[test]
    fn a_moved_view_draws_the_whole_sheet_again() {
        let Ok(mut renderer) = crate::headless::renderer() else {
            return;
        };
        let size = Size::from((16, 16));
        let mut canvas = Canvas::new(&mut renderer, size, 1.0, None).unwrap();
        let mut draw = |start: f64| {
            let view = View::new((start, 0.0).into(), (8.0, 8.0).into());
            let drawn = canvas.draw(&mut renderer, &[], BACKGROUND, Some(view));
            drawn.unwrap().0
        };
        let (first, same, other) = (draw(1.0), draw(1.0), draw(2.0));
        let since = |sheet: &Sheet, last: &Sheet| {
            let damage = sheet.damage_since(1.0.into(), Some(last.current_commit()));
            damage.to_vec()
        };
        assert!(since(&same, &first).is_empty());
        assert_eq!(since(&other, &same), [Rectangle::from_size(size)]);
    }

    #[test]
    fn a_new_ramp_draws_the_whole_sheet_again() {
        let Ok(mut renderer) = crate::headless::renderer() else {
            return;
        };
        let size = Size::from((16, 16));
        let mut canvas = Canvas::new(&mut renderer, size, 1.0, None).unwrap();
        let mut draw = |ramp: Option<Rc<Ramp>>| {
            canvas.use_colours(&mut renderer, ramp, None).unwrap();
            canvas.draw(&mut renderer, &[], BACKGROUND, None).unwrap().0
        };
        let ramp = Rc::new(Ramp::dimmed(256, [0.5; 3]));
        let first = draw(Some(ramp.clone()));
        let same = draw(Some(ramp));
        assert!(
            same.damage_since(1.0.into(), Some(first.current_commit()))
                .is_empty()
        );
        let other = draw(Some(Rc::new(Ramp::dimmed(256, [0.4; 3]))));
        let damage = other.damage_since(1.0.into(), Some(same.current_commit()));
        assert_eq!(damage.to_vec(), [Rectangle::from_size(size)]);
        let none = draw(None);
        assert_ne!(none.current_commit(), other.current_commit());
    }

    #[test]
    fn usual_white_has_the_wanted_brightness() {
        let mut renderer = match crate::headless::renderer() {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!("not tested: {error}");
                return;
            }
        };
        let glow = |white: f64, saturation: f64| Glow {
            white,
            saturation,
            panel: Panel::usual(),
        };
        for white in [100.0, 203.0, 300.0] {
            for part in shown(&mut renderer, [1.0; 4], glow(white, 1.0)) {
                assert!((part / white - 1.0).abs() < 0.02, "{part} is not {white}");
            }
        }
        let grey = shown(&mut renderer, [0.5, 0.5, 0.5, 1.0], glow(300.0, 1.45));
        let wanted = 300.0 * 0.5_f64.powf(2.2);
        assert!(grey.iter().all(|part| (part / wanted - 1.0).abs() < 0.02));
        let red = shown(&mut renderer, [1.0, 0.0, 0.0, 1.0], glow(100.0, 1.0));
        assert!((red[0] - 62.7).abs() < 1.5 && (red[1] - 6.9).abs() < 0.5);
    }
}
