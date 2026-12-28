use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use zestwm::control::{VARIABLE, folder};

const USAGE: &str = "\
Controls zestwm.

Usage: zwmctl [OPTION...] COMMAND [ARGUMENT...]

  activewindow                  The window with focus
  binds                         Keyboard shortcuts
  clients                       Windows
  configerrors                  Mistakes in the settings file
  cursorpos                     Place of the pointer
  events                        Print changes of windows until it is stopped
  getoption ID                  One setting
  instances                     Sessions of zestwm that run
  keyword ID VALUE              Change a setting until the next reload
  monitors                      Screens
  options                       All settings
  reload                        Read the settings file again
  version                       Version of zestwm

  dispatch close [WINDOW]       Close a window
  dispatch exec COMMAND         Start a program
  dispatch exit                 End the session
  dispatch float [WINDOW]       Floating on or off
  dispatch focus WINDOW         Go to a window
  dispatch focus-left           Go to the next window. Also -right, -up, -down
  dispatch fullscreen [WINDOW]  Fullscreen on or off
  dispatch move WINDOW X Y      Move a floating window
  dispatch resize WINDOW W H    Resize a floating window
  dispatch terminal             Open a terminal

WINDOW is the id from clients. Without it, the window with focus is used.

  -j, --json            Print JSON
  -q, --quiet           Print mistakes only
  -i, --instance NAME   Use this session, from instances
      --batch COMMANDS  Run several commands, with ; between them
  -h, --help            Show this text";

#[derive(Default)]
struct Options {
    is_json: bool,
    is_quiet: bool,
    instance: Option<String>,
}

fn instances() -> Vec<(String, PathBuf)> {
    let mut known: Vec<(String, PathBuf)> = folder()
        .and_then(|folder| fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| UnixStream::connect(entry.path()).is_ok())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((name.strip_suffix(".sock")?.to_owned(), entry.path()))
        })
        .collect();
    known.sort();
    known
}

fn socket(options: &Options) -> Result<PathBuf, String> {
    if options.instance.is_none()
        && let Some(path) = std::env::var_os(VARIABLE)
    {
        return Ok(path.into());
    }
    let mut known = instances();
    if let Some(wanted) = &options.instance {
        return known
            .into_iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, path)| path)
            .ok_or_else(|| format!("there is no session {wanted}"));
    }
    match known.len() {
        0 => Err("zestwm is not running".into()),
        1 => Ok(known.remove(0).1),
        _ => Err("more than one zestwm is running. Choose one with --instance".into()),
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(all) => {
            let has_objects = all.iter().any(Value::is_object);
            let parts: Vec<String> = all.iter().map(plain).collect();
            parts.join(if has_objects { "\n\n" } else { "\n" })
        }
        Value::Object(all) => {
            let lines: Vec<String> = all
                .iter()
                .map(|(name, value)| format!("{name}: {}", plain(value)).trim_end().to_owned())
                .collect();
            lines.join("\n")
        }
        other => other.to_string(),
    }
}

fn say(line: &str) -> Result<bool, String> {
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{line}").and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

fn show(value: &Value, options: &Options) -> Result<(), String> {
    if options.is_quiet {
        return Ok(());
    }
    let text = if options.is_json {
        format!("{value:#}")
    } else if value.is_null() {
        "ok".into()
    } else {
        plain(value)
    };
    if !text.is_empty() {
        say(&text)?;
    }
    Ok(())
}

fn run(words: &[String], options: &Options) -> Result<(), String> {
    if words == ["instances"] {
        let known = instances().into_iter().map(|(name, _)| name).collect();
        return show(&known, options);
    }
    let failed = |error: std::io::Error| format!("no answer from zestwm: {error}");
    let mut stream = UnixStream::connect(socket(options)?).map_err(failed)?;
    writeln!(stream, "{}", json!(words)).map_err(failed)?;
    let mut lines = BufReader::new(stream).lines();
    let answer = lines
        .next()
        .ok_or("no answer from zestwm")?
        .map_err(failed)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|error| error.to_string())?;
    if let Some(error) = answer["error"].as_str() {
        return Err(error.to_owned());
    }
    if words != ["events"] {
        return show(&answer["ok"], options);
    }
    for line in lines {
        if !say(&line.map_err(failed)?)? {
            break;
        }
    }
    Ok(())
}

fn commands() -> Result<(Options, Vec<Vec<String>>), String> {
    let mut options = Options::default();
    let mut words = std::env::args().skip(1).peekable();
    let mut batch = None;
    while let Some(word) = words.next_if(|word| word.starts_with('-')) {
        let mut value = || words.next().ok_or(format!("{word} needs a value"));
        match word.as_str() {
            "-j" | "--json" => options.is_json = true,
            "-q" | "--quiet" => options.is_quiet = true,
            "-i" | "--instance" => options.instance = Some(value()?),
            "--batch" => batch = Some(value()?),
            "-h" | "--help" => return Ok((options, Vec::new())),
            _ => return Err(format!("{word} is not known. See zwmctl --help")),
        }
    }
    let commands = match batch {
        None => vec![words.collect()],
        Some(batch) => batch
            .split(';')
            .map(|command| command.split_whitespace().map(str::to_owned).collect())
            .collect(),
    };
    let commands: Vec<Vec<String>> = commands
        .into_iter()
        .filter(|command: &Vec<String>| !command.is_empty())
        .collect();
    if commands.is_empty() {
        return Err("no command. See zwmctl --help".into());
    }
    Ok((options, commands))
}

fn main() -> ExitCode {
    let (options, commands) = match commands() {
        Ok((_, commands)) if commands.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(found) => found,
        Err(error) => {
            eprintln!("zwmctl: {error}");
            return ExitCode::from(2);
        }
    };
    for command in &commands {
        if let Err(error) = run(command, &options) {
            eprintln!("zwmctl: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
