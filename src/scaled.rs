use crate::state::State;
use crate::text;
use smithay::wayland::compositor::CompositorHandler;
use smithay::xwayland::X11Wm;
use smithay::xwayland::xwm::settings::Value;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

const DPI: f64 = 96.0;
const PARTS: f64 = 1024.0;
const SETTINGS: [&str; 4] = [
    "Xft/DPI",
    "Gdk/UnscaledDPI",
    "Gdk/WindowScalingFactor",
    "Gtk/CursorThemeSize",
];
const RESOURCES: [&str; 2] = ["Xft.dpi", "Xcursor.size"];

#[allow(clippy::cast_possible_truncation)]
fn whole(number: f64) -> i32 {
    number.round() as i32
}

fn settings(scale: f64, cursor: u32) -> [i32; 4] {
    let times = scale.floor().max(1.0);
    [
        whole(DPI * scale * PARTS),
        whole(DPI * scale / times * PARTS),
        whole(times),
        whole(f64::from(cursor) * scale),
    ]
}

fn resources(known: &[u8], wanted: Option<[i32; 2]>) -> Vec<u8> {
    let is_own = |line: &[u8]| {
        RESOURCES.iter().any(|name| {
            let rest = line.strip_prefix(name.as_bytes());
            rest.is_some_and(|rest| rest.trim_ascii_start().starts_with(b":"))
        })
    };
    let mut lines: Vec<Vec<u8>> = known
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty() && !is_own(line))
        .map(<[u8]>::to_vec)
        .collect();
    for (name, value) in RESOURCES.iter().zip(wanted.into_iter().flatten()) {
        lines.push(format!("{name}:\t{value}").into_bytes());
    }
    let mut all = lines.join(&b'\n');
    if !all.is_empty() {
        all.push(b'\n');
    }
    all
}

fn write_resources(display: u32, wanted: Option<[i32; 2]>) -> Result<(), String> {
    let (server, screen) = x11rb::connect(Some(&format!(":{display}"))).map_err(text)?;
    let root = server
        .setup()
        .roots
        .get(screen)
        .ok_or("there is no X11 screen")?
        .root;
    let (name, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    let known = server
        .get_property(false, root, name, kind, 0, u32::MAX)
        .map_err(text)?
        .reply()
        .map_err(text)?;
    let written = resources(&known.value, wanted);
    server
        .change_property8(PropMode::REPLACE, root, name, kind, &written)
        .map_err(text)?
        .check()
        .map_err(text)
}

fn tell_settings(xwm: &mut X11Wm, scale: f64, cursor: u32) -> Result<(), String> {
    let names = SETTINGS.map(str::to_owned).into_iter();
    if scale > 1.0 {
        let values = settings(scale, cursor).map(Value::Integer);
        xwm.set_xsettings(names.zip(values)).map_err(text)
    } else {
        xwm.remove_xsettings(names).map_err(text)
    }
}

impl State {
    fn x11_scale(&self) -> f64 {
        let client = self.x11_client.as_ref();
        client.map_or(1.0, |own| self.client_compositor_state(own).client_scale())
    }

    pub(crate) fn largest_scale(&self) -> f64 {
        let monitors = self.monitors.iter();
        monitors.map(|own| own.scale()).fold(1.0, f64::max)
    }

    pub(crate) fn scale_x11(&mut self, largest: f64) -> bool {
        let scale = if self.config.x11.sharp { largest } else { 1.0 };
        let known = self.x11_scale();
        let Some(client) = &self.x11_client else {
            return false;
        };
        if known.to_bits() == scale.to_bits() {
            return false;
        }
        self.client_compositor_state(client).set_client_scale(scale);
        self.tell_x11_scale(known);
        true
    }

    pub(crate) fn tell_x11_scale(&mut self, before: f64) {
        let scale = self.x11_scale();
        let cursor = self.cursors.size();
        let image = self.cursors.default_image(scale);
        let (Some(xwm), Some(display)) = (&mut self.xwm, self.x11_display) else {
            return;
        };
        let short = |length: u32| u16::try_from(length).unwrap_or_default();
        let _ = xwm.set_cursor(
            &image.pixels_rgba,
            (short(image.width), short(image.height)).into(),
            (short(image.xhot), short(image.yhot)).into(),
        );
        if scale <= 1.0 && before <= 1.0 {
            return;
        }
        if let Err(error) = tell_settings(xwm, scale, cursor) {
            eprintln!("zestwm: telling X11 programs the scale: {error}");
        }
        let wanted = (scale > 1.0).then(|| {
            let [_, _, _, cursor] = settings(scale, cursor);
            [whole(DPI * scale), cursor]
        });
        std::thread::spawn(move || {
            if let Err(error) = write_resources(display, wanted) {
                eprintln!("zestwm: telling X11 programs the scale: {error}");
            }
        });
    }

    pub(crate) fn follow_x11_scale(&mut self) {
        if !self.scale_x11(self.largest_scale()) {
            return;
        }
        for monitor in &self.monitors {
            monitor.output.change_current_state(None, None, None, None);
        }
        self.fit_x11_windows();
    }

    pub(crate) fn fit_x11_windows(&self) {
        let panes = self.panes.iter();
        for surface in panes.filter_map(|pane| pane.window.x11_surface()) {
            let _ = surface.configure(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_that_only_know_whole_scales_get_the_rest_as_text_size() {
        assert_eq!(settings(2.0, 24), [196_608, 98_304, 2, 48]);
        assert_eq!(settings(1.25, 24), [122_880, 122_880, 1, 30]);
        assert_eq!(settings(2.5, 24), [245_760, 122_880, 2, 60]);
    }

    #[test]
    fn other_resources_are_kept() {
        let known = b"Xft.dpi: 96\nXTerm*font:\tfixed\nXft.dpish: 1\n";
        let both = resources(known, Some([192, 48]));
        let wanted = "XTerm*font:\tfixed\nXft.dpish: 1\nXft.dpi:\t192\nXcursor.size:\t48\n";
        assert_eq!(String::from_utf8(both.clone()).unwrap(), wanted);
        assert_eq!(
            resources(&both, None),
            b"XTerm*font:\tfixed\nXft.dpish: 1\n"
        );
        assert_eq!(resources(b"", None), b"");
    }
}
