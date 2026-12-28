use crate::lens::Image;
use crate::monitors::Name;
use crate::render::{BACKGROUND, Viewer, photograph};
use crate::state::State;
use crate::text;
use smithay::backend::renderer::gles::GlesRenderer;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

pub fn write(image: &Image, file: &Path) -> Result<(), String> {
    let written = File::create(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let size = image.size;
    let mut encoder = png::Encoder::new(
        BufWriter::new(written),
        size.w.unsigned_abs(),
        size.h.unsigned_abs(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut pixels = image.pixels.clone();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = u8::MAX;
    }
    let mut writer = encoder.write_header().map_err(text)?;
    writer.write_image_data(&pixels).map_err(text)
}

impl State {
    pub(crate) fn with_renderer<T>(
        &mut self,
        work: impl FnOnce(&Self, &mut GlesRenderer) -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(mut headless) = self.headless.take() {
            let done = work(self, headless.renderer());
            self.headless = Some(headless);
            return done;
        }
        if let Some(mut graphics) = self.graphics.take() {
            let done = work(self, graphics.renderer());
            self.graphics = Some(graphics);
            return done;
        }
        if let Some(mut nested) = self.nested.take() {
            let done = work(self, nested.renderer());
            self.nested = Some(nested);
            return done;
        }
        Err("nothing is drawn here".into())
    }

    pub(crate) fn screenshot(&mut self, monitor: Option<&str>, file: &Path) -> Result<(), String> {
        let name: Name = match monitor {
            Some(name) => self
                .monitor_named(name)
                .ok_or_else(|| format!("there is no screen {name}"))?,
            None => self.active_monitor(),
        }
        .name
        .clone();
        self.moment = self.now();
        let (image, _) = self.with_renderer(|state, renderer| {
            let monitor = state.monitor_named(&name).ok_or("the screen is gone")?;
            let elements = state.elements(renderer, monitor, Viewer::Picture);
            let (size, scale) = (monitor.shown_size(), monitor.scale());
            photograph(renderer, &elements, BACKGROUND, size, scale)
        })?;
        write(&image, file)
    }
}
