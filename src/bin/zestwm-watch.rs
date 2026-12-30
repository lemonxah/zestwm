use std::fmt;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, ExitStatus};
use std::time::{Duration, Instant};

#[path = "../watched.rs"]
mod watched;

use watched::{CRASHED, VARIABLE, Watched};

const PROGRAM: &str = "zestwm";
const CALM: Duration = Duration::from_secs(60);
const MOST: u32 = 3;
const HANGUP: i32 = 1;
const INTERRUPT: i32 = 2;
const QUIT: i32 = 3;
const TERMINATE: i32 = 15;
const NOT_STARTED: u8 = 127;
const USAGE: &str = "\
usage: zestwm-watch [ARGUMENT...]

Runs zestwm with the arguments and starts it again after a crash. The first time
the windows come back as after zwmctl restart. After a second crash within a
minute it starts without them, after a third one the session ends. A session
that was locked is not started again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Crash {
    Signal(i32),
    Panic,
}

impl fmt::Display for Crash {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signal(signal) => write!(to, "signal {signal}"),
            Self::Panic => write!(to, "an error"),
        }
    }
}

fn crash_of(status: ExitStatus) -> Option<Crash> {
    match (status.signal(), status.code()) {
        (Some(HANGUP | INTERRUPT | QUIT | TERMINATE), _) => None,
        (Some(signal), _) => Some(Crash::Signal(signal)),
        (None, code) => (code == Some(CRASHED.into())).then_some(Crash::Panic),
    }
}

fn counted(before: u32, lasted: Duration) -> u32 {
    if lasted < CALM { before + 1 } else { 1 }
}

fn program() -> PathBuf {
    std::env::current_exe()
        .map(|own| own.with_file_name(PROGRAM))
        .ok()
        .filter(|file| file.is_file())
        .unwrap_or_else(|| PROGRAM.into())
}

fn code_of(status: ExitStatus) -> ExitCode {
    match status.code() {
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::FAILURE,
    }
}

fn main() -> ExitCode {
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    if words
        .first()
        .is_some_and(|word| word == "-h" || word == "--help")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let program = program();
    let mut crashes = 0;
    loop {
        let watched = Watched {
            by: std::process::id(),
            crashes,
        };
        let start = Instant::now();
        let ended = Command::new(&program)
            .args(&words)
            .env(VARIABLE, watched.written())
            .status();
        let status = match ended {
            Ok(status) => status,
            Err(error) => {
                eprintln!("zestwm-watch: {}: {error}", program.display());
                return ExitCode::from(NOT_STARTED);
            }
        };
        let Some(crash) = crash_of(status) else {
            return code_of(status);
        };
        crashes = counted(crashes, start.elapsed());
        if crashes >= MOST {
            eprintln!(
                "zestwm-watch: zestwm crashed {crashes} times in a row, last with {crash}: it stays off"
            );
            return ExitCode::FAILURE;
        }
        eprintln!("zestwm-watch: zestwm crashed with {crash}, it starts again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_crashes_start_it_again() {
        for signal in [4, 6, 7, 8, 9, 11] {
            let status = ExitStatus::from_raw(signal);
            assert_eq!(crash_of(status), Some(Crash::Signal(signal)));
        }
        for asked in [HANGUP, INTERRUPT, QUIT, TERMINATE] {
            assert_eq!(crash_of(ExitStatus::from_raw(asked)), None);
        }
        let code = |code: i32| crash_of(ExitStatus::from_raw(code << 8));
        assert_eq!(code(101), Some(Crash::Panic));
        assert_eq!([code(0), code(1), code(2)], [None; 3]);
    }

    #[test]
    fn a_long_session_starts_the_count_again() {
        assert_eq!(counted(0, Duration::ZERO), 1);
        assert_eq!(counted(1, CALM / 2), 2);
        assert_eq!(counted(2, CALM), 1);
    }
}
