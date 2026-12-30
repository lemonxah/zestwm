use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;
use zestwm::restart::{self, Last};
use zestwm::watched::CRASHED;
use zestwm::{config, headless, memory, nested, session, watch};

const USAGE: &str = "\
usage: zestwm [COMMAND [ARGUMENT...]]
       zestwm --headless [--config FILE] [WIDTHxHEIGHT[@RATE]...] [-- COMMAND [ARGUMENT...]]

Tiling Wayland session. COMMAND is started in it.

From the login screen or a console it uses all monitors. In another session it
opens a window with a session in it. With --headless it shows nothing: zwmctl
takes screenshots and sends keys and pointer movements. Every size is a monitor,
1920x1080 without a size. The first line it prints is the name for
zwmctl --instance.";

fn start_headless(words: &[OsString]) -> Result<Last, String> {
    let (own, command) = match words.iter().position(|word| word == "--") {
        Some(at) => (&words[..at], words[at + 1..].to_vec()),
        None => (words, Vec::new()),
    };
    let mut own: Vec<String> = own
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let mut file = config::file();
    if own.first().is_some_and(|word| word == "--config") {
        if own.len() < 2 {
            return Err("--config needs a file".into());
        }
        file = PathBuf::from(own.remove(1));
        own.remove(0);
    }
    headless::run(&headless::read_screens(&own)?, file, command)
}

fn is_in_a_session() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

fn main() -> ExitCode {
    let command: Vec<OsString> = std::env::args_os().skip(1).collect();
    let is_headless = command.first().is_some_and(|word| word == "--headless");
    match command.first() {
        Some(word) if word == "-h" || word == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(word) if word == "-V" || word == "--version" => {
            println!("zestwm {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(word) if !is_headless && word.as_encoded_bytes().starts_with(b"-") => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        _ => {}
    }
    memory::prepare();
    restart::prepare();
    watch::prepare();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    let ended = if is_headless {
        start_headless(&command[1..])
    } else if is_in_a_session() {
        nested::run(command)
    } else {
        session::run(command)
    };
    if let Ok(Last::Failed(error)) = &ended {
        eprintln!("zestwm: {error}");
        return ExitCode::from(CRASHED);
    }
    match ended.and_then(Last::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            watch::forget();
            eprintln!("zestwm: {error}");
            ExitCode::FAILURE
        }
    }
}
