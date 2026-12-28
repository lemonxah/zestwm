use crate::capture::{FORMATS, PLANE_FORMATS};
use crate::state::State;
use crate::text;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{ImportDma, ImportMemWl};
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::utils::DeviceFd;
use smithay::wayland::dmabuf::DmabufFeedbackBuilder;
use smithay::wayland::drm_syncobj::{DrmSyncobjState, supports_syncobj_eventfd};
use smithay::wayland::image_copy_capture::DmabufConstraints;
use std::fs::File;
use std::os::fd::OwnedFd;

pub struct Buffers {
    formats: Vec<Format>,
    targets: Vec<(Fourcc, Vec<Modifier>)>,
    memory: Vec<wl_shm::Format>,
    node: Option<DrmNode>,
}

fn targets(formats: &FormatSet) -> Vec<(Fourcc, Vec<Modifier>)> {
    let modifiers = |code: Fourcc| -> Vec<Modifier> {
        formats
            .iter()
            .filter(|format| format.code == code && format.modifier != Modifier::Invalid)
            .map(|format| format.modifier)
            .collect()
    };
    PLANE_FORMATS
        .into_iter()
        .map(|code| (code, modifiers(code)))
        .filter(|(_, modifiers)| !modifiers.is_empty())
        .collect()
}

impl Buffers {
    pub fn of(renderer: &GlesRenderer) -> Self {
        Self {
            formats: renderer.dmabuf_formats().iter().copied().collect(),
            memory: renderer.shm_formats().collect(),
            targets: targets(renderer.egl_context().dmabuf_render_formats()),
            node: EGLDevice::device_for_display(renderer.egl_context().display())
                .ok()
                .filter(|device| !device.is_software())
                .and_then(|device| device.try_get_render_node().ok().flatten()),
        }
    }
}

impl State {
    pub(crate) fn offer_buffers(&mut self, buffers: Buffers) -> Result<(), String> {
        let server = self.display.clone();
        let memory = buffers.memory.into_iter().chain(FORMATS);
        self.protocols.shm.update_formats(memory);
        let dmabuf = &mut self.protocols.dmabuf;
        let Some(node) = buffers.node else {
            dmabuf.create_global::<Self>(&server, buffers.formats);
            return Ok(());
        };
        self.captures.planes = Some(DmabufConstraints {
            node,
            formats: buffers.targets,
        })
        .filter(|planes| !planes.formats.is_empty());
        let feedback = DmabufFeedbackBuilder::new(node.dev_id(), buffers.formats)
            .build()
            .map_err(text)?;
        dmabuf.create_global_with_default_feedback::<Self>(&server, &feedback);
        self.protocols.sync = node
            .dev_path()
            .and_then(|path| File::options().read(true).write(true).open(path).ok())
            .map(|file| DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(file))))
            .filter(supports_syncobj_eventfd)
            .map(|device| DrmSyncobjState::new::<Self>(&server, device));
        Ok(())
    }
}
