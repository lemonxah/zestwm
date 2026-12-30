use crate::capture::{Shot, copy_subject};
use crate::extras::is_trusted;
use crate::render::{BACKGROUND, Element};
use crate::state::State;
use crate::text;
use protocol::zest_preview_manager_v1::{Request, ZestPreviewManagerV1};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind, Blit, Offscreen, TextureFilter};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::utils::{Physical, Rectangle, Size};
use smithay::wayland::image_capture_source::{ImageCaptureSource, ImageCaptureSourceData};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

#[allow(
    dead_code,
    missing_docs,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    unsafe_code,
    unused_imports,
    unused_unsafe,
    unused_variables,
    clippy::all
)]
mod protocol {
    use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::ext_image_capture_source_v1;
    use smithay::reexports::wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::__interfaces::*;
        use smithay::reexports::wayland_server;
        use wayland_server::backend as wayland_backend;
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/zest-preview-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/zest-preview-v1.xml");
}

const VERSION: u32 = 1;

pub(crate) struct Offer;
pub(crate) struct Manager;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    within: (u32, u32),
    pub(crate) by: Option<i32>,
}

impl Preview {
    pub(crate) fn of(source: &ImageCaptureSource) -> Option<Self> {
        source.user_data().get::<Self>().copied()
    }

    pub(crate) fn size(self, whole: Size<i32, Physical>) -> Size<i32, Physical> {
        let part = |within: u32, whole: i32| f64::from(within) / f64::from(whole.max(1));
        let by = part(self.within.0, whole.w).min(part(self.within.1, whole.h));
        let side = |side: i32| (f64::from(side) * by.min(1.0)).round().max(1.0) as i32;
        (side(whole.w), side(whole.h)).into()
    }
}

fn halved(size: Size<i32, Physical>, to: Size<i32, Physical>) -> Size<i32, Physical> {
    let half = |side: i32, to: i32| ((side + 1) / 2).max(to);
    (half(size.w, to.w), half(size.h, to.h)).into()
}

fn texture(renderer: &mut GlesRenderer, size: Size<i32, Physical>) -> Result<GlesTexture, String> {
    renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .map_err(text)
}

pub(crate) fn shrunk(
    renderer: &mut GlesRenderer,
    elements: &[Element],
    shot: &Shot,
    to: Size<i32, Physical>,
) -> Result<GlesTexture, String> {
    let mut size = shot.size;
    let mut picture = texture(renderer, size)?;
    let mut target = renderer.bind(&mut picture).map_err(text)?;
    shot.tracker()
        .render_output(renderer, &mut target, 0, elements, BACKGROUND)
        .map_err(text)?;
    drop(target);
    while size != to {
        let next = halved(size, to);
        let mut smaller = texture(renderer, next)?;
        let from = renderer.bind(&mut picture).map_err(text)?;
        let mut into = renderer.bind(&mut smaller).map_err(text)?;
        let (all, filter) = (Rectangle::from_size, TextureFilter::Linear);
        let _ = renderer
            .blit(&from, &mut into, all(size), all(next), filter)
            .map_err(text)?;
        drop((from, into));
        (picture, size) = (smaller, next);
    }
    Ok(picture)
}

impl State {
    pub(crate) fn offer_previews(&self) {
        self.display
            .create_global::<Self, ZestPreviewManagerV1, _>(VERSION, Offer);
    }

    pub(crate) fn owner_of(&self, surface: &WlSurface) -> Option<i32> {
        let about = surface.client()?.get_credentials(&self.display).ok()?;
        Some(about.pid)
    }
}

impl GlobalDispatch2<ZestPreviewManagerV1, State> for Offer {
    fn bind(
        &self,
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZestPreviewManagerV1>,
        data: &mut DataInit<'_, State>,
    ) {
        data.init(manager, Manager);
    }

    fn can_view(&self, client: &Client) -> bool {
        is_trusted(client)
    }
}

impl Dispatch2<ZestPreviewManagerV1, State> for Manager {
    fn request(
        &self,
        _: &mut State,
        client: &Client,
        _: &ZestPreviewManagerV1,
        request: Request,
        display: &DisplayHandle,
        data: &mut DataInit<'_, State>,
    ) {
        let Request::CreateSource {
            id,
            of,
            width,
            height,
        } = request
        else {
            return;
        };
        let source = ImageCaptureSource::new();
        if let Some(of) = ImageCaptureSource::from_resource(&of) {
            copy_subject(&of, &source);
        }
        let by = client.get_credentials(display).ok().map(|about| about.pid);
        source.user_data().insert_if_missing_threadsafe(|| Preview {
            within: (width.max(1), height.max(1)),
            by,
        });
        let known = source.clone();
        known.add_instance(&data.init(id, ImageCaptureSourceData { source }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: i32, height: i32) -> Size<i32, Physical> {
        (width, height).into()
    }

    #[test]
    fn a_preview_fits_and_keeps_its_proportions() {
        let preview = Preview {
            within: (260, 146),
            by: None,
        };
        assert_eq!(preview.size(size(5120, 1440)), size(260, 73));
        assert_eq!(preview.size(size(1440, 2560)), size(82, 146));
        assert_eq!(preview.size(size(200, 100)), size(200, 100));
        assert_eq!(preview.size(size(9000, 1)), size(260, 1));
    }

    #[test]
    fn a_picture_is_halved_until_it_has_its_size() {
        for (whole, to) in [
            (size(5120, 1440), size(260, 73)),
            (size(261, 300), size(260, 146)),
            (size(260, 146), size(260, 146)),
        ] {
            let mut at = whole;
            for _ in 0..12 {
                let next = halved(at, to);
                assert!(next.w >= to.w && next.h >= to.h);
                assert!(next.w * 2 >= at.w && next.h * 2 >= at.h);
                at = next;
            }
            assert_eq!(at, to);
        }
    }
}
