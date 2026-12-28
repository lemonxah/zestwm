use std::ffi::OsString;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: zestwm [COMMAND [ARGUMENT...]]

Opens a window with a tiling Wayland session in it. COMMAND is started in that session.";

fn main() -> ExitCode {
    let command: Vec<OsString> = std::env::args_os().skip(1).collect();
    match command.first() {
        Some(word) if word == "-h" || word == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(word) if word.as_encoded_bytes().starts_with(b"-") => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        _ => {}
    }
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    match zestwm::nested::run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("zestwm: {error}");
            ExitCode::FAILURE
        }
    }
}
