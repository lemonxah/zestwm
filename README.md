# zestwm

Tiling Wayland compositor, written in Rust with [Smithay](https://github.com/Smithay/smithay).

It runs in a window of another Wayland session. It cannot run on the screens by itself yet.

| Program | Task |
| --- | --- |
| `zestwm` | The compositor |
| `zwmctl` | Lists windows, screens and settings, and controls `zestwm` |

## Build

Needs Rust 1.97, `libxkbcommon`, `libdrm`, `mesa` or another EGL driver, and `xorg-xwayland` for X11 programs. The folder of [zestshell](https://github.com/lemonxah/zestshell) has to be beside this one, for its settings protocol.

```
just build
just run
```

`zestwm COMMAND` starts a program in the session.

## Windows

- Tiled: a new window splits the longer side of the window with focus
- Floating: dialogs and windows with a fixed size float by themselves
- Fullscreen: one window at a time. It goes back to its place afterwards. Windows of other programs open behind it, windows of the same program in front of it

## Shortcuts

While `zestwm` runs in a window, Alt takes the place of Super.

| Keys | Action |
| --- | --- |
| Super+Return | Open a terminal |
| Super+Q | Close the window |
| Super+F | Fullscreen on or off |
| Super+X | Floating on or off |
| Super+arrow | Go to the window in that direction |
| Super+M | End the session |
| Super+left button | Move a floating window |
| Super+right button | Resize a floating window |

## Settings

`~/.config/zestwm/config.toml`. A change of the file is used within a second. If it has a mistake, the settings from before stay in use. Every key is optional.

```toml
terminal = "zestterm"

[windows]
gap = 12
border = 2
active = "#00d9fb"
inactive = "#3d494c"
focus-follows-mouse = true

[keyboard]
layout = "us"
variant = ""
options = ""
repeat-delay = 600
repeat-rate = 25

[shortcuts]
close = "Super+Q"

[commands]
"Super+E" = "zestfiles"
```

The names for `[shortcuts]` are in `zwmctl options`. An empty text turns a shortcut off.

### Displays

```toml
[displays]
main = "DP-3"
arrangement = [["DP-2", "DP-3", "DP-1"]]

[displays.DP-3]
on = true
mode = "2560x1440@120"
scale = 1.25
rotation = 90
vrr = false
```

- These settings are read and checked, but not used yet, because `zestwm` only runs in a window
- `arrangement` has the rows of screens from top to bottom, each from left to right. A screen that is missing is added to the last row
- Without `main`, or when that screen is not connected, the largest screen is the main screen
- Without `mode`, or when the screen does not have this mode, the screen chooses it
- `scale` is between 0.5 and 4, and `rotation` is 0, 90, 180 or 270 degrees clockwise
- If every connected screen is off, the main screen stays on

The settings app of zestshell shows the same settings while `zestwm` runs, after this file is installed:

```
install -Dm644 data/settings/zestwm.toml ~/.local/share/zestshell/settings/zestwm.toml
```

## zwmctl

```
zwmctl clients
zwmctl -j activewindow
zwmctl dispatch fullscreen
zwmctl dispatch exec zestfiles
zwmctl keyword windows.gap 20
zwmctl --batch "dispatch float 3 ; dispatch move 3 100 100"
zwmctl events
```

`zwmctl --help` lists all commands. `keyword` changes a setting until the file is read again.

The socket is `$XDG_RUNTIME_DIR/zestwm/<display>.sock`, and its path is in `ZESTWM_SOCKET` for programs in the session. A request is one line with a JSON list of words. The answer is one line, `{"ok": ...}` or `{"error": "..."}`. After `["events"]` there is one more line for each change.

## Limits

- One screen, the window it runs in
- No workspaces
- No bars, wallpapers or lock screens, because layer-shell and session-lock are missing
- No screen sharing
- No HDR and no variable refresh rate
- The pointer cannot turn further than the edge of the window in games

## Tests

```
just check
just test
```

## Licence

MIT
