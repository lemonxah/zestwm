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
    exec systemd-cat --identifier=zestwm zestwm
fi
"""
CONFIG = """
terminal = "foot"

[startup]
first = "touch /tmp/started"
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
    for name in ("zestwm", "zwmctl"):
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


SCENARIOS = {scenario.__name__: scenario for scenario in (basics, monitors, console, pointer, capture)}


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
