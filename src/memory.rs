use crate::effects::Effects;
use crate::state::State;
use crate::text;
use smithay::backend::renderer::Renderer;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const DRIVERS: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
const DRIVER_FOLDERS: &str = "__EGL_VENDOR_LIBRARY_DIRS";
const KNOWN_FOLDERS: [&str; 2] = ["/etc/glvnd/egl_vendor.d", "/usr/share/glvnd/egl_vendor.d"];
const CARDS: &str = "/sys/class/drm";
const NVIDIA: &str = "/dev/nvidiactl";
const BUSY_FOR: u32 = 60;

static CHOSEN: OnceLock<PathBuf> = OnceLock::new();

#[derive(Default)]
pub struct Tidy {
    drawn: u64,
    busy: u32,
    is_done: bool,
}

#[cfg(target_env = "gnu")]
#[allow(unsafe_code)]
fn limit_heap() {
    const LARGE: i32 = 128 * 1024;
    const SPARE: i32 = 512 * 1024;
    const HEAPS: i32 = 2;
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE);
        libc::mallopt(libc::M_TRIM_THRESHOLD, SPARE);
        libc::mallopt(libc::M_ARENA_MAX, HEAPS);
    }
}

#[cfg(target_env = "gnu")]
#[allow(unsafe_code)]
fn return_heap() {
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(not(target_env = "gnu"))]
fn limit_heap() {}

#[cfg(not(target_env = "gnu"))]
fn return_heap() {}

fn files_in(folder: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    files.sort();
    files
}

fn drivers_of_cards(folder: &str) -> Vec<String> {
    files_in(folder)
        .into_iter()
        .filter_map(|card| fs::canonicalize(card.join("device/driver")).ok())
        .filter_map(|driver| Some(driver.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

fn library_for(drivers: &[String], folders: &[&str]) -> Option<PathBuf> {
    let is_nvidia = |driver: &String| driver.starts_with("nvidia");
    if drivers.is_empty() || !drivers.iter().all(is_nvidia) {
        return None;
    }
    let mut files = folders.iter().flat_map(|folder| files_in(folder));
    files.find(|file| {
        let is_known = file.extension().is_some_and(|kind| kind == "json");
        is_known && fs::read_to_string(file).is_ok_and(|text| text.contains("EGL_nvidia"))
    })
}

pub fn prepare() {
    limit_heap();
    let is_chosen = [DRIVERS, DRIVER_FOLDERS]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if is_chosen || !Path::new(NVIDIA).exists() {
        return;
    }
    if let Some(file) = library_for(&drivers_of_cards(CARDS), &KNOWN_FOLDERS) {
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var(DRIVERS, &file);
        }
        CHOSEN.get_or_init(|| file);
    }
}

pub(crate) fn hide_drivers(command: &mut Command) {
    if CHOSEN.get().is_some() {
        command.env_remove(DRIVERS);
    }
}

impl State {
    pub(crate) fn keep_tidy(&mut self) {
        let drawn = self.monitors.iter().map(|monitor| monitor.drawn).sum();
        let is_still = std::mem::replace(&mut self.tidy.drawn, drawn) == drawn;
        self.tidy.busy = if is_still { 0 } else { self.tidy.busy + 1 };
        if !is_still {
            self.tidy.is_done = false;
        }
        if self.tidy.busy >= BUSY_FOR {
            self.tidy.busy = 0;
            return_heap();
        } else if is_still && !self.tidy.is_done {
            self.tidy.is_done = true;
            self.free_pictures();
            return_heap();
        }
    }

    fn free_pictures(&mut self) {
        if !self.shows_frames() {
            return;
        }
        let freed = self.with_renderer(|_, renderer| {
            Effects::sweep(renderer);
            renderer.cleanup_texture_cache().map_err(text)
        });
        if let Err(error) = freed {
            eprintln!("zestwm: pictures that are not used stay in memory: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_cards_of_one_maker_choose_the_library() {
        let folder = std::env::temp_dir().join(format!("zestwm-memory-{}", std::process::id()));
        let libraries = folder.join("libraries");
        fs::create_dir_all(&libraries).unwrap();
        let write = |name: &str, library: &str| {
            let text = format!("{{\"ICD\": {{\"library_path\": \"{library}\"}}}}");
            fs::write(libraries.join(name), text).unwrap();
        };
        write("10_nvidia.json", "libEGL_nvidia.so.0");
        write("50_mesa.json", "libEGL_mesa.so.0");
        let cards = folder.join("cards");
        let add = |card: &str, driver: &str| {
            let driver = folder.join("drivers").join(driver);
            fs::create_dir_all(&driver).unwrap();
            fs::create_dir_all(cards.join(card).join("device")).unwrap();
            symlink(driver, cards.join(card).join("device/driver")).unwrap();
        };
        let found = || {
            let drivers = drivers_of_cards(&cards.to_string_lossy());
            library_for(&drivers, &[&libraries.to_string_lossy()])
        };
        assert_eq!(found(), None);
        add("card0", "nvidia");
        assert_eq!(found(), Some(libraries.join("10_nvidia.json")));
        add("card1", "amdgpu");
        assert_eq!(found(), None);
        fs::remove_dir_all(&folder).unwrap();
    }
}
