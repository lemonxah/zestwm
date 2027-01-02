# zestwm

Tiling Wayland compositor, written in Rust with [Smithay](https://github.com/Smithay/smithay).

It runs on the screens as a session of its own, in a window of another session, or without screens for tests.

| Program | Task |
| --- | --- |
| `zestwm` | The compositor |
| `zestwm-watch` | Runs `zestwm` and starts it again after a crash |
| `zwmctl` | Lists windows, screens and settings, and controls `zestwm` |

`zestwm COMMAND` starts a program in the session.

## Start

- Login screen: choose `Zest`. The package installs `share/wayland-sessions/zestwm.desktop`
- Text console: run `zestwm-watch`, or `zestwm` without a restart after a crash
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
- If the login screen does not show `Zest`, it does not look in `/usr/local/share/wayland-sessions`: `sudo ln -s /usr/local/share/wayland-sessions/zestwm.desktop /usr/share/wayland-sessions/`. Delete this link when you remove zestwm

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

Each workspace has one of three modes, and each mode has a shortcut and a command:

| Mode | Windows | Change |
| --- | --- | --- |
| `tiled` | Beside each other in a layout, without title bars | Super+D, with the layout it had |
| `tabbed` | One window at a time, with a row of tabs above it | Super+W, and again for tiled |
| `stacked` | Free places, one above the other, with title bars | Super+S, and again for tiled |

- Tiled: Super+N and Super+Shift+N go through the layouts below. Drag the border between two windows to change their sizes
- Tabbed: a click on a tab, the wheel above the tabs, Super+Tab, Super+Grave and Super+left or right change the window. Super+Shift+left or right moves the tab
- Stacked: the title bar moves the window, and has buttons to put it aside, to maximise it and to close it. A double click on the bar maximises, as does Super+Shift+F. The look, the buttons and the clicks can be changed, see [Title bars](#title-bars). The places are kept when the workspace changes to another mode and back. Programs that draw their own title bar do not get a second one
- Floating: dialogs and windows with a fixed size float by themselves
- Fullscreen: one window at a time. It goes back to its place afterwards. Windows of other programs open behind it, windows of the same program in front of it. If fullscreen was turned on with the shortcut, the title bar, a taskbar or `zwmctl`, requests of the program to leave it are not followed until one second after the program has taken the new size. After four such requests they are
- Tabs in one place: Super+Ctrl+arrow puts the window with focus into one place with the window in that direction, and Super+T with the window before. Super+T takes it out again. The other windows stay tiled. A window that is dropped on the title bar or the tabs of another one joins it as well. A click, the wheel above the tabs, Super+Tab and Super+Grave change the tab. With `tabs = false` in `[bars]` there are small marks above the window instead of the row. Marks need a `gap` or `outer-gap` above the window, otherwise they are drawn over its edge
- Aside: Super+Shift+Minus hides the window with focus. Super+Minus shows it, floating on the current workspace, and hides it again. With several windows aside, it shows the one that has waited longest. A window that was put aside on a stacked workspace goes back to its workspace and place when it is chosen in the bar of zestshell, in another taskbar or with `zwmctl dispatch focus`

Taskbars with `wlr-foreign-toplevel-management` list, focus, close and minimise windows. To minimise is to put aside. They maximise windows on stacked workspaces. The minimise button of a program works on stacked workspaces. On tiled and tabbed ones the window stays, and the program is told that it is still shown.

| Layout | Tiles |
| --- | --- |
| `split` | A new window splits the longer side of the window with focus |
| `main` | One large window, the others in a column beside it |
| `centre` | One large window in the middle, the others on both sides |
| `columns` | All windows beside each other |
| `rows` | All windows below each other |
| `grid` | Rows and columns of the same size |
| `scroll` | Wide columns in a row that is longer than the screen. The row moves to the window with focus |

Super+J turns `main` and `centre` by a quarter.

## Workspaces and screens

Each screen shows one workspace. A workspace belongs to the screen that has it in `workspaces` or in its share of them, see [Displays](#displays), or else to the screen on which it was opened first. If a screen is disconnected, its workspaces go to another screen, and come back with it.

Taskbars with `ext-workspace` list workspaces and change them. `wlr-randr`, `kanshi` and other programs with `wlr-output-management` change mode, scale, rotation, place and variable refresh rate of the screens. Such a change lasts until the settings are read again. Free places become rows of screens, as in `arrangement`. Mirrored screens and modes that the screen does not list are refused.

Several graphics cards can have screens. One card draws all of them. If more than one card with a screen can draw, it is the one the system started with. Another card is used from the moment a screen is connected to it, and can be added and removed while the session runs. If the first card is removed, the session ends.

Bars, launchers, wallpapers and lock screens work through layer-shell and session-lock. If the lock screen crashes, the screens stay locked and black. Start a lock screen again from another console to unlock them.

### Zoom

Super+Ctrl+Equal, or Super and the wheel, make the screen with the pointer larger, up to 16 times. Super+Ctrl+Minus makes it smaller, and Super+Ctrl+0 shows all screens whole again. The part below the pointer stays below the pointer, and the picture follows it. Screenshots, screen sharing and the colour picker show the usual size. `zoom-wheel = false` in `[pointer]` leaves the wheel to the programs. The zoom needs an additional drawing step for each picture.

### X11 programs on scaled screens

X11 has no scale for each screen. `zestwm` lets X11 programs draw for the largest scale of all screens and tells them the text size (`Xft.dpi`, and `Xft/DPI`, `Gdk/WindowScalingFactor` and `Gtk/CursorThemeSize` of XSETTINGS). On screens with a smaller scale the picture is made smaller.

- Programs read the text size when they start. Start them again after a change of the scale
- Programs that ignore it are too small. `sharp = false` in `[x11]` draws all X11 programs at the usual size and enlarges them, which is less sharp

## Shortcuts

While `zestwm` runs in a window, Alt takes the place of Super.

| Keys | Action |
| --- | --- |
| Super+Return | Open a terminal |
| Super+Q | Close the window. A panel such as a launcher is closed instead when it has the keyboard or is below the pointer |
| Super+F | Fullscreen on or off |
| Super+X | Floating on or off |
| Super+arrow | Go to the window in that direction |
| Super+Shift+C | Pick a colour and copy it |
| Super+M | End the session |
| Super+Shift+arrow | Move the window in that direction |
| Super+1 to 9, Super+0 | Go to a workspace. 0 is workspace 10 |
| Super+Shift+1 to 9, Super+Shift+0 | Move the window to a workspace |
| Super+W | Tabbed or tiled workspace |
| Super+S | Stacked or tiled workspace |
| Super+D | Tiled workspace, with the layout it had |
| Super+N, Super+Shift+N | Go to the next layout for tiles, or the one before |
| Super+Shift+F | Maximise on a stacked workspace, or back |
| Super+Ctrl+arrow | Put the window into a tab with the one in that direction |
| Super+T | Put the window into a tab with the one before, or take it out |
| Super+Grave, Super+Shift+Grave | Go to the next tab, or the one before |
| Super+Ctrl+Equal, Minus, 0 | Make the screen larger, smaller, or show it whole |
| Super+Shift+Minus | Put the window aside |
| Super+Minus | Show or hide the window that was put aside |
| Super+Escape | Take the shortcuts back from a program, or give them to it |
| Alt+Tab | Go to the next window |
| Super+Tab | Go to the next tab. If the window has no tabs, go to the window before |
| Super+J | Put two windows beside or below each other |
| Super+left button | Move a window. A tiled window follows the pointer. The window it is dropped on is split along its longer side, and the dropped window gets the half at the pointer. Two windows that share one split change places instead. Dropped elsewhere on the same screen, it goes back to its tile |
| Super+right button | Resize a window |

Keys for typing need Super, Alt or Ctrl: letters, digits, signs, space, the number pad, and keys such as Tab, Return, Insert, Menu and the arrows. Shift alone is not enough. Function keys, media keys, Print, Pause and Scroll Lock work alone. This applies to `[shortcuts]`, `[commands]` and `[app-shortcuts]`. The settings app and `zwmctl keyword` refuse other keys. In the file they are left out, and `zwmctl configerrors` shows them.

The actions from Super+W to Super+Minus give way: if one of these keys has a command in `[commands]`, the command is used.

### Shortcuts of programs

There are two ways in which a program gets keys while another window has the focus, or all keys while its own window has it.

**Global shortcuts.** A program asks for them through the portal `org.freedesktop.portal.GlobalShortcuts`, for example for push to talk. `zestwm` is the backend of this portal. It needs `xdg-desktop-portal`.

- A program does not get keys by itself. The first time it asks, a notification shows the keys it suggests. "Allow" uses them, "Choose keys" opens the settings app, and "Refuse" gives none. A suggested key that is in use already or is for typing is not given, and the notification says so
- If the program suggests other keys for a shortcut later, the notification comes again. "Refuse" then keeps the keys it had
- If the program removes a shortcut, its keys are removed from the file and from the settings app. If the program adds it again, the notification comes again. A program that quits keeps its keys. Programs without an app id keep the keys of removed shortcuts
- The Shortcuts page in the settings app of zestshell lists the shortcuts of each program under its name. There the keys can be set, changed and turned off. Record beside a shortcut waits for the keys
- In the file they are in `[app-shortcuts]`, as `"program:shortcut" = "Ctrl+Alt+M"`
- `zwmctl app-shortcuts` lists them
- The program is told when the keys are pressed and when they are released
- Programs that do not use this portal, and X11 programs that grab keys, get no keys while another window has the focus

**All shortcuts.** A virtual machine or a remote desktop can ask for all keys while its window has the focus (`keyboard-shortcuts-inhibit`, and grabs of X11 programs). Super+Escape takes the shortcuts back, and gives them to the program again. `programs-take-shortcuts = false` in `[keyboard]` refuses this to all programs.

## Pens, touch and gestures

- Pen tablets work with pressure, tilt, eraser and buttons in programs with `tablet-v2`. In other programs the pen moves the pointer
- Buttons, rings, strips and dials on the tablet itself go to the window with focus, if its program knows them (`tablet-v2`). Many drawing programs do not, so each of them can send keys instead: `[pads]` in the settings, or the page Keyboard and mouse of the settings app. A button holds its keys until it is let go. A ring sends them every 15 degrees, a strip every twentieth of its length, a dial at every click. Dials need libinput 1.26 and a build with `--features dials`, which `just build` turns on if it can. The packages for Debian 12 and Ubuntu 24.04 and the archive do not have them
- Touch screens work in programs with touch. A finger does not move the pointer
- A pen tablet or a touch screen covers the main screen. `[devices]` in the settings, or the page Keyboard and mouse of the settings app, chooses another screen or all of them. `zwmctl dispatch map-device NAME SCREEN` does so until the device is removed or the session ends
- Swipe with three fingers to the left or right on a touchpad: go to the next workspace or the one before. The workspaces follow the fingers: let go after a third of the way or with a quick flick to change, or earlier to stay. `swipe-fingers` in `[pointer]` is the number of fingers, and 0 turns it off. `natural-scroll` turns the scroll direction of mice around and `touchpad-natural-scroll` that of touchpads. Other gestures go to the program

## Input methods

Input methods with `input-method-v2`, such as Fcitx 5, write into programs with `text-input-v3`. Virtual keyboards such as `wtype` and `wvkbd` use `virtual-keyboard-v1`, and remote control programs `wlr-virtual-pointer`. Programs in a sandbox that use `security-context`, such as those of Flatpak, do not get these protocols, nor the ones for screenshots, taskbars, screens and lock screens.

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

Without this file the settings are read from `zestwm/config.toml` in the folders of `XDG_CONFIG_DIRS`, which is `/etc/xdg` if it is not set. The first change in the settings app copies them to the own file.

```toml
terminal = "zestterm"

[theme]
name = "glass"
dynamic = true
style = "zestwm/style.css"
colours = "zestshell/theme.toml"

[windows]
gap = 12
outer-gap = 12
border = 2
rounding = 10
active = "accent"
inactive = "border"
opacity = 100
inactive-opacity = 100
focus-follows-mouse = true
resize-on-border = true
over-fullscreen = "steam_app_220"

[gradient]
enabled = false
middle = "accent 50% accent-second"
end = "accent-second"
angle = 45

[shadow]
enabled = true
range = 18
falloff = 3
opacity = 73
colour = "#000000"

[glow]
enabled = false
range = 7
falloff = 3
opacity = 13
colour = "accent"

[blur]
windows = true
panels = true
size = 5
passes = 2
vibrancy = 12
noise = 1

[dim]
enabled = false
strength = 25

[particles]
enabled = false
kind = "sparks"
amount = 60
colour = "accent"

[animations]
enabled = true
speed = 100
curve = "smooth"
windows = "grow"
movement = true
workspaces = "slide"
panels = true
wobble = false
dodge = true

[layout]
mode = "tiled"
tiles = "split"
dynamic-workspaces = false

[workspaces]
2 = "main"
3 = "stacked"

[bars]
tabs = true

[x11]
sharp = true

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
programs-take-shortcuts = true
bell = ""

[pointer]
hardware-cursor = false
speed = 0
acceleration = true
natural-scroll = false
touchpad-natural-scroll = false
tap = true
swipe-fingers = 3
zoom-wheel = true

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

[app-shortcuts]
"com.discordapp.Discord:mute" = "Ctrl+Alt+M"

[devices]
"Drawing Tablet Pen" = "DP-3"

[pads]
"Drawing Tablet Pad:button-1" = "Ctrl+Z"
"Drawing Tablet Pad:button-2" = "space"
"Drawing Tablet Pad:ring-1-right" = "plus"

[[window]]
app = "mpv"
float = true
size = [960, 540]
place = [-20, -20]
```

- The names for `[shortcuts]` are in `zwmctl options`. An empty text turns a shortcut off
- `gap` is the space between windows, and `outer-gap` the space to the edges of the screen
- `opacity` is for the window with focus and `inactive-opacity` for the others, from 10 to 100 percent. `[blur]` blurs what is behind. A rule for windows with `opacity` wins over both
- Windows in fullscreen have no border, rounded corners or shadow, and are always opaque
- `[gradient]` colours the border of the window with focus from `active` over `middle` to `end`. `angle` is in degrees
- `[glow]` draws light around the window with focus
- `over-fullscreen` has the apps whose new windows open above their own fullscreen window, on its screen and floating, with commas between them. The names are the same as in `[rules]`. It is empty by default: new windows open on the screen with the pointer, and behind a fullscreen window if there is one. If the program asks for the focus for its new window, as Firefox does, the other window leaves fullscreen. Dialogs always open above their window
- `[blur]` works behind windows and panels that are not opaque. `vibrancy` makes the blurred colours stronger, and `noise` hides steps between them. Both are in percent
- `curve` is `smooth`, `gentle`, `overshoot` or `linear`. `windows` is `grow`, `fade` or `none`, for windows that open and close. `workspaces` is `slide`, `slide-vertical`, `fade` or `none`
- `[dim]` darkens windows without focus. `strength` is between 5 and 80 percent
- `[particles]` lets particles fall from the left, the right and the bottom edge of the window with focus. They are never above its content or its upper edge. `kind` is `sparks`, `snow`, `embers` or `petals`. `amount` is about the number in the air at once, between 10 and 200. There are none in fullscreen, at edges without space, or without `[animations]`. While they fall, the screen is drawn all the time, which uses more power
- `wobble` bends windows while they are dragged with the mouse, until they come to rest
- `dodge` is for the mode `stacked`. When a covered window comes to the front, the windows above it slide aside and go back behind it. Their places do not change, and clicks go to these places also during the movement
- `mode` in `[layout]` is the mode of new workspaces, and `tiles` their layout. `[workspaces]` has a mode or a layout for one workspace. They are used when a workspace is opened for the first time, and when they change
- `dynamic-workspaces` in `[layout]` gives each display the workspaces up to the last one with windows and one empty one after them, so a display starts with two. When a workspace before the last one becomes empty, it is removed: the ones after it move one number down, and if it was open, the next one is shown. A workspace from which a window was put aside is not empty. The numbers of `[displays]` are not used then, and a shortcut for a workspace that is not there goes to the empty one
- `[theme]` and `[bars]` are described in [Themes](#themes), [Colours](#colours) and [Title bars](#title-bars)
- `plain` has the names of panels without blur and animations
- `repeated-shortcuts` repeat while the keys are held. `locked-shortcuts` also work while the screen is locked, as do media keys
- `speed` is between -100 and 100
- `hardware-cursor` lets the graphics card draw the pointer
- `bell` is a command that runs when a program rings the bell
- `[devices]` has the screen that a pen tablet or a touch screen covers: the name of a screen, `main` or `all`. The names of the devices are in `zwmctl devices`
- `[pads]` has keys for the parts of a pen tablet: `NAME:button-1`, `NAME:ring-1-left` and `-right`, `NAME:strip-1-up` and `-down`, `NAME:dial-1-left` and `-right`
- `[startup]` has the programs that start with the session, each with a name
- `[environment]` has variables for the programs that `zestwm` starts and for services of the user
- `[rules]` has the workspace for new windows of an app. The name is the class in `zwmctl clients`, in upper or lower case. A window that opens on another workspace does not take the focus

### Themes

`name` in `[theme]` is the theme for windows, title bars, tabs and panels. It also has colours, and styles for the bar and the notifications of zestshell. The settings app shows all themes with a picture on the page Appearance, in the tab Theme.

| Theme | In the settings app | Look |
| --- | --- | --- |
| `glass` | Glass | Blurred title bars with light on the upper part |
| `flat` | Flat | Opaque title bars in one colour |
| `dots` | Coloured dots | Glass with round, coloured buttons on the left |
| `wide` | Wide buttons | Glass with buttons as high as the bar |
| `catppuccin` | Catppuccin | Pastel colours, large corners and coloured dots |
| `dracula` | Dracula | Purple and pink on a dark ground, with a gradient |
| `everforest` | Everforest | Soft greens, with the title on the left |
| `gruvbox` | Gruvbox | Warm colours without corners, with a line below the bar |
| `nord` | Nord | Cool blues, thin borders and small corners |
| `one` | Atom One | Neutral colours, with buttons as high as the bar |
| `rose-pine` | Rosé Pine | Muted rose and violet, with blurred bars and large corners |
| `solarized` | Solarized | Square buttons and a line below the bar |
| `tokyo-night` | Tokyo Night | Blue and violet on a dark ground, with a bright line and title |

`dynamic` in `[theme]` chooses the colours. With `true`, the usual value, they come from the file in `colours`, which zestshell writes for the wallpaper. With `false` they come from the theme. See [Colours](#colours).

An own theme is a stylesheet `NAME.css`, or a folder `NAME` with at least one of these files:

| File | |
| --- | --- |
| `style.css` | The stylesheet, see [Stylesheets](#stylesheets) |
| `theme.toml` | Optional `name` and `about` for the settings app, `based-on` with the name of another theme, and the tables below |
| Pictures | SVG or PNG files for the stylesheet or for [title bars](#title-bars) |

```toml
name = "Ocean"
about = "Blue title bars"
based-on = "flat"

[windows]
rounding = 4

[bars]
height = 28

[colours]
background = "#101c26"
accent = "#4fc3f7"

[light]
background = "#eef6fa"
accent = "#0277a8"

[shell]
bar = "flat"
notifications = "outline"
```

| Table | |
| --- | --- |
| `[windows]` | `border`, `rounding`, `active` and `inactive`. They are used while the key is not in `[windows]` of `config.toml` |
| `[bars]` | The keys in [Title bars](#title-bars) |
| `[colours]` | Colours for `dynamic = false`, with the names in [Colours](#colours) and `#rrggbb` |
| `[light]` | The same for light mode. It is used while `background` in the file of `colours` in `[theme]` is light |
| `[shell]` | `bar` and `notifications`: `glass`, `flat`, `transparent`, `neon`, `outline`, `gradient` or `round`. zestwm only passes them on, see `theme` in [zwmctl](#zwmctl) |

A theme has all of this from the one it is based on, and replaces single keys. Names of colours that are missing have the fixed colours.

The folders for themes are `~/.config/zestwm/themes`, `~/.local/share/zestwm/themes`, `/usr/local/share/zestwm/themes` and `/usr/share/zestwm/themes`. If a name is in several of them, the first one is used. Changes of the theme and its pictures are used within a second. If a theme cannot be read, `zwmctl configerrors` shows why, and `glass` is used.

### Stylesheets

A stylesheet in CSS changes the desktop, windows, title bars, tabs and what is around panels. Four are read one after the other. A later one wins over the earlier ones, whatever the selectors are. Within one of them the weight of the selectors counts, as in CSS:

1. The settings in `config.toml` and `theme.toml`, as `zwmctl stylesheet` prints them
2. `style.css` of the theme, after those of the themes it is based on
3. The file in `style` of `[theme]`. It is `~/.config/zestwm/style.css`, and is used with every theme
4. The title bars that `[bars]` in `config.toml` changes: `preset`, and the keys that are there. All others stay as the stylesheets have them

```css
window {
  border: 2px solid var(--border);
  border-radius: 12px;
  box-shadow: 0 12px 32px alpha(black, 60%);
}

window:focus {
  border-image: linear-gradient(120deg, var(--accent), var(--accent-second)) 1;
  glow: 0 0 24px alpha(var(--accent), 40%);
}

titlebar {
  height: 34px;
  background: alpha(var(--surface), 80%);
  buttons: icon / aside maximise close;
}

button.close:hover {
  background: var(--danger);
}

window[app="firefox"] titlebar {
  background: #30201080;
}

workspace:tiled {
  gap: 16px;
}
```

What has a mistake is left out, and the rest is used. `zwmctl configerrors` shows the file, the line and the mistake. The settings app shows it on the card of the theme.

`enabled = false` in `[shadow]`, `[glow]` or `[gradient]`, and `windows = false` or `panels = false` in `[blur]`, turn the effect off for every stylesheet. If they are `true` or not there, the stylesheet decides.

#### Elements

`zwmctl elements` prints the elements of the window with focus as they are at the moment.

```
desktop
  monitor
    workspace
      window
        titlebar
          buttons.left    button, icon, spacer
          tab             icon, title
          icon, title
          buttons.right   button, icon, spacer
        mark
    panel
```

| Element | |
| --- | --- |
| `desktop` | The colour behind everything. `:root` is the same element |
| `monitor` | `[name="DP-1"]` |
| `workspace` | `[number="3"]`, `:tiled`, `:tabbed`, `:stacked` |
| `window` | `[app="…"]`, `[title="…"]`, `:focus`, `:maximised`, `:fullscreen`, `:floating`, `:tiled`, `:tabbed`, `:stacked`, `:dragged`, `:opening`, `:closing` |
| `titlebar` | `.tabs` with more than one window |
| `button` | `.aside`, `.maximise`, `.fullscreen`, `.tab`, `.close`, `:hover`, `:active` |
| `tab`, `mark` | `[app="…"]`, `[title="…"]`, `:selected`, `:hover` |
| `icon`, `title` | Icon and title of the program |
| `panel` | `[name="…"]` such as a bar or a menu, `:opening`, `:closing` |

Selectors work as in CSS: `*`, `>`, `+`, `~`, `,`, `[name^="x"]`, `:not()`, `:is()`, `:where()`, `:has()`, `:first-child`, `:last-child`, `:only-child`, `:nth-child()`, `!important`, and rules within rules with `&`.

#### Properties

| Property | Elements |
| --- | --- |
| `color`, `font-family`, `font-size`, `font-weight`, `font-style`, `text-align`, `text-transform`, `text-shadow` | All. The elements inside take them over |
| `background`, `background-color` | `desktop`, `titlebar` and everything in it, `mark` |
| `background-image` | `titlebar` and everything in it. `linear-gradient()` or `url()`, several with commas |
| `background-slice` | As above. Width of the ends of a picture that are not stretched |
| `border` with its sides, `border-width`, `border-color` | `window` with the same border on all sides, `titlebar` and everything in it |
| `border-image` | `window`. `linear-gradient()` around the window |
| `border-radius` | `window`, `titlebar` and everything in it, `mark` |
| `box-shadow`, `glow` | `window`, `titlebar` and everything in it. At most 6 with commas between them. `glow` is a second list of shadows with a switch of its own |
| `shadow-falloff`, `glow-falloff` | As above. How fast a shadow ends, 0.1 to 10. One number for each shadow |
| `backdrop-filter` | `window`, `titlebar`, `panel`. `blur(20px)`, `saturate(150%)`, `noise(2%)` |
| `opacity` | `window`, `panel`, `titlebar` and everything in it, `mark` |
| `dim` | `window`. How dark it is, such as `25%`, or `none` |
| `width`, `height` | `titlebar`, `buttons`, `button`, `spacer`, `icon`, `mark` |
| `margin` | `titlebar` and everything in it, `mark` |
| `padding` | `workspace`, `titlebar`, `buttons`, `tab`, `title` |
| `gap` | `workspace`, `buttons` |
| `display` | `none` hides a `titlebar`, `button`, `icon`, `title` or `mark` |
| `buttons` | `titlebar`. The buttons on the left and on the right, such as `icon / aside close`. Also `buttons-left` and `buttons-right` |
| `content` | `button`, `icon`. `url()` of a picture in place of the sign, or `none` |
| `sign-size` | `button` |
| `transition` | `look 200ms` for colours and sizes, `place 300ms` for the movement of windows |
| `animation` | `window`, `workspace`, `panel` |
| `wobble` | `window`. `on` or `off` |

Lengths are in `px` or `%`, and `calc()` works with one unit. Colours are those of CSS, also `rgb()`, `hsl()`, `color-mix()` and `contrast-color()`, and the functions of GTK `alpha(red, 50%)`, `shade(red, 0.8)`, `mix(red, blue, 0.5)`, `lighter(red)` and `darker(red)`.

The names in [Colours](#colours) are variables, such as `var(--accent)`. A stylesheet can change them with `:root { --accent: #ff2fb0; }`, for one window too, and add its own. A name that is changed in `:root` also changes the signs on the buttons and the pictures.

#### Animations

`animation` has a name, a time, and optionally a curve, `infinite`, `reverse` or `alternate`. The curves are `ease`, `ease-in`, `ease-out`, `ease-in-out`, `linear`, `smooth`, `gentle`, `overshoot` and `cubic-bezier()`. These names are there:

| Name | For |
| --- | --- |
| `grow`, `shrink`, `fade-in`, `fade-out` | `window:opening`, `window:closing`, `panel:opening`, `panel:closing` |
| `slide`, `slide-vertical`, `fade` | `workspace`, when it changes |
| `spin` | `window`. Turns the gradient of the border |

`@keyframes` adds others for windows and panels. Its steps can change `opacity`, `transform` with `translate()` and `scale()`, and `border-angle`:

```css
@keyframes drop {
  from { opacity: 0; transform: translate(0, -60px) scale(0.9); }
}

window:opening {
  animation: drop 400ms overshoot;
}

window:focus {
  animation: spin 6s linear infinite;
}
```

An animation with `infinite` draws the screen all the time, which uses more power.

`@import "colours.css";` reads another file, `@media (prefers-color-scheme: light)` depends on the colour `background`, and `@define-color name red;` with `@name` works as in GTK.

Not there are `inset` shadows, round and conic gradients, `em` and `rem`, `::before` and `::after`.

### Colours

A colour in `config.toml` and `theme.toml` is `#rrggbb`, a name, or a mix of two: `"accent 40% surface"` is 40 % `accent` and 60 % `surface`. This works in `[windows]`, `[gradient]`, `[shadow]`, `[glow]`, `[particles]` and `[bars]`.

The names are `background`, `surface`, `surface-raised`, `text`, `text-muted`, `accent`, `accent-second`, `accent-text`, `border`, `success`, `warning` and `danger`. With `dynamic = false` in `[theme]` they are those of the theme, and a theme without colours has the fixed ones. Otherwise they are read from the file in `colours` of `[theme]`, which has lines such as `accent = "#00d9fb"`. The path is inside `~/.config`, starts with `~/`, or is a whole path. The usual file is the one that zestshell writes for the wallpaper. Names that are not in the file, and all names if `colours` is empty, have fixed colours. A change of the file is used within a second.

The settings app shows the colour that a name has at the moment. A colour that is chosen there is written as `#rrggbb` and no longer follows the file or the theme.

### Title bars

`[bars]` in `config.toml` changes the title bars of the theme that is chosen. It wins over the stylesheet of the theme. Only `preset` and the keys that are there change something. In `theme.toml`, `[bars]` has the title bars of the theme, and a stylesheet wins over it.

`preset` is a look for title bars. It lies between the theme and the other keys, and does not change windows:

| `preset` | Look |
| --- | --- |
| `theme` | That of the theme |
| `flat` | One opaque colour |
| `transparent` | Only the title and the buttons |
| `glass` | Blurred, with light on the upper part |
| `neon` | Dark, with a glow in the accent colour |
| `underline` | A line in the accent colour below the bar |
| `dots` | Only the buttons are changed |
| `wide` | Buttons as high as the bar. The bar itself is not changed |

When a preset is chosen in the settings app, the keys that it sets are removed from `config.toml`. Without the settings app, keys that are there win over the preset.

These are the keys, with the values of `glass`:

```toml
[bars]
preset = "theme"
tabs = true
height = 30
margin = 6
title = "centre"
font = ""
font-size = 0
bold = false
text = "text"
inactive-text = "text-muted"
text-shadow = 45
active = "accent 45% surface"
active-end = "accent-second 30% surface"
inactive = "surface"
inactive-end = "surface"
gradient = "across"
opacity = 74
inactive-opacity = 72
blur = true
shine = 22
line = 0
line-colour = "accent 50% surface"
left = "icon"
right = "aside, maximise, close"
button-shape = "round"
button-size = 22
button-space = 6
button-plate = "hover"
button-sign = "always"
button = "text"
button-opacity = 20
inactive-button = ""
aside = ""
maximise = ""
fullscreen = ""
tab = ""
close = "danger"
double-click = "maximise"
middle-click = "none"
right-click = "none"
wheel = "none"
picture-edge = 0
```

- `tabs` shows the titles above tiles with tabs
- `height` is between 18 and 60, and `margin` is the space at the ends of the bar
- `title` is `left`, `centre`, `right` or `hidden`. An empty `font` is the usual font of the system, and a `font-size` of 0 fits the height
- `gradient` is `none`, `down` or `across`. It goes from `active` to `active-end`, and from `inactive` to `inactive-end` without focus
- `opacity`, `text-shadow`, `shine` and `button-opacity` are in percent. `blur` blurs what is behind a bar that is not opaque, with the numbers of `[blur]`. `shine` is light on the upper part of the bar
- `line` is the thickness of a line below the bar
- `left` and `right` have the buttons in their order, with commas between them: `icon`, `aside`, `maximise`, `fullscreen`, `tab`, `close` and `space`. `icon` is the icon of the program, and `space` leaves room. The older `buttons = "left"` or `"right"` still works for bars without `left` and `right`
- `button-shape` is `round`, `rounded`, `square` or `full`, which is as high as the bar
- `button-plate` is the background of the buttons and `button-sign` the sign on them. Both are `always`, `hover` or `never`
- `button` is the background of buttons without a colour of their own, with `button-opacity`. `aside`, `maximise`, `fullscreen`, `tab` and `close` are the own colours, which are opaque. `inactive-button` is the background without focus. These can be empty
- `double-click`, `middle-click` and `right-click` are `none`, `maximise`, `aside`, `fullscreen`, `tab` or `close`. `wheel` is `none` or `maximise`: up maximises, and down goes back. Above several tabs, a middle click closes the tab and the wheel changes it

Pictures are SVG or PNG files beside `theme.toml`:

- `bar` is the whole bar. It takes the place of the colours, the gradient and the shine. `picture-edge` is the width of the parts at both ends that are not stretched, in pixels of the picture
- `aside`, `maximise`, `restore`, `fullscreen`, `tab` and `close` are buttons. They take the place of the background and the sign. `restore` is for maximised windows
- `-inactive` after the name is for windows without focus, `-over` for a button below the pointer, and `-down` for a pressed button, such as `close-over.svg`. If one is missing, the picture without the ending is used
- In an SVG, `class="accent" fill="currentColor"` gives a shape the colour `accent`. This works with all names of colours. Text in an SVG is not drawn

Themes of other desktops are not read. zestwm has no buttons for windows on all workspaces, for windows that stay above or below others, or for rolling a window up.

### Rules for windows

Each `[[window]]` is a rule for new windows. If several rules fit, a later one replaces the values of the earlier ones. The settings app has them on the page Window rules, together with the entries of `[rules]`. Rules are added, changed and removed there. It needs the form `[[window]]` in the file. An entry of `[rules]` becomes a `[[window]]` when it gets more than a workspace.

| Key | Value |
| --- | --- |
| `app`, `title` | Which windows. `*` stands for any text, upper and lower case are the same. One of them is needed |
| `workspace` | Number of the workspace. It replaces `[rules]` |
| `float`, `fullscreen` | `true` or `false` |
| `focus` | `false`: the window does not take the focus when it opens |
| `aside` | `true`: the window opens aside |
| `size` | Width and height. The window floats |
| `place` | Distance from the left and the top of the screen. Negative numbers count from the right and the bottom. The window floats |
| `opacity` | 10 to 100 percent |
| `blur` | `false`: no blur behind the window |
| `bar` | `true`: a title bar on stacked workspaces also if the program draws its own. `false`: none |
| `tearing` | `true` or `false`, whatever the program asks for. See `tearing` below |

### Displays

```toml
[displays]
main = "DP-3"
arrangement = [["DP-2", "DP-3", "DP-1"]]
workspaces = 10
order = ["DP-2", "DP-3", "DP-1"]

[displays.DP-3]
on = true
mode = "2560x1440@120"
scale = 1.25
rotation = 90
vrr = "fullscreen"
tearing = false
profile = ""
hdr = true
sdr-brightness = 203
sdr-saturation = 100
workspaces = [1, 2, 3]
```

- In a window these settings are not used
- `vrr` is `"off"`, `"fullscreen"` or `"always"`. It needs a screen with a variable refresh rate
- `tearing` shows the pictures of a fullscreen program at once instead of with the next refresh, which shortens the delay. Parts of two pictures can be visible at the same time. The program has to ask for it with `tearing-control`, as games without vertical synchronisation do, or a `[[window]]` rule sets it. It needs a driver with asynchronous atomic page flips (`DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP`), otherwise the setting is not offered. It is not used while anything else is on the screen, such as the pointer or a notification, nor with HDR, a colour profile, a rotated screen, a picture of another size than the screen, or on a second graphics card. `zwmctl monitors` shows whether it is in use
- `profile` is the path of an ICC file for the screen. Colours are changed from sRGB to the screen, with the calibration curves (`vcgt`) of the file. It needs an additional drawing step for each picture. While HDR is on it is not used. Screenshots do not have it. If the file cannot be used, the reason is in the log
- `hdr` needs a screen with PQ and BT.2020 and a driver that can switch it. If the switch fails, the screen stays without HDR and the reason is in the log. `zwmctl monitors` shows whether HDR is on
- `sdr-brightness` is the brightness of white in nits for programs without HDR, between 80 and 600. `sdr-saturation` is the strength of their colours in percent, between 50 and 200. Both are used while HDR is on
- Programs with HDR in a tile or a floating window get softer highlights when they are brighter than the screen. A fullscreen window is not changed
- `arrangement` has the rows of screens from top to bottom, each from left to right. A screen that is missing is added to the last row
- Without `main`, or when that screen is not connected, the largest screen is the main screen
- Without `mode`, or when the screen does not have this mode, the screen chooses it
- `scale` is between 0.5 and 4, and `rotation` is 0, 90, 180 or 270 degrees clockwise
- If every connected screen is off, the main screen stays on
- `workspaces` in `[displays]` is the number of workspaces that are shared out evenly between the screens in `order`, up to 20. The first screens get the rest: with 10 and the order above, DP-2 has 1 to 4, DP-3 has 5 to 7 and DP-1 has 8 to 10. Without `order`, all screens that are on share them from left to right. A screen in `order` that is not connected keeps its numbers. A screen that is not in `order` shows the next free workspace. With 0, only `workspaces` of each screen is used
- `workspaces` of a screen names single ones. They are taken from the other screens. The page Workspaces of the settings app removes these lists when the number or the order is changed there

The settings app of zestshell shows the same settings while `zestwm` runs. Shortcuts, rules, programs and entries of lists are added, changed and removed there without Apply, and Undo takes back the last of these changes on the page. The packages install the file it needs for this, `share/zestshell/settings/zestwm.toml`.

### Colour temperature and brightness

Programs with `wlr-gamma-control` (`zwlr_gamma_control_manager_v1`, version 1), such as zestshell, `wlsunset` and `gammastep`, set the gamma ramps of a screen.

- One program at a time has the ramps of a screen. A second one gets `failed`. When the program ends or gives them up, the usual colours return
- The ramps stay when the mode changes, when the screens turn off and on, and after a switch to a text console. When the screen is disconnected or turned off in the settings, the program gets `failed`
- The graphics card applies the ramps if its driver has `GAMMA_LUT`. If it has not, or refuses them, and in a window, without screens and while HDR is on, `zestwm` draws with them. This needs an additional drawing step for each picture, and a fullscreen program is not shown directly
- The size of a ramp is the one of the graphics card, or 1024 where `zestwm` draws. The file has to be a regular file with 3 × size numbers of 16 bits, otherwise the program gets the error `invalid_gamma`
- With HDR, the ramps change the colours before they are encoded for the screen. Parts that are brighter than white are changed as much as white is
- Screenshots, screen sharing and the colour picker do not have the ramps
- `zwmctl monitors` shows `gamma`: `hardware`, `drawn`, or nothing without ramps

## Screenshots and screen sharing

`grim` and other programs with `ext-image-copy-capture` or `wlr-screencopy` take pictures. `zwmctl screenshot FILE` does so without another program. `wayvr` shows the screens through `wlr-screencopy` and does not ask which screen to share.

`protocols/zest-preview-v1.xml` is for dialogs that show what can be shared, such as the one of [zestportal](https://github.com/lemonxah/zestportal). It makes a capture source with small pictures of another source, without the panels of the process that asks. The pictures of a window on a hidden workspace go on as well. Programs in a sandbox do not get it.

Screen sharing needs PipeWire, `xdg-desktop-portal`, `xdg-desktop-portal-wlr` and `slurp`. The package has the settings for them:

- `share/xdg-desktop-portal/zestwm-portals.conf` chooses the portals
- `/etc/xdg/xdg-desktop-portal-wlr/zestwm` starts `zwmctl share` to choose what to share. It lists the screens and the visible windows in a dialog of zestshell. Escape refuses
- If zestshell does not run, `zwmctl share` uses `slurp`: a click on a window shares the window, and a click beside the windows, or on the bar, shares the screen

`xdg-desktop-portal-wlr` 0.8.4 loses its connection if a program pauses and continues a stream while nothing on the screen changes. Version 0.9.0 has a fix.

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

`zwmctl input` also plays a pen, fingers and gestures. `zwmctl --help` has the words. Give the session its own `XDG_RUNTIME_DIR` to keep it apart from the running one.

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

### Events

| `event` | Other fields | When |
|---|---|---|
| `monitors` | `monitors`, `workspaces` | A screen or a workspace changes. `fullscreen` of a workspace is true while it has a fullscreen window |
| `opened`, `closed` | `window` | A window opens or closes |
| `changed` | `window`, `changes` | `changes` has the names of the fields that are different, such as `fullscreen` |
| `capture-started`, `capture-stopped` | `capture` | A program starts or stops to record or share a screen or a window |
| `theme` | `name` | Another theme is used, or `dynamic`, its colours or its `[shell]` change. `zwmctl theme` has the new values |
| `reloaded` | `problem` | The settings file was read again |

`monitors`, `workspaces`, `window` and `capture` have the fields of `zwmctl monitors`, `workspaces`, `clients` and `captures`. `clients` also has `recent` and `identifier`. For a window that was put aside, `workspace` is 0 and `from` is the workspace it left. `aside` in `workspaces` is the count of these windows.

```json
{"event":"capture-started","capture":{"id":1,"monitor":"DP-3","window":null,"pid":4242}}
```

- `id` is the number of the capture. Each capture has another number
- `monitor` is the name of the screen, or `window` the id of the window. The other one is `null`
- `pid` is the process that gets the pictures. For a program that shares through a portal, it is the portal
- Previews of `zest_preview_manager_v1` are not captures
- One picture is not a capture. With `ext-image-copy-capture`, a capture starts when the program asks for the second picture and stops when its session ends. With `wlr-screencopy`, it starts with the second picture of a screen within 2 seconds and stops 2 to 3 seconds after the last one, or when the program ends
- The events tell what changes after the connection. `zwmctl captures` shows the captures that run already

### Theme

`zwmctl -j theme` prints what other programs need to follow the theme, as zestshell does:

```json
{
  "name": "nord",
  "dynamic": false,
  "colours": {"background": "#2e3440", "surface": "#3b4252", "...": "..."},
  "light": null,
  "shell": {"bar": "flat", "notifications": "flat"}
}
```

- `colours` and `light` have all 12 names, or are `null` if the theme does not have them. They do not depend on `dynamic`
- `bar` and `notifications` are `null` if the theme does not set them

### Idle

`ext-idle-notify` tells programs when nobody uses the session. While a surface has an inhibitor of `idle-inhibit`, no timer runs. When the last inhibitor is gone, also because its program has ended, all timers start again from zero.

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

### Restart

```
zwmctl restart
zwmctl restart list
zwmctl restart with PID COMMAND
```

`restart` starts the installed version of `zestwm` in place of the running one, without the login screen. All programs with a window end and are started again. Their windows return to the same screen, workspace, place and size, also floating, fullscreen, maximised and in tabs. The workspaces keep their modes and layouts.

- Programs are not asked to close, so work that is not saved is lost
- `restart list` shows the open windows, whether they return, and the command that is used
- The command comes from the desktop entry of the program. If the running program is the one of the entry, it is started with the same arguments as before
- Windows of programs without a desktop entry do not return, such as most games. `restart with` sets the command for the windows of a process. The command is used until the process ends, and also after the next restart
- Programs open the documents and tabs that they restore themselves. Firefox restores its tabs after one restart, and shows the page Restore Session when another one follows soon after. With a higher `browser.sessionstore.max_resumed_crashes` in `about:config`, it restores them after that many restarts in a row
- Windows of zestterm return with the same shells
- The programs in `[startup]` are started again. Other programs without a window are not
- Windows that open within 2 minutes take the places of the old windows. With several windows of one program, two can be swapped
- The clipboard is empty afterwards
- The restart is refused while the screen is locked, during a shutdown, and if the installed version does not start

`zwmctl restart` does not ask whether you are sure. A shortcut that asks first:

```toml
[commands]
"Super+Shift+R" = 'zestshell confirm --yes Restart --no Cancel "Restart zestwm?" && zwmctl restart'
```

### Crash

The entry of the login screen starts `zestwm-watch`, which runs `zestwm` and starts it again when it crashes.

- All programs end when `zestwm` crashes, so work that is not saved is lost. Their windows return as after `zwmctl restart`, under the same conditions
- After a second crash within a minute, the session starts without the windows. After a third one it ends
- A session that was locked is not started again, so that a crash does not unlock it
- It does not notice when `zestwm` hangs without ending
- Signals to end (HUP, INT, QUIT, TERM) and errors at the start are not crashes
- `journalctl -b -t zestwm` has the reason

## Limits

- HDR is for Wayland programs with `color-management-v1`. X11 programs have none
- Screenshots, screen sharing and the colour picker show HDR programs without HDR, and no gamma ramps
- While HDR or a colour profile is on, the graphics card does not draw the pointer
- Programs that send colours of another space without `color-management-v1` are treated as sRGB
- With several pen tablets, a program can be told the wrong one for the buttons
- Titles in bars are drawn letter by letter: no ligatures, no joined scripts such as Arabic, and no colour emoji
- GTK 4 programs that run on X11 show an empty strip beside their window
- In a window of another session, the pointer cannot turn further than the edge of the window in games

## Tests

```
just check
just test
just test-vm
```

`just test` includes `tests/headless`, which starts `zestwm --headless` as a program of its own, with its own folder for sockets and its own D-Bus, opens windows in it and compares the pictures. These tests run without a graphics card and do not touch the running session. The test of the global shortcuts needs `dbus-daemon`; without it, it is left out. One test fails if the memory of the idle session grows by more than 80 MB after windows were opened and closed.

`just test-vm` starts the session on the screens of virtual machines, and needs QEMU with KVM and ImageMagick. The first run downloads an image of Arch Linux to `target/vm`. `just test-vm console` runs one scenario.

## Releases

```
just release --alpha
just release --beta
just release
```

Each one picks the next version, tags it and pushes. GitHub Actions then runs the tests, builds the tarball and the Debian and RPM packages, and publishes them on the releases page. If one of them fails, nothing is published. The next `just release` then uses the same version again and moves its tag to the new commit. It stops if the last release is still being built. A version such as `0.2.0` can be added, and `--dry-run` shows the next version without releasing it. Text in `pkg/notes/v<version>.md` becomes the release notes.

- A stable release also goes to the AUR, after GitHub has published it. `just aur` does this step alone
- `just ppa` signs the source package and uploads it to the [Ubuntu PPA](https://launchpad.net/~lemonxah/+archive/ubuntu/tools). `just ppa --rev 2` uploads the same version again
- `just packages` builds all packages in containers, with Podman or Docker, into `target/packages`
- `pkg/deb/test-source-build.sh ubuntu:24.04` tries the build of the PPA on this computer

## Licence

MIT
