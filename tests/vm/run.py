import base64
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from machine import SOURCE, WORK, Machine, overlay, prepare

BUILD = Path(os.environ.get("ZESTWM_BUILD", SOURCE / "target/release"))
BACKGROUND = (5, 16, 19)
START = time.monotonic()
PROFILE = """
if [ "$(tty)" = /dev/tty1 ] && [ ! -e /tmp/ran ]; then
    touch /tmp/ran
    exec systemd-cat --identifier=zestwm zestwm-watch
fi
"""
CONFIG = """
terminal = "foot"

[startup]
first = "touch /tmp/started"
"""

OTHER_CARD = """
set -e
modprobe vkms create_default_dev=0
mountpoint -q /sys/kernel/config || mount -t configfs none /sys/kernel/config
mkdir /sys/kernel/config/vkms/other
cd /sys/kernel/config/vkms/other
mkdir planes/plane crtcs/crtc encoders/encoder connectors/connector
echo 1 > planes/plane/type
ln -s "$PWD/crtcs/crtc" planes/plane/possible_crtcs/
ln -s "$PWD/crtcs/crtc" encoders/encoder/possible_crtcs/
ln -s "$PWD/encoders/encoder" connectors/connector/possible_encoders/
echo 1 > enabled
"""


def step(machine, text):
    print(f"{time.monotonic() - START:5.1f} s  {machine.name}: {text}", flush=True)


def colour(picture, x, y):
    command = ["magick", str(picture), "-format", f"%[fx:round(255*p{{{x},{y}}}.r)] %[fx:round(255*p{{{x},{y}}}.g)] %[fx:round(255*p{{{x},{y}}}.b)]", "info:"]
    return [int(part) for part in subprocess.run(command, capture_output=True, check=True, text=True).stdout.split()]


def close(found, wanted):
    return all(abs(one - other) < 14 for one, other in zip(found, wanted))


def size(picture):
    command = ["magick", "identify", "-format", "%w %h", str(picture)]
    return [int(part) for part in subprocess.run(command, capture_output=True, check=True, text=True).stdout.split()]


def differences(one, other):
    command = ["magick", "compare", "-metric", "AE", str(one), str(other), "null:"]
    return float(subprocess.run(command, capture_output=True, check=False, text=True).stderr.split()[0])


def control(machine, words, check=True):
    return machine.run(f"XDG_RUNTIME_DIR=/run/user/1000 zwmctl -j {words}", check=check)


def ask(machine, words):
    return json.loads(control(machine, words))


def until(machine, what, words, wanted, seconds=15):
    def is_right(output):
        try:
            return wanted(json.loads(output))
        except (json.JSONDecodeError, KeyError, IndexError):
            return False

    return json.loads(machine.wait(what, f"XDG_RUNTIME_DIR=/run/user/1000 zwmctl -j {words}", is_right, seconds))


def install(machine):
    for name in ("zestwm", "zestwm-watch", "zwmctl"):
        machine.copy(BUILD / name, f"source/build/{name}")
    for name in ("data", "pkg/stage.sh", "README.md"):
        machine.copy(SOURCE / name, f"source/{name}")
    machine.run("sudo source/pkg/stage.sh /usr source/build")
    machine.run("mkdir -p .config/zestwm && cat > .config/zestwm/config.toml", text=CONFIG.encode())
    machine.run("cat > .bash_profile", text=PROFILE.encode())


def begin(machine, prepare=""):
    install(machine)
    if prepare:
        machine.run(prepare)
    machine.run("sudo systemctl restart getty@tty1")
    until(machine, "the monitors", "monitors", lambda monitors: "irtual" in monitors[0]["name"])
    machine.wait("the programs at the start", "ls /tmp/started")


def kernel(machine, text):
    return machine.run("sudo sh -c 'cat /sys/kernel/debug/dri/?/state'").count(text)


def windows(machine, count):
    return until(machine, f"{count} windows", "clients", lambda known: len(known) == count)


def go_to(machine, x, y, near=15):
    for _ in range(12):
        at = ask(machine, "cursorpos")
        away = (x - at["x"], y - at["y"])
        if max(map(abs, away)) < near:
            return
        machine.move(*(round(way * 0.7) or (way > 0) - (way < 0) for way in away))
    raise RuntimeError(f"the pointer does not get to {x} {y}")


def basics(machine):
    begin(machine)
    time.sleep(0.5)
    empty = machine.picture("1-empty")
    assert size(empty) == [1600, 900], size(empty)
    assert close(colour(empty, 100, 100), BACKGROUND), colour(empty, 100, 100)
    step(machine, "the session covers the monitor")
    machine.press("meta_l", "ret")
    window = windows(machine, 1)[0]
    assert (window["x"], window["width"]) == (12, 1576), window
    time.sleep(0.8)
    before = machine.picture("2-terminal")
    assert not close(colour(before, 800, 500), BACKGROUND)
    step(machine, "a shortcut opens a terminal")
    machine.type("ls")
    machine.press("ret")
    time.sleep(0.5)
    after = machine.picture("3-typed")
    assert differences(before, after) > 100
    step(machine, "the terminal gets the keys and is drawn again")

    old = ask(machine, "cursorpos")
    machine.move(200, 100)
    new = ask(machine, "cursorpos")
    assert new["x"] > old["x"] and new["y"] > old["y"], (old, new)
    machine.move(-5000, -5000)
    assert ask(machine, "cursorpos") == {"x": 0.0, "y": 0.0}
    machine.move(300, 200)
    at = ask(machine, "cursorpos")
    box = f"40x40+{round(at['x']) - 6}+{round(at['y']) - 6}"
    time.sleep(0.3)
    drawn = machine.picture("4-pointer")
    crop = lambda picture: subprocess.run(["magick", str(picture), "-crop", box, "+repage", "-format", "%k", "info:"], capture_output=True, check=True, text=True).stdout
    assert int(crop(drawn)) > 1, "the pointer is not drawn"
    step(machine, "the pointer moves, stops at the edges and is drawn")

    machine.press("meta_l", "2")
    until(machine, "workspace 2", "monitors", lambda monitors: monitors[0]["workspace"] == 2)
    time.sleep(0.4)
    assert close(colour(machine.picture("6-workspace"), 1200, 500), BACKGROUND)
    machine.press("meta_l", "1")
    step(machine, "workspaces change")
    time.sleep(1)
    process = "$(pgrep -x zestwm)"
    ticks = lambda: int(machine.run(f"cut -d' ' -f14,15 /proc/{process}/stat | tr ' ' + | bc 2>/dev/null || awk '{{print $14+$15}}' /proc/{process}/stat"))
    used = ticks()
    time.sleep(3)
    used = ticks() - used
    assert used <= 6, f"{used} ticks in 3 s"
    step(machine, f"nothing is drawn when nothing changes ({used} ticks in 3 s)")

    for count in (2, 3, 4):
        machine.press("meta_l", "ret")
        windows(machine, count)
    big, above, small, last = sorted(ask(machine, "clients"), key=lambda window: window["id"])
    assert big["height"] == 876 and small["width"] < 400 and last["width"] < 400, (big, small, last)
    machine.picture("7-small")
    go_to(machine, small["x"] + 200, small["y"] + 200)
    machine.hold("key", "meta_l", True)
    machine.hold("btn", "left", True)
    go_to(machine, big["x"] + 500, big["y"] + 600)
    machine.hold("btn", "left", False)
    machine.hold("key", "meta_l", False)
    places = {window["id"]: (window["x"], window["y"], window["width"], window["height"]) for window in ask(machine, "clients")}
    quarters = [(12, 12, 782, 432), (806, 12, 782, 432), (12, 456, 782, 432), (806, 456, 782, 432)]
    assert [places[window["id"]] for window in (big, above, small, last)] == quarters, places
    time.sleep(0.8)
    machine.picture("8-quarters")
    step(machine, "a window dropped on another one splits it")

    machine.press("meta_l", "m")
    machine.wait("the session to end", "pgrep -x zestwm || echo ended", lambda output: output == "ended")
    left = machine.run("XDG_RUNTIME_DIR=/run/user/1000 systemctl --user show-environment | grep -c '^WAYLAND_DISPLAY=' || true")
    assert left == "0", left
    step(machine, "Super+M ends the session")


def monitors(machine):
    begin(machine)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    machine.plug(1, 1280, 720)
    known = until(machine, "the second monitor", "monitors", lambda monitors: len(monitors) == 2)
    second = known[1]
    assert (second["x"], second["width"], second["workspace"]) == (1600, 1280, 2), known
    time.sleep(0.8)
    assert close(colour(machine.picture("1-second", 1), 100, 100), BACKGROUND)
    step(machine, "a new monitor gets a workspace of its own")
    machine.press("meta_l", "shift", "2")
    window = until(machine, "the window on the second monitor", "clients", lambda known: known[0]["workspace"] == 2)[0]
    assert (window["monitor"], window["x"], window["width"]) == (second["name"], 1612, 1256), window
    time.sleep(0.8)
    assert not close(colour(machine.picture("2-moved", 1), 600, 400), BACKGROUND)
    assert close(colour(machine.picture("2-empty", 0), 600, 400), BACKGROUND)
    step(machine, "a window moves to the other monitor")

    first = known[0]["name"]
    swapped = CONFIG + f"""
[displays]
arrangement = [["{second["name"]}", "{first}"]]
main = "{first}"

[displays.{second["name"]}]
mode = "1024x768"
scale = 1.25
workspaces = [2, 5]
"""
    machine.run("cat > .config/zestwm/config.toml", text=swapped.encode())
    control(machine, "reload")
    known = until(machine, "the new places", "monitors", lambda monitors: monitors[0]["name"] == second["name"])
    assert (known[0]["width"], known[0]["scale"], known[1]["x"]) == (1024, 1.25, 819), known
    time.sleep(1)
    small = machine.picture("3-small", 1)
    assert size(small) == [1024, 768], size(small)
    assert not close(colour(small, 500, 400), BACKGROUND)
    step(machine, "the mode, the scale and the places follow the settings")

    machine.plug(1, 0, 0)
    known = until(machine, "one monitor", "monitors", lambda monitors: len(monitors) == 1)
    assert known[0]["name"] == first
    machine.press("meta_l", "2")
    until(machine, "the window on the first monitor", "clients", lambda known: known[0]["visible"] and known[0]["monitor"] == first)
    time.sleep(0.8)
    assert not close(colour(machine.picture("4-one"), 600, 400), BACKGROUND)
    machine.plug(1, 1280, 720)
    until(machine, "the second monitor", "monitors", lambda monitors: len(monitors) == 2)
    until(machine, "the window to return", "clients", lambda known: known[0]["monitor"] == second["name"])
    step(machine, "windows of a monitor that goes away come back with it")


def console(machine):
    begin(machine)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    time.sleep(0.8)
    before = machine.picture("1-before")
    active = "cat /sys/class/tty/tty0/active"
    for turn in range(3):
        machine.press("ctrl", "alt", "f3")
        machine.wait("the text console", active, lambda output: output == "tty3")
        time.sleep(0.8)
        assert differences(before, machine.picture("2-console")) > 1000
        machine.press("ctrl", "alt", "f1")
        machine.wait("the session", active, lambda output: output == "tty1")
        time.sleep(1.2)
        after = machine.picture("3-after")
        assert differences(before, after) < 1500, differences(before, after)
    step(machine, "the session returns from a text console")
    machine.type("ls")
    machine.press("ret")
    time.sleep(0.6)
    assert differences(after, machine.picture("4-typed")) > 100
    step(machine, "the keyboard works again")

    assert kernel(machine, "active=1") == 1
    control(machine, "dispatch screens off")
    time.sleep(2)
    assert kernel(machine, "active=1") == 0
    machine.move(10, 10)
    time.sleep(0.5)
    assert kernel(machine, "active=1") == 1
    time.sleep(0.8)
    assert not close(colour(machine.picture("5-on"), 600, 400), (0, 0, 0))
    step(machine, "the screen turns off, and on again with the mouse")

    control(machine, "dispatch exec xeyes")
    windows(machine, 2)
    time.sleep(1)
    machine.picture("6-x11")
    assert [known["x11"] for known in ask(machine, "clients")] == [False, True]
    told = machine.run("XDG_RUNTIME_DIR=/run/user/1000 systemctl --user show-environment")
    for wanted in ("WAYLAND_DISPLAY=wayland-1", "DISPLAY=:0", "XDG_CURRENT_DESKTOP=zestwm"):
        assert wanted in told.split("\n"), told
    assert machine.run("XDG_RUNTIME_DIR=/run/user/1000 systemctl --user is-active graphical-session.target") == "active"
    step(machine, "X11 programs and services of the user get the session")


def restart(machine):
    begin(machine, "echo 'again = \"date >> /tmp/starts\"' >> .config/zestwm/config.toml")
    machine.plug(1, 1280, 720)
    until(machine, "the second monitor", "monitors", lambda monitors: len(monitors) == 2)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    machine.press("meta_l", "ret")
    windows(machine, 2)
    control(machine, "dispatch exec xeyes")
    known = windows(machine, 3)
    eyes = next(window for window in known if window["x11"])
    control(machine, f"dispatch float {eyes['id']}")
    control(machine, f"dispatch move-to-workspace 4 {eyes['id']}")
    machine.press("meta_l", "3")
    machine.press("meta_l", "ret")
    floating = next(window for window in windows(machine, 4) if window["workspace"] == 3)
    for words in (f"float {floating['id']}", f"move {floating['id']} 200 150", f"resize {floating['id']} 700 400"):
        control(machine, f"dispatch {words}")
    machine.press("meta_l", "1")
    list = ask(machine, "restart list")
    assert sorted((window["class"], window["returns"]) for window in list) == [("XEyes", False)] + [("foot", True)] * 3, list
    step(machine, "zwmctl tells which windows return")

    process = machine.run("pgrep -x zestwm")
    programs = lambda known: {window["pid"] for window in known}
    machine.run("sudo cp /usr/bin/zestwm /tmp/works && printf '#!/bin/sh\nexit 1\n' | sudo tee /tmp/broken > /dev/null && sudo chmod 755 /tmp/broken && sudo mv /tmp/broken /usr/bin/zestwm")
    refused = control(machine, "restart", check=False)
    assert "does not start" in refused, refused
    assert len(ask(machine, "clients")) == 4
    step(machine, "a new version that does not start is refused and the windows stay")

    machine.run("sudo mv /tmp/works /usr/bin/zestwm")
    exe = f"sudo readlink /proc/{process}/exe"
    assert machine.run(exe).endswith("(deleted)"), machine.run(exe)
    about = "loginctl show-session $(loginctl show-seat seat0 -p ActiveSession --value) -p Id -p State -p Leader -p TTY"
    login = machine.run(about)
    told = "XDG_RUNTIME_DIR=/run/user/1000 systemctl --user show-environment | grep DISPLAY= | sort"
    names = machine.run(told)
    kept = ("class", "workspace", "monitor", "x", "y", "width", "height", "floating", "focused")
    places = lambda known: sorted(str([window[name] for name in kept]) for window in known)
    feet = lambda: [window for window in ask(machine, "clients") if window["class"] == "foot"]
    left = next(window["id"] for window in feet() if window["x"] == 12)
    control(machine, f"dispatch focus {left}")
    before = feet()
    monitors = ask(machine, "monitors")
    shells = "for id in $(pgrep -x foot); do readlink /proc/$(pgrep -P $id bash)/cwd; done | sort -u"
    assert machine.run(shells) == "/home/tester", machine.run(shells)
    time.sleep(1)
    pictures = [machine.picture(f"1-before-{head}", head) for head in (0, 1)]
    for turn in range(2):
        old = programs(before)
        started = time.monotonic()
        control(machine, "restart")
        after = until(machine, "the windows", "clients", lambda known: len(known) == 3 and not old & programs(known), 30)
        step(machine, f"the windows are back after {time.monotonic() - started:.1f} s")
        assert places(after) == places(before), (places(before), places(after))
        assert ask(machine, "monitors") == monitors
        assert machine.run("pgrep -x zestwm") == process
        assert machine.run(exe) == "/usr/bin/zestwm", machine.run(exe)
        assert machine.run(about) == login, (login, machine.run(about))
        assert machine.run(told) == names, (names, machine.run(told))
        machine.wait("the programs at the start", "wc -l < /tmp/starts", lambda output: output == str(turn + 2))
        assert machine.run("XDG_RUNTIME_DIR=/run/user/1000 systemctl --user is-active graphical-session.target") == "active"
        assert machine.run(shells) == "/home/tester", machine.run(shells)
        time.sleep(1.5)
        for head, picture in enumerate(pictures):
            found = differences(picture, machine.picture(f"2-after-{turn}-{head}", head))
            assert found < 1500, (turn, head, found)
        before = after
    step(machine, "the login, the names, the screens and the places are the same")

    shown = machine.picture("3-shown")
    machine.type("ls")
    machine.press("ret")
    time.sleep(0.6)
    assert differences(shown, machine.picture("4-typed")) > 100
    old = ask(machine, "cursorpos")
    machine.move(60, 40)
    assert ask(machine, "cursorpos") != old
    active = "cat /sys/class/tty/tty0/active"
    machine.press("ctrl", "alt", "f3")
    machine.wait("the text console", active, lambda output: output == "tty3")
    machine.press("ctrl", "alt", "f1")
    machine.wait("the session", active, lambda output: output == "tty1")
    time.sleep(1.2)
    assert not close(colour(machine.picture("5-console"), 100, 600), (0, 0, 0))
    step(machine, "the keyboard, the mouse and the text consoles work")

    machine.press("meta_l", "m")
    machine.wait("the session to end", "pgrep -x zestwm || echo ended", lambda output: output == "ended")
    assert machine.run(f"{told} | grep -c WAYLAND || true") == "0"
    step(machine, "Super+M ends the session")


def crash(machine):
    begin(machine)
    for count in (1, 2):
        machine.press("meta_l", "ret")
        windows(machine, count)
    control(machine, "dispatch mode stacked")
    time.sleep(1.5)
    kept = ("class", "workspace", "monitor", "x", "y", "width", "height", "focused")
    places = lambda known: sorted(str([window[name] for name in kept]) for window in known)
    process = lambda: machine.run("pgrep -x zestwm", check=False)
    before, old, shown = ask(machine, "clients"), process(), machine.picture("1-before")
    watch = machine.run("pgrep -x zestwm-watch")
    started = time.monotonic()
    machine.run(f"kill -KILL {old}")
    after = until(machine, "the windows", "clients", lambda known: len(known) == 2 and known[0]["pid"] != before[0]["pid"], 30)
    step(machine, f"the windows are back {time.monotonic() - started:.1f} s after a crash")
    assert process() != old
    assert machine.run("pgrep -x zestwm-watch") == watch
    assert places(after) == places(before), (places(before), places(after))
    assert ask(machine, "workspaces")[0]["mode"] == "stacked"
    time.sleep(1.5)
    found = differences(shown, machine.picture("2-after"))
    assert found < 1500, found
    machine.type("ls")
    machine.press("ret")
    time.sleep(0.6)
    assert differences(shown, machine.picture("3-typed")) > 100
    step(machine, "the places, the mode and the keyboard are as before")

    old = process()
    machine.run(f"kill -ABRT {old}")
    machine.wait("the session without windows", "XDG_RUNTIME_DIR=/run/user/1000 zwmctl -j clients", lambda output: output == "[]")
    assert process() not in ("", old)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    step(machine, "a second crash within a minute starts without the windows")

    machine.run(f"kill -KILL {process()}")
    machine.wait("the end", "pgrep -x 'zestwm|zestwm-watch' || echo ended", lambda output: output == "ended")
    active = "cat /sys/class/tty/tty0/active"
    machine.press("ctrl", "alt", "f3")
    machine.wait("the text console", active, lambda output: output == "tty3")
    step(machine, "a third crash ends the session, and the text consoles work")


def zoom(machine):
    begin(machine, "printf '[windows]\\nactive = \"#00ff00\"\\n[animations]\\nwobble = true\\n' >> .config/zestwm/config.toml")
    machine.press("meta_l", "ret")
    window = windows(machine, 1)[0]
    edge = window["x"]
    go_to(machine, edge + 6, 400)
    time.sleep(1)

    def border(name):
        command = ["magick", str(machine.picture(name)), "-crop", "200x1+0+300", "+repage", "-depth", "8", "rgb:-"]
        row = subprocess.run(command, capture_output=True, check=True).stdout
        pixels = zip(row[::3], row[1::3])
        return sum(green > 128 and red < 80 for red, green in pixels)

    usual = border("1-usual")
    assert usual == 2, usual
    machine.press("meta_l", "ctrl", "equal")
    until(machine, "the zoom", "monitors", lambda monitors: monitors[0]["zoom"] == 1.25)
    control(machine, "dispatch zoom 2")
    time.sleep(0.8)
    larger = border("2-larger")
    assert 3 <= larger <= 5, larger
    machine.press("meta_l", "ctrl", "0")
    time.sleep(0.8)
    assert border("3-usual") == usual
    step(machine, "the screen is made larger at the pointer and shown whole again")

    control(machine, "dispatch mode stacked")
    for words in (f"resize {window['id']} 500 400", f"move {window['id']} 200 150"):
        control(machine, f"dispatch {words}")
    go_to(machine, 420, 165, 8)
    time.sleep(1)
    place = lambda: [ask(machine, "clients")[0][name] for name in ("x", "y")]
    before = place()
    still = machine.picture("4-still")
    machine.hold("btn", "left", True)
    for _ in range(8):
        machine.move(16, 4)
    until(machine, "the window to follow", "clients", lambda known: known[0]["x"] > before[0] + 40)
    machine.move(60, 10)
    moving = machine.picture("5-moving")
    machine.hold("btn", "left", False)
    time.sleep(2)
    rest = machine.picture("6-rest")
    after = place()
    assert after[0] > before[0] + 40 and after[1] > before[1], (before, after)
    assert differences(still, moving) > 1000 and differences(moving, rest) > 100
    step(machine, "a dragged window wobbles and comes to rest")


def pointer(machine):
    begin(machine, "sudo sh -c 'echo 0000:00:01.0 > /sys/bus/pci/drivers/virtio-pci/unbind; modprobe vkms'")
    for turn in range(2):
        machine.move(200 + 10 * turn, 100)
        time.sleep(0.5)
        drawn = kernel(machine, "crtc=crtc")
        control(machine, "keyword pointer.hardware-cursor true")
        machine.move(20, 0)
        time.sleep(0.5)
        used = kernel(machine, "crtc=crtc")
        assert used > drawn, f"in use: {drawn}, then {used}"
        control(machine, "keyword pointer.hardware-cursor false")
        machine.move(20, 0)
        time.sleep(0.5)
        assert kernel(machine, "crtc=crtc") == drawn
    step(machine, "the hardware cursor can be turned on and off")


def capture(machine):
    begin(machine)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    machine.move(-5000, -5000)
    time.sleep(1)
    display = ask(machine, "instances")[0]
    command = f"XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY={display} timeout 5 grim - | base64 --wrap=0"
    taken = WORK / "capture-taken.png"
    taken.write_bytes(base64.b64decode(machine.run(command)))
    shown = machine.picture("shown")
    assert size(taken) == size(shown), (size(taken), size(shown))
    different = differences(shown, taken)
    assert different < 1500, different
    step(machine, f"grim takes the picture that is on the screen ({different:.0f} pixels differ)")
    used = kernel(machine, "crtc=crtc")
    for _ in range(3):
        machine.run(command)
    machine.type("ls")
    machine.press("ret")
    time.sleep(0.5)
    assert differences(shown, machine.picture("after")) > 100
    assert kernel(machine, "crtc=crtc") == used
    step(machine, "the screen is still drawn afterwards")


def gamma(machine):
    begin(machine, "sudo sh -c 'echo 0000:00:01.0 > /sys/bus/pci/drivers/virtio-pci/unbind; modprobe vkms'")
    checksum = "cd /sys/kernel/debug/dri/?/crtc-0/crc && echo auto > control && timeout 3 head -n 4 data | tail -n 1 | cut -d\" \" -f2-"

    def shown():
        before = None
        for _ in range(20):
            time.sleep(0.4)
            now = machine.run(f"sudo sh -c '{checksum}'")
            if now and now == before:
                return now
            before = now
        raise RuntimeError("the checksum of the screen does not settle")

    def way():
        return ask(machine, "monitors")[0]["gamma"]

    machine.press("meta_l", "ret")
    windows(machine, 1)
    machine.move(-5000, -5000)
    name = ask(machine, "monitors")[0]["name"]
    display = ask(machine, "instances")[0]
    environment = f"XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY={display}"
    picture = f"{environment} timeout 5 grim -t ppm - | sha256sum"
    plain, taken = shown(), machine.run(picture)
    assert way() is None
    dim = lambda: machine.run(f"{environment} setsid wlsunset -t 3000 -T 3001 -l 0 -L 0 > /tmp/wlsunset.log 2>&1 & sleep 1")
    dim()
    assert way() == "hardware", way()
    warm = shown()
    assert warm != plain, warm
    assert machine.run(picture) == taken
    step(machine, "the graphics card changes the colours, and pictures do not have them")

    control(machine, "dispatch screens off")
    time.sleep(1.5)
    assert kernel(machine, "active=1") == 0
    control(machine, "dispatch screens on")
    assert shown() == warm
    step(machine, "the colours stay when the screen turns off and on")

    active = "cat /sys/class/tty/tty0/active"
    for turn in range(2):
        machine.run("sudo chvt 3")
        machine.wait("the text console", active, lambda output: output == "tty3")
        time.sleep(0.8)
        machine.run("sudo chvt 1")
        machine.wait("the session", active, lambda output: output == "tty1")
        assert shown() == warm
    step(machine, "the colours stay after a text console")

    small = CONFIG + f'\n[displays.{name}]\nmode = "800x600"\n'
    machine.run("cat > .config/zestwm/config.toml", text=small.encode())
    control(machine, "reload")
    until(machine, "the small mode", "monitors", lambda monitors: monitors[0]["width"] == 800)
    warm = shown()
    machine.run("pkill -x wlsunset")
    until(machine, "the usual colours", "monitors", lambda monitors: monitors[0]["gamma"] is None)
    assert shown() != warm
    machine.run("cat > .config/zestwm/config.toml", text=CONFIG.encode())
    control(machine, "reload")
    until(machine, "the first mode", "monitors", lambda monitors: monitors[0]["width"] != 800)
    assert shown() == plain
    step(machine, "the colours stay in another mode, and end with the program")
    log = machine.run("sudo journalctl -b -t zestwm --no-pager -o cat | grep -i gamma || true")
    assert not log, log



DEVICES = """
import fcntl, os, struct, sys, time
EV_SYN, EV_KEY, EV_REL, EV_ABS = 0, 1, 2, 3
def ioc(number, size=4):
    return 0x40000000 | size << 16 | 0x55 << 8 | number
class Device:
    def __init__(self, name, product, keys, axes, wheels=(), direct=None):
        self.file = os.open("/dev/uinput", os.O_WRONLY)
        for kind in (EV_KEY, EV_REL, EV_ABS):
            fcntl.ioctl(self.file, ioc(100), kind)
        for key in keys:
            fcntl.ioctl(self.file, ioc(101), key)
        for wheel in wheels:
            fcntl.ioctl(self.file, ioc(102), wheel)
        if direct is not None:
            fcntl.ioctl(self.file, ioc(110), direct)
        for axis, (low, high, resolution) in axes.items():
            fcntl.ioctl(self.file, ioc(103), axis)
            fcntl.ioctl(self.file, ioc(4, 28), struct.pack("=H2x6i", axis, 0, low, high, 0, 0, resolution))
        fcntl.ioctl(self.file, ioc(3, 92), struct.pack("=4H80sI", 3, 0x1234, product, 1, name.encode(), 0))
        fcntl.ioctl(self.file, 0x5501)
    def send(self, *events):
        for kind, code, value in (*events, (EV_SYN, 0, 0)):
            os.write(self.file, struct.pack("=qqHHi", 0, 0, kind, code, value))
        time.sleep(0.05)
pen = Device("Test Pen", 1, [0x140, 0x14a, 0x14b], {0: (0, 20000, 100), 1: (0, 10000, 100), 24: (0, 2047, 0)})
pad = Device("Test Pad", 2, [0x14b, *range(0x100, 0x104)], {0: (0, 1, 0), 1: (0, 1, 0), 8: (0, 71, 0), 40: (0, 15, 0)}, [8])
def fingers(width, height):
    return {0: (0, width, 40), 1: (0, height, 40), 47: (0, 4, 0), 53: (0, width, 40), 54: (0, height, 40), 57: (0, 65535, 0)}
screen = Device("Test Screen", 3, [0x14a], fingers(16000, 9000), direct=1)
touchpad = Device("Test Touchpad", 4, [0x110, 0x14a, 0x145, 0x14d, 0x14e], fingers(4000, 2400), direct=0)
print("ready", flush=True)
for line in sys.stdin:
    device, *events = line.split()
    numbers = [tuple(map(int, event.split(","))) for event in events]
    {"pen": pen, "pad": pad, "screen": screen, "touchpad": touchpad}[device].send(*numbers)
"""


def devices(machine):
    begin(machine)
    machine.run("printf 'cat > /home/tester/typed' > keep.sh")
    control(machine, "dispatch exec foot sh /home/tester/keep.sh")
    windows(machine, 1)
    machine.run("cat > devices.py", text=DEVICES.encode())
    machine.run("mkfifo events && sudo systemd-run -q --unit=devices sh -c 'exec python3 /home/tester/devices.py <> /home/tester/events'")

    def send(*lines):
        machine.run("cat > events", text="".join(f"{line}\n" for line in lines).encode())
        time.sleep(0.4)

    def kinds():
        return {device["name"]: device["kinds"] for device in ask(machine, "devices")}

    until(machine, "the tablet", "devices", lambda known: any(device["name"] == "Test Pad" for device in known))
    known = kinds()
    assert "pen" in known["Test Pen"] and "pad" in known["Test Pad"], known
    step(machine, "a pen tablet is found")

    send("pen 1,320,1 3,0,10000 3,1,5000", "pen 3,0,5000 3,1,2500")
    monitor = ask(machine, "monitors")[0]
    at = ask(machine, "cursorpos")
    wanted = monitor["width"] / monitor["scale"] / 4, monitor["height"] / monitor["scale"] / 4
    assert abs(at["x"] - wanted[0]) < 3 and abs(at["y"] - wanted[1]) < 3, (at, wanted)
    send("pen 1,320,0")
    step(machine, "the pen moves the pointer")

    for part, keys in {"button-1": "x", "button-2": "Shift", "ring-1-right": "r", "ring-1-left": "l", "dial-1-right": "d", "dial-1-left": "u"}.items():
        control(machine, f"keyword 'pads.Test Pad:{part}' {keys}")
    send("pad 1,256,1 3,40,15", "pad 1,256,0 3,40,0")
    send("pad 1,257,1 3,40,15", "pad 1,256,1", "pad 1,256,0", "pad 1,257,0 3,40,0")
    send("pad 3,8,10 3,40,15", "pad 3,8,14", "pad 3,8,17", "pad 3,8,10", "pad 3,8,0 3,40,0")
    send("pad 2,8,-1", "pad 2,8,2")
    machine.press("ret")
    machine.press("ctrl", "d")
    typed = machine.run("sleep 0.5; cat typed").strip()
    assert typed.startswith("xX") and "r" in typed and typed.endswith("lduu"), typed
    step(machine, f"buttons, the ring and the dial send keys ({typed})")

    def slot(number, *place, lands=False):
        track = [f"3,57,{number + 1}"] if lands else []
        return " ".join([f"3,47,{number}", *track, f"3,53,{place[0]}", f"3,54,{place[1]}"])

    send("screen " + slot(0, 12000, 6750, lands=True) + " 1,330,1 3,0,12000 3,1,6750")
    at = ask(machine, "cursorpos")
    assert abs(at["x"] - wanted[0] * 3) < 3 and abs(at["y"] - wanted[1] * 3) < 3, at
    send("screen " + slot(0, 8000, 4500), "screen 3,47,0 3,57,-1 1,330,0")
    at = ask(machine, "cursorpos")
    assert abs(at["x"] - wanted[0] * 2) < 3 and abs(at["y"] - wanted[1] * 2) < 3, at
    step(machine, "a finger on the touch screen is the pointer in a program without touch")

    space = ask(machine, "monitors")[0]["workspace"]
    control(machine, "dispatch exec foot")
    windows(machine, 1)
    control(machine, f"dispatch workspace {space + 1}")
    control(machine, "dispatch exec foot")
    windows(machine, 2)

    def swipe(way):
        start = 2000 - way * 1000
        places = [(start - 600, 1200), (start, 1200), (start + 600, 1200)]
        lines = ["touchpad " + " ".join(slot(number, *place, lands=True) for number, place in enumerate(places)) + " 1,330,1 1,334,1"]
        for part in range(1, 9):
            lines.append("touchpad " + " ".join(slot(number, x + way * part * 250, y) for number, (x, y) in enumerate(places)))
        send(*lines, "touchpad " + " ".join(f"3,47,{number} 3,57,-1" for number in range(3)) + " 1,330,0 1,334,0")

    for way, wanted_space in ((1, space), (-1, space + 1)):
        swipe(way)
        until(machine, f"workspace {wanted_space}", "monitors", lambda monitors: monitors[0]["workspace"] == wanted_space)
    step(machine, "three fingers on the touchpad change the workspace")

    machine.run("sudo systemctl stop devices")
    until(machine, "the tablet to go", "devices", lambda known: all(device["name"] != "Test Pad" for device in known))
    log = machine.run("sudo journalctl -b -t zestwm --no-pager -o cat | grep '^zestwm:' || true")
    assert not log, log
    step(machine, "the devices can be removed")


def cards(machine):
    begin(machine)
    machine.press("meta_l", "ret")
    windows(machine, 1)
    first = ask(machine, "monitors")[0]["name"]
    machine.run("sudo sh", text=OTHER_CARD.encode())
    known = until(machine, "the monitor of the other card", "monitors", lambda monitors: len(monitors) == 2)
    second = known[1]["name"]
    step(machine, f"{first} is joined by {second} of another graphics card")

    def pictures():
        return machine.run("sudo sh -c 'cat /sys/kernel/debug/dri/*/state' | grep fb= | sort")

    space = known[1]["workspace"]
    control(machine, f"dispatch move-to-workspace {space}")
    until(machine, "the window on the other card", "clients", lambda known: known[0]["monitor"] == second and known[0]["visible"])
    seen = set()
    for _ in range(6):
        machine.type("a")
        time.sleep(0.4)
        seen.add(pictures())
    assert len(seen) > 1, seen
    machine.run("XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=$(ls /run/user/1000 | grep -xE 'wayland-[0-9]+' | head -1) grim -o " + second + " other.png")
    step(machine, "a window is drawn there")

    active = "cat /sys/class/tty/tty0/active"
    machine.run("sudo chvt 3")
    machine.wait("the text console", active, lambda output: output == "tty3")
    machine.run("sudo chvt 1")
    machine.wait("the session", active, lambda output: output == "tty1")
    time.sleep(1)
    before = pictures()
    machine.type("b")
    time.sleep(0.5)
    assert pictures() != before, before
    step(machine, "both cards return from a text console")

    machine.run("sudo sh -c 'echo 0 > /sys/kernel/config/vkms/other/enabled'")
    until(machine, "the first monitor alone", "monitors", lambda monitors: [monitor["name"] for monitor in monitors] == [first])
    until(machine, "the window to come back", "clients", lambda known: known[0]["monitor"] == first)
    machine.run("sudo sh -c 'echo 1 > /sys/kernel/config/vkms/other/enabled'")
    until(machine, "the other monitor again", "monitors", lambda monitors: len(monitors) == 2)
    step(machine, "the other card can be removed and added")

    log = machine.run("sudo journalctl -b -t zestwm --no-pager -o cat | grep '^zestwm:' | grep -v 'Permission denied' || true")
    assert not log, log


SCENARIOS = {scenario.__name__: scenario for scenario in (basics, monitors, console, restart, crash, zoom, pointer, capture, gamma, cards, devices)}


def run(name, number, prepared):
    with Machine(overlay(prepared, f"{name}.qcow2"), name, number) as machine:
        try:
            machine.boot()
            SCENARIOS[name](machine)
            return True
        except Exception as error:
            step(machine, f"FAILED: {type(error).__name__}: {error}")
            try:
                machine.picture("failed")
                print(machine.run("sudo journalctl -b -t zestwm -t kernel --no-pager -o cat | grep -vE '^\\[|audit' | tail -40", check=False), flush=True)
            except Exception as problem:
                print(problem, flush=True)
            return False


def main():
    names = sys.argv[1:] or list(SCENARIOS)
    unknown = [name for name in names if name not in SCENARIOS]
    if unknown:
        sys.exit(f"unknown: {' '.join(unknown)}. Known: {' '.join(SCENARIOS)}")
    prepared = prepare()
    with ThreadPoolExecutor(4) as pool:
        numbers = range(1, len(names) + 1)
        results = list(pool.map(run, names, numbers, [prepared] * len(names)))
    print(f"Pictures are in {WORK}")
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
