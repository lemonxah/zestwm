# zestwm

Tiling Wayland compositor, written in Rust with [Smithay](https://github.com/Smithay/smithay).

It runs on the screens as a session of its own, in a window of another session, or without screens for tests.

| Program | Task |
| --- | --- |
| `zestwm` | The compositor |
| `zwmctl` | Lists windows, screens and settings, and controls `zestwm` |

`zestwm COMMAND` starts a program in the session.

## Start

- Login screen: choose `zestwm`. The package installs `share/wayland-sessions/zestwm.desktop`
- Text console: run `zestwm`
- In another session: run `zestwm`. It opens a window

`journalctl -b -t zestwm` shows the messages of a session that was started from the login screen. Ctrl+Alt+F1 to F12 change to another console.

A session on the screens starts `graphical-session.target` of systemd, so services of the user that belong to it start as well.

## Install

Packages for 64-bit Intel and AMD are on the [releases page](https://github.com/lemonxah/zestwm/releases).

| System | Install |
| --- | --- |
| Arch | `zestwm` in the AUR |
| Ubuntu 24.04 and 26.04 | `sudo add-apt-repository ppa:lemonxah/tools`, then `sudo apt install zestwm` |
| Debian 12 and 13 | the `.deb` for that version |
| Fedora | the `.rpm` |
| Others | the tarball: unpack it and run `sudo ./install.sh` |

### Tarball

`sudo ./install.sh` copies the programs, the entry for the login screen, the systemd target and the portal settings to `/usr/local`, and the settings for screen sharing to `/etc/xdg/xdg-desktop-portal-wlr/zestwm`. `sudo ./install.sh /opt/zestwm` uses another folder than `/usr/local`; the portal and systemd do not look there by themselves.

- Remove: `sudo ./install.sh --uninstall`, with the same folder if one was given. Use the tarball of the installed version
- Update: run `sudo ./install.sh` of the new version. If `/etc/xdg/xdg-desktop-portal-wlr/zestwm` was changed, it stays as it is
- Try it without installing: `bin/zestwm` opens a window in the running session
- If the login screen does not show `zestwm`, it does not look in `/usr/local/share/wayland-sessions`: `sudo ln -s /usr/local/share/wayland-sessions/zestwm.desktop /usr/share/wayland-sessions/`. Delete this link when you remove zestwm

It needs glibc 2.35 or newer and these from the system: `libinput`, `libseat`, `libudev`, `libgbm`, `libxkbcommon`, `libwayland`, EGL and OpenGL ES drivers such as `mesa`, `Xwayland` for X11 programs, and `xdg-desktop-portal-wlr` with `slurp` for screen sharing.

## Build

Needs Rust 1.97, the development files of `libxkbcommon`, `libinput`, `libseat`, `libudev` and `libgbm`, an EGL driver such as `mesa`, and `Xwayland` for X11 programs.

```
just build
just run
```

`just install` builds the Arch package from this folder and installs it with pacman. `just uninstall` removes it. On other distributions, `just install-files` copies the programs to `/usr/local`.

`crates/settings-protocol` is a copy from [zestshell](https://github.com/lemonxah/zestshell). `just sync-settings` updates it from a zestshell folder beside this one.

## Windows

- Tiled: a new window splits the longer side of the window with focus. Drag the border between two windows to change their sizes
- Floating: dialogs and windows with a fixed size float by themselves
- Fullscreen: one window at a time. It goes back to its place afterwards. Windows of other programs open behind it, windows of the same program in front of it

## Workspaces and screens

Each screen shows one workspace. A workspace belongs to the screen that has it in `workspaces`, or else to the screen on which it was opened first. If a screen is disconnected, its workspaces go to another screen, and come back with it.

Bars, launchers, wallpapers and lock screens work through layer-shell and session-lock. If the lock screen crashes, the screens stay locked and black. Start a lock screen again from another console to unlock them.

## Shortcuts

While `zestwm` runs in a window, Alt takes the place of Super.

| Keys | Action |
| --- | --- |
| Super+Return | Open a terminal |
| Super+Q | Close the window |
| Super+F | Fullscreen on or off |
| Super+X | Floating on or off |
| Super+arrow | Go to the window in that direction |
| Super+Shift+C | Pick a colour and copy it |
| Super+M | End the session |
| Super+Shift+arrow | Move the window in that direction |
| Super+1 to 9 | Go to a workspace |
| Super+Shift+1 to 9 | Move the window to a workspace |
| Alt+Tab | Go to the next window |
| Super+Tab | Go to the window before |
| Super+J | Put two windows beside or below each other |
| Super+left button | Move a window. A tiled window follows the pointer and changes places with the one it is dropped on. Dropped elsewhere on the same screen, it goes back to its tile |
| Super+right button | Resize a window |

## Colour picker

The picture on the screen stands still while you pick. A lens shows the pixels around the pointer and the colour of the one in the middle.

| Keys | Action |
| --- | --- |
| Left button, Return, Space | Take the colour |
| Arrows, `h` `j` `k` `l` | Move by one pixel, with Shift by ten |
| Mouse wheel, `+` `-` | Change the magnification |
| Right button, Escape | Stop without a colour |

`Super+Shift+C` copies the colour. `zwmctl pick` prints it, and waits until it is picked:

```
zwmctl pick
zwmctl pick rgb copy
```

The formats are `hex`, `rgb`, `hsl`, `hsv` and `cmyk`. With `copy` the colour is also copied. If nothing is picked, `zwmctl` ends with status 1.

The text in the label uses the `monospace` font of fontconfig. Without the program `fc-match` there is no label.

## Settings

`~/.config/zestwm/config.toml`. A change of the file is used within a second. If it has a mistake, the settings from before stay in use. Every key is optional.

```toml
terminal = "zestterm"

[windows]
gap = 12
outer-gap = 12
border = 2
rounding = 10
active = "#00d9fb"
inactive = "#3d494c"
opacity = 100
inactive-opacity = 100
focus-follows-mouse = true
resize-on-border = true
over-fullscreen = "steam_app_220"

[shadow]
enabled = true
range = 18
falloff = 3
opacity = 73
colour = "#000000"

[blur]
windows = true
panels = true
size = 5
passes = 2
vibrancy = 12
noise = 1

[animations]
enabled = true
speed = 100
curve = "smooth"
windows = "grow"
movement = true
workspaces = "slide"
panels = true

[panels]
plain = "selection, hyprpicker"

[keyboard]
layout = "us"
variant = ""
options = ""
repeat-delay = 600
repeat-rate = 25
repeated-shortcuts = "Super+F11, Super+F12"
locked-shortcuts = "Super+F10"

[pointer]
hardware-cursor = false
speed = 0
acceleration = true
natural-scroll = false
tap = true

[picker]
format = "hex"
zoom = 10
size = 200

[shortcuts]
close = "Super+Q"

[commands]
"Super+E" = "zestfiles"

[startup]
bar = "zestshell"

[environment]
QT_QPA_PLATFORMTHEME = "xdgdesktopportal"

[rules]
discord = 7
```

- The names for `[shortcuts]` are in `zwmctl options`. An empty text turns a shortcut off
- `gap` is the space between windows, and `outer-gap` the space to the edges of the screen
- Windows in fullscreen have no border, rounded corners, shadow or opacity
- `over-fullscreen` has the apps whose new windows open above their own fullscreen window, on its screen and floating, with commas between them. The names are the same as in `[rules]`. It is empty by default: new windows open on the screen with the pointer, and behind a fullscreen window if there is one. If the program asks for the focus for its new window, as Firefox does, the other window leaves fullscreen. Dialogs always open above their window
- `[blur]` works behind windows and panels that are not opaque. `vibrancy` makes the blurred colours stronger, and `noise` hides steps between them. Both are in percent
- `curve` is `smooth`, `gentle`, `overshoot` or `linear`. `windows` is `grow`, `fade` or `none`, for windows that open and close. `workspaces` is `slide`, `slide-vertical`, `fade` or `none`
- `plain` has the names of panels without blur and animations
- `repeated-shortcuts` repeat while the keys are held. `locked-shortcuts` also work while the screen is locked, as do media keys
- `speed` is between -100 and 100
- `hardware-cursor` lets the graphics card draw the pointer
- `[startup]` has the programs that start with the session, each with a name
- `[environment]` has variables for the programs that `zestwm` starts and for services of the user
- `[rules]` has the workspace for new windows of an app. The name is the class in `zwmctl clients`, in upper or lower case. A window that opens on another workspace does not take the focus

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
vrr = "fullscreen"
hdr = true
sdr-brightness = 203
sdr-saturation = 100
workspaces = [1, 2, 3]
```

- In a window these settings are not used
- `vrr` is `"off"`, `"fullscreen"` or `"always"`. It needs a screen with a variable refresh rate
- `hdr` needs a screen with PQ and BT.2020 and a driver that can switch it. If the switch fails, the screen stays without HDR and the reason is in the log. `zwmctl monitors` shows whether HDR is on
- `sdr-brightness` is the brightness of white in nits for programs without HDR, between 80 and 600. `sdr-saturation` is the strength of their colours in percent, between 50 and 200. Both are used while HDR is on
- Programs with HDR in a tile or a floating window get softer highlights when they are brighter than the screen. A fullscreen window is not changed
- `arrangement` has the rows of screens from top to bottom, each from left to right. A screen that is missing is added to the last row
- Without `main`, or when that screen is not connected, the largest screen is the main screen
- Without `mode`, or when the screen does not have this mode, the screen chooses it
- `scale` is between 0.5 and 4, and `rotation` is 0, 90, 180 or 270 degrees clockwise
- If every connected screen is off, the main screen stays on

The settings app of zestshell shows the same settings while `zestwm` runs. The packages install the file it needs for this, `share/zestshell/settings/zestwm.toml`.

## Screenshots and screen sharing

`grim` and other programs with `ext-image-copy-capture` or `wlr-screencopy` take pictures. `zwmctl screenshot FILE` does so without another program. `wayvr` shows the screens through `wlr-screencopy` and does not ask which screen to share.

Screen sharing needs PipeWire, `xdg-desktop-portal`, `xdg-desktop-portal-wlr` and `slurp`. The package has the settings for them:

- `share/xdg-desktop-portal/zestwm-portals.conf` chooses the portals
- `/etc/xdg/xdg-desktop-portal-wlr/zestwm` starts `zwmctl share` to choose what to share. It lists the screens and the visible windows in a dialog of zestshell. Escape refuses
- If zestshell does not run, `zwmctl share` uses `slurp`: a click on a window shares the window, and a click beside the windows, or on the bar, shares the screen

`xdg-desktop-portal-wlr` 0.8.4 loses its connection if a program pauses and continues a stream while nothing on the screen changes. Its development version has a fix.

## Without screens

```
zestwm --headless [--config FILE] [WIDTHxHEIGHT[@RATE]...] [-- COMMAND]
zestwm --headless 1920x1080 2560x1440@120 -- foot
```

Each size is one screen, `HEADLESS-1` and so on. Without a size there is one of 1920x1080. The name of the display is printed on the first line. `zwmctl input` moves the pointer and strikes keys, and `zwmctl screenshot` shows the result:

```
zwmctl -i wayland-2 input key Super+Return
zwmctl -i wayland-2 input point 400 300
zwmctl -i wayland-2 input click left
zwmctl -i wayland-2 screenshot picture.png
```

It draws with the graphics card, or with the software driver of Mesa if there is none. The session does not start services of the user or the programs of `[startup]`.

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

`zwmctl --help` lists all commands. `keyword` changes a setting until the file is read again. `dispatch focus-mode` changes `focus-follows-mouse` and saves it in the file.

The socket is `$XDG_RUNTIME_DIR/zestwm/<display>.sock`, and its path is in `ZESTWM_SOCKET` for programs in the session. A request is one line with a JSON list of words. The answer is one line, `{"ok": ...}` or `{"error": "..."}`. After `["events"]` there is one more line for each change.

### Shutdown

```
zwmctl shutdown
zwmctl shutdown then systemctl poweroff
zwmctl shutdown cancel
```

`shutdown` asks all windows to close and ends the session when they are closed, so that programs can save their work. `then` runs a command after the session has ended. `dispatch exit` and `Super+M` end the session without asking the programs.

- When windows stay open on another workspace, for example because they ask whether to save, that workspace is shown
- If no window closes for 60 seconds, the shutdown stops and the session goes on. `shutdown cancel` does this at once. Closed windows stay closed
- `Super+M` during a shutdown ends the session without waiting longer. The command of `then` still runs
- Programs that `zestwm` started and that have no window get SIGTERM after the last window has closed. Programs that go on without their window, for example in the tray, get it 2 seconds later. The session ends when they have ended, and after 7 seconds at the latest

`zwmctl shutdown` does not ask whether you are sure. With zestshell, `zestshell confirm` asks first. A shortcut in the settings of zestwm:

```toml
[commands]
"Super+Shift+M" = 'zestshell confirm --yes "Log out" --no Cancel "Log out?" && zwmctl shutdown'
```

The log-out button in `~/.config/zestshell/shell.toml`:

```toml
[programs]
log-out = 'zestshell confirm --yes "Log out" --no Cancel "Log out?" && zwmctl shutdown'
```

If zestshell does not run, nothing is asked and the session goes on. `Super+M` still ends it.

## Limits

- HDR is for Wayland programs with `color-management-v1`. X11 programs have none
- Screenshots, screen sharing and the colour picker show HDR programs without HDR
- No ICC profiles
- While HDR is on, the graphics card does not draw the pointer
- One graphics card
- Pointers with an animated picture stand still, and there is no picture below the pointer while something is dragged
- In a window of another session, the pointer cannot turn further than the edge of the window in games

## Tests

```
just check
just test
just test-vm
```

`just test-vm` starts the session on the screens of virtual machines, and needs QEMU with KVM and ImageMagick. The first run downloads an image of Arch Linux to `target/vm`. `just test-vm console` runs one scenario.

## Releases

```
just release --alpha
just release --beta
just release
```

Each one picks the next version, tags it and pushes. GitHub Actions then runs the tests, builds the tarball and the Debian and RPM packages, and publishes them on the releases page. If one of them fails, nothing is published. A version such as `0.2.0` can be added, and `--dry-run` shows the next version without releasing it. Text in `pkg/notes/v<version>.md` becomes the release notes.

- A stable release also goes to the AUR, after GitHub has published it. `just aur` does this step alone
- `just ppa` signs the source package and uploads it to the [Ubuntu PPA](https://launchpad.net/~lemonxah/+archive/ubuntu/tools). `just ppa --rev 2` uploads the same version again
- `just packages` builds all packages in containers, with Podman or Docker, into `target/packages`
- `pkg/deb/test-source-build.sh ubuntu:24.04` tries the build of the PPA on this computer

## Licence

MIT
