use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Lines, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use zestwm::control::{VARIABLE, folder};

const ABOUT_SHARING: &str = "A program asks to see your screen. It sees only what you choose here, until it stops. Escape refuses.";

const USAGE: &str = "\
Controls zestwm.

Usage: zwmctl [OPTION...] COMMAND [ARGUMENT...]

  activewindow                  The window with focus
  app-shortcuts                 Global shortcuts that programs asked for
  binds                         Keyboard shortcuts
  captures                      Screens and windows that programs record or share
  clients                       Windows
  configerrors                  Mistakes in the settings file
  cursorpos                     Place of the pointer
  devices                       Keyboards, mice, pens and touch screens
  elements [WINDOW]             Elements of a window that stylesheets can choose
  events                        Print changes of windows, workspaces, screens,
                                captures and the theme until it is stopped
  getoption ID                  One setting
  instances                     Sessions of zestwm that run
  keyword ID VALUE              Change a setting until the next reload
  locked                        Whether the screen is locked
  monitors                      Screens
  options                       All settings
  pick [FORMAT] [copy]          Pick a colour from the screen and print it.
                                FORMAT is hex, rgb, hsl, hsv or cmyk
  reload                        Read the settings file again
  restart                       Start zestwm again with the installed version and
                                open the windows again where they were
  restart list                  Which windows return after a restart, and how
  restart with PID COMMAND      Use COMMAND for the windows of a program
  screenshot FILE [MONITOR]     Write a PNG picture of a screen. Without MONITOR,
                                the one with the pointer is used
  share                         Choose a screen or a window and print it for
                                xdg-desktop-portal-wlr. Asks in a dialog of
                                zestshell, or with slurp if it does not run
  shutdown                      Close all windows, wait until they are closed and
                                end the session
  shutdown then COMMAND         Also run COMMAND after the session has ended, such
                                as systemctl poweroff
  shutdown cancel               Stop waiting and keep the session
  stylesheet                    The settings and the theme.toml as a stylesheet, which
                                the style.css files change
  theme                         The theme with its own colours and the styles that
                                it has for the bar and notifications
  version                       Version of zestwm
  workspaces                    Workspaces with windows or on a screen

  dispatch close [WINDOW]       Close a window
  dispatch exec COMMAND         Start a program
  dispatch exit                 End the session
  dispatch float [WINDOW]       Floating on or off
  dispatch focus WINDOW         Go to a window
  dispatch focus-left           Go to the next window. Also -right, -up, -down
  dispatch focus-mode [click|pointer]
                                Focus the window that is clicked or the one below
                                the pointer, and save it. Without a word, change
                                to the other one
  dispatch focus-monitor NAME   Go to a screen
  dispatch fullscreen [WINDOW]  Fullscreen on or off
  dispatch join-left            Put the window into a tab with the left one. Also
                                -right, -up, -down
  dispatch layout NAME [WORKSPACE]
                                Layout of the tiles: split, main, centre, columns,
                                rows, grid or scroll. Also next-layout and
                                previous-layout
  dispatch map-device NAME SCREEN
                                Let a pen tablet or a touch screen cover a
                                screen, main or all, until it is removed
  dispatch maximise [WINDOW]    Maximise on a stacked workspace, or back
  dispatch mode NAME [WORKSPACE]
                                Mode of a workspace: tiled, tabbed or stacked.
                                Also turn-tabbed, turn-stacked and make-tiled
  dispatch move WINDOW X Y      Move a floating window
  dispatch move-left            Move the window with focus. Also -right, -up, -down
  dispatch move-to-workspace NUMBER [WINDOW]
                                Move a window to a workspace
  dispatch next-tab             Go to the next tab. Also previous-tab
  dispatch pick-colour          Pick a colour and copy it
  dispatch put-aside [WINDOW]   Put a window aside
  dispatch resize WINDOW W H    Resize a floating window
  dispatch screens on|off       Turn the screens on or off. A key or the mouse
                                turns them on again
  dispatch shortcuts            Take the shortcuts back from a program, or give
                                them to it
  dispatch terminal             Open a terminal
  dispatch turn-aside           Show or hide the window that was put aside
  dispatch turn-tab             Put the window into a tab with the one before, or
                                take it out
  dispatch workspace NUMBER     Go to a workspace
  dispatch zoom NUMBER          Make the screen with the pointer larger, from 1 to
                                16. Also zoom-in, zoom-out and zoom-off

  input point X Y               Put the pointer at a place
  input push X Y                Move the pointer
  input click BUTTON            BUTTON is left, right or middle
  input press BUTTON            Hold a button
  input release BUTTON          Let go of a button
  input scroll STEPS            Turn the wheel
  input key KEYS                Strike a key, such as Super+Return
  input hold KEYS               Hold keys, such as Super_L. let-go KEYS lets go
  input type TEXT               Type letters
  input pen near X Y            Bring a pen close to the tablet. Also move X Y
                                [PRESSURE], down, up, press, release and away
  input touch down FINGER X Y   Put a finger on the screen. Also move FINGER X Y
                                and up FINGER
  input pad press BUTTON        Press a button of the tablet. Also release BUTTON,
                                ring NUMBER DEGREES, strip NUMBER PLACE,
                                dial NUMBER STEPS and away
  input swipe FINGERS X Y       Swipe on a touchpad

WINDOW is the id from clients. Without it, the window with focus is used.
input works in a session started with zestwm --headless.

  -j, --json            Print JSON
  -q, --quiet           Print mistakes only
  -i, --instance NAME   Use this session, from instances
      --batch COMMANDS  Run several commands, with ; between them
  -h, --help            Show this text";

type Answers = Lines<BufReader<UnixStream>>;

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

fn failed(error: std::io::Error) -> String {
    format!("no answer from zestwm: {error}")
}

fn ask(words: &Value, options: &Options) -> Result<(Value, Answers), String> {
    let mut stream = UnixStream::connect(socket(options)?).map_err(failed)?;
    writeln!(stream, "{words}").map_err(failed)?;
    let mut lines = BufReader::new(stream).lines();
    let answer = lines
        .next()
        .ok_or("no answer from zestwm")?
        .map_err(failed)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|error| error.to_string())?;
    if let Some(error) = answer["error"].as_str() {
        return Err(error.to_owned());
    }
    Ok((answer["ok"].clone(), lines))
}

fn places(told: &Value, kind: &str, id: &str) -> String {
    let line = |one: &Value| {
        let number = |name: &str| one[name].as_i64();
        let (x, y) = (number("x")?, number("y")?);
        let (width, height) = (number("width")?, number("height")?);
        let id = one[id].as_str()?;
        Some(format!("{x},{y} {width}x{height} {kind}: {id}\n"))
    };
    let is_shown = |one: &&Value| one["visible"] != false && one["on"] != false;
    let told = told.as_array().into_iter().flatten().filter(is_shown);
    told.filter_map(line).collect()
}

fn side(screens: &[&Value], at: usize) -> Option<&'static str> {
    let is_row = screens.windows(2).all(|pair| {
        let start = pair[0]["x"].as_i64().zip(pair[0]["width"].as_i64());
        start
            .zip(pair[1]["x"].as_i64())
            .is_some_and(|((x, width), next)| next >= x + width)
    });
    let names: &[&str] = match screens.len() {
        2 => &["left", "right"],
        3 => &["left", "middle", "right"],
        _ => &[],
    };
    names.get(at).copied().filter(|_| is_row)
}

fn choices(screens: &Value, windows: &Value) -> Vec<(String, String)> {
    let word = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().trim().to_owned();
    let mut shown: Vec<&Value> = screens.as_array().into_iter().flatten().collect();
    shown.retain(|screen| screen["on"] != false);
    shown.sort_by_key(|screen| screen["x"].as_i64());
    let screens = shown.iter().enumerate().map(|(at, screen)| {
        let name = word(screen, "name");
        let place = side(&shown, at).map(|side| format!(" ({side})"));
        let model = [word(screen, "make"), word(screen, "model")].join(" ");
        let size = format!("{}x{}", screen["width"], screen["height"]);
        let about = [model.trim(), &size].join(" ");
        let line = format!(
            "Whole screen {name}{}: {}",
            place.unwrap_or_default(),
            about.trim()
        );
        (line, format!("Monitor: {name}"))
    });
    let windows = windows.as_array().into_iter().flatten();
    let windows = windows
        .filter(|window| window["visible"] != false)
        .filter_map(|window| {
            let id = window["identifier"].as_str()?;
            let title = [word(window, "class"), word(window, "title")].join(": ");
            let title = title.replace(char::is_control, " ");
            Some((format!("Window {title}"), format!("Window: {id}")))
        });
    screens.chain(windows).collect()
}

fn ask_in_a_dialog(screens: &Value, windows: &Value) -> Option<Result<String, String>> {
    let choices = choices(screens, windows);
    let mut dialog = Command::new("zestshell")
        .args(["dmenu", "-format", "i", "-no-custom", "-p"])
        .args(["What do you want to share?", "-mesg", ABOUT_SHARING])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = dialog.stdin.take() {
        for (line, _) in &choices {
            writeln!(stdin, "{line}").ok()?;
        }
    }
    let answer = dialog.wait_with_output().ok()?;
    if !answer.status.success() {
        let is_closed = answer.stderr.is_empty();
        return is_closed.then(|| Err("nothing was chosen".into()));
    }
    let number: usize = String::from_utf8_lossy(&answer.stdout)
        .trim()
        .parse()
        .ok()?;
    choices.into_iter().nth(number).map(|(_, told)| Ok(told))
}

fn ask_with_slurp(screens: &Value, windows: &Value) -> Result<String, String> {
    let known = places(screens, "Monitor", "name") + &places(windows, "Window", "identifier");
    let problem = |error: std::io::Error| format!("slurp: {error}");
    let mut chooser = Command::new("slurp")
        .args(["-r", "-f", "%l"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(problem)?;
    if let Some(mut stdin) = chooser.stdin.take() {
        stdin.write_all(known.as_bytes()).map_err(problem)?;
    }
    let chosen = chooser.wait_with_output().map_err(problem)?;
    if !chosen.status.success() {
        return Err("nothing was chosen".into());
    }
    Ok(String::from_utf8_lossy(&chosen.stdout)
        .trim_end()
        .to_owned())
}

fn share(options: &Options) -> Result<(), String> {
    let (screens, _) = ask(&json!(["monitors"]), options)?;
    let (windows, _) = ask(&json!(["clients"]), options)?;
    let chosen = ask_in_a_dialog(&screens, &windows)
        .unwrap_or_else(|| ask_with_slurp(&screens, &windows))?;
    say(&chosen).map(|_| ())
}

fn run(words: &[String], options: &Options) -> Result<(), String> {
    if words == ["instances"] {
        let known = instances().into_iter().map(|(name, _)| name).collect();
        return show(&known, options);
    }
    if words == ["share"] {
        return share(options);
    }
    let (answer, lines) = ask(&json!(words), options)?;
    if words != ["events"] {
        return show(&answer, options);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: i64) -> Value {
        json!({
            "name": name, "make": "MSI", "model": "MAG", "on": true,
            "x": x, "y": 0, "width": 1920, "height": 1080,
        })
    }

    #[test]
    fn the_choices_say_which_screen_and_window_they_are() {
        let screens = json!([
            screen("DP-1", 3840),
            screen("DP-2", 0),
            screen("DP-3", 1920)
        ]);
        let windows = json!([
            {"identifier": "a1", "class": "firefox", "title": "News\nand more", "visible": true},
            {"identifier": "b2", "class": "steam", "title": "Steam", "visible": false},
        ]);
        let choices = choices(&screens, &windows);
        let lines: Vec<&str> = choices.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(
            lines,
            [
                "Whole screen DP-2 (left): MSI MAG 1920x1080",
                "Whole screen DP-3 (middle): MSI MAG 1920x1080",
                "Whole screen DP-1 (right): MSI MAG 1920x1080",
                "Window firefox: News and more",
            ]
        );
        assert_eq!(choices[1].1, "Monitor: DP-3");
        assert_eq!(choices[3].1, "Window: a1");
    }

    #[test]
    fn screens_above_each_other_have_no_side() {
        let (one, two) = (screen("DP-1", 0), screen("DP-2", 0));
        assert_eq!(side(&[&one, &two], 0), None);
        assert_eq!(side(&[&one], 0), None);
    }
}
