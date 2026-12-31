use serde_json::Value;
use std::fs::{self, File, Permissions};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);
const PATIENCE: u32 = 100;
const STEP: Duration = Duration::from_millis(20);
const STILL: Duration = Duration::from_millis(2500);
const SMALL: u64 = 1024;
const NO_GRAPHICS: [&str; 2] = ["libEGL", "no graphics driver"];

static NUMBER: AtomicU32 = AtomicU32::new(0);

pub struct Session {
    pub folder: PathBuf,
    pub display: String,
    pub bus: String,
    program: Child,
    out: BufReader<ChildStdout>,
    bus_program: Option<Child>,
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    channels: usize,
    bytes: Vec<u8>,
}

pub fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(started.elapsed() < WAIT, "{what} did not happen");
        std::thread::sleep(STEP);
    }
}

fn first_line(from: &mut impl BufRead) -> String {
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    line.trim().to_owned()
}

fn start_bus(folder: &Path) -> Option<(Child, String)> {
    let address = format!("--address=unix:path={}/bus", folder.display());
    let mut program = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address", &address])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let address = first_line(&mut BufReader::new(program.stdout.take()?));
    Some((program, address))
}

impl Session {
    pub fn start(screens: &[&str], config: &str) -> Option<Self> {
        Self::start_with(screens, config, &[])
    }

    pub fn start_watched(screens: &[&str], config: &str) -> Option<Self> {
        let program = env!("CARGO_BIN_EXE_zestwm-watch");
        Self::start_as(program, screens, config, &[])
    }

    pub fn start_with(screens: &[&str], config: &str, own: &[(&str, &Path)]) -> Option<Self> {
        Self::start_as(env!("CARGO_BIN_EXE_zestwm"), screens, config, own)
    }

    fn start_as(
        program: &str,
        screens: &[&str],
        config: &str,
        own: &[(&str, &Path)],
    ) -> Option<Self> {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("zestwm-test-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(folder.join("zestwm")).unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        fs::write(folder.join("zestwm/config.toml"), config).unwrap();
        let (bus_program, bus) = start_bus(&folder).unzip();
        let bus = bus.unwrap_or_default();
        let told = folder.join("messages");
        let mut program = Command::new(program)
            .arg("--headless")
            .args(screens)
            .env("XDG_RUNTIME_DIR", &folder)
            .env("XDG_CONFIG_HOME", &folder)
            .env("XDG_DATA_HOME", folder.join("data"))
            .env("DBUS_SESSION_BUS_ADDRESS", &bus)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("ZESTWM_SOCKET")
            .envs(own.iter().copied())
            .stdout(Stdio::piped())
            .stderr(File::create(&told).unwrap())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(program.stdout.take().unwrap());
        let display = first_line(&mut out);
        let session = Self {
            folder,
            display,
            out,
            bus,
            program,
            bus_program,
        };
        if session.display.is_empty() {
            let told = fs::read_to_string(told).unwrap();
            assert!(NO_GRAPHICS.iter().any(|word| told.contains(word)), "{told}");
            eprintln!("this test needs EGL: {told}");
            return None;
        }
        until("the socket for zwmctl", || {
            session.try_ask(&["version"]).ok()
        });
        Some(session)
    }

    pub fn try_ask(&self, words: &[&str]) -> Result<Value, String> {
        let answer = Command::new(env!("CARGO_BIN_EXE_zwmctl"))
            .args(["--json", "--instance", &self.display])
            .args(words)
            .env("XDG_RUNTIME_DIR", &self.folder)
            .env_remove("ZESTWM_SOCKET")
            .output()
            .unwrap();
        if !answer.status.success() {
            return Err(String::from_utf8_lossy(&answer.stderr).into_owned());
        }
        let text = String::from_utf8(answer.stdout).unwrap();
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn ask(&self, words: &str) -> Value {
        let split: Vec<&str> = words.split(' ').collect();
        self.try_ask(&split)
            .unwrap_or_else(|error| panic!("{words}: {error}"))
    }

    pub fn picture(&self, screen: &str) -> Picture {
        let file = self.folder.join("picture.png");
        self.ask(&format!("screenshot {} {screen}", file.display()));
        Picture::read(&file)
    }

    pub fn status(&self, name: &str) -> u64 {
        let status = format!("/proc/{}/status", self.program.id());
        let status = fs::read_to_string(status).unwrap();
        let line = status.lines().find(|line| line.starts_with(name)).unwrap();
        let mut words = line.split_whitespace();
        words.nth(1).unwrap().parse().unwrap()
    }

    pub fn time(&self) -> u64 {
        let stat = fs::read_to_string(format!("/proc/{}/stat", self.program.id())).unwrap();
        let (_, rest) = stat.rsplit_once(')').unwrap();
        let spent = rest.split_whitespace().skip(11).take(2);
        spent.map(|ticks| ticks.parse::<u64>().unwrap()).sum()
    }

    pub fn settled(&self, name: &str) -> u64 {
        let mut last = (self.status(name), Instant::now());
        until("steady memory", || {
            let now = self.status(name);
            if now.abs_diff(last.0) > SMALL {
                last = (now, Instant::now());
            }
            (last.1.elapsed() > STILL).then_some(now)
        })
    }

    pub fn id(&self) -> u32 {
        self.program.id()
    }

    pub fn messages(&self) -> String {
        fs::read_to_string(self.folder.join("messages")).unwrap()
    }

    pub fn config(&self) -> String {
        fs::read_to_string(self.folder.join("zestwm/config.toml")).unwrap()
    }

    pub fn ends(&mut self) -> bool {
        let _ = self.out.read_to_end(&mut Vec::new());
        until("the end", || self.program.try_wait().unwrap()).success()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.try_ask(&["dispatch", "exit"]);
        for _ in 0..PATIENCE {
            if !matches!(self.program.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(STEP);
        }
        for program in [Some(&mut self.program), self.bus_program.as_mut()]
            .into_iter()
            .flatten()
        {
            let _ = program.kill();
            let _ = program.wait();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Picture {
    pub fn read(file: &Path) -> Self {
        let decoder = png::Decoder::new(BufReader::new(File::open(file).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut bytes).unwrap();
        Self {
            width: info.width as usize,
            height: info.height as usize,
            channels: info.color_type.samples(),
            bytes,
        }
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let start = (y * self.width + x) * self.channels;
        [
            self.bytes[start],
            self.bytes[start + 1],
            self.bytes[start + 2],
        ]
    }
}
