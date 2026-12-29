import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[2]
WORK = Path(os.environ.get("CARGO_TARGET_DIR", SOURCE / "target")) / "vm"
IMAGE = "Arch-Linux-x86_64-cloudimg.qcow2"
MIRROR = "https://geo.mirror.pkgbuild.com/images/latest"
PORT = int(os.environ.get("ZESTWM_TEST_PORT", "2397"))
PACKAGES = "mesa polkit ttf-fira-sans jq libinput seatd libxkbcommon-x11 fontconfig foot xorg-xwayland xorg-xeyes xcursor-themes wl-clipboard wev cage sway grim wlsunset".split()


def fetch_image():
    image = WORK / IMAGE
    checksum = WORK / f"{IMAGE}.SHA256"
    for path in (image, checksum):
        if not path.exists():
            print(f"Downloading {path.name}", flush=True)
            part = path.with_suffix(".part")
            with urllib.request.urlopen(f"{MIRROR}/{path.name}") as source, part.open("wb") as target:
                shutil.copyfileobj(source, target)
            part.rename(path)
    with image.open("rb") as file:
        found = hashlib.file_digest(file, "sha256").hexdigest()
    if found != checksum.read_text().split()[0]:
        sys.exit(f"The checksum of {image} is wrong")


class Machine:
    def __init__(self, disk, name="machine", number=0):
        self.key = WORK / "key"
        self.name = name
        self.port = PORT + number
        control = WORK / f"{name}.control"
        control.unlink(missing_ok=True)
        self.viewers = [WORK / f"{name}.vnc{head}" for head in (0, 1)]
        self.screens = {}
        for viewer in self.viewers:
            viewer.unlink(missing_ok=True)
        self.log = (WORK / f"{name}.log").open("w")
        self.process = subprocess.Popen(
            [
                "qemu-system-x86_64", "-machine", "q35,accel=kvm,vmport=off", "-cpu", "host",
                "-smp", str(min(4, os.cpu_count() or 2)), "-m", "3G",
                "-display", "none", "-vga", "none",
                "-device", f"virtio-vga,id=screen,max_outputs=2,xres=1600,yres=900",
                *[word for head, viewer in enumerate(self.viewers) for word in ("-vnc", f"unix:{viewer},id=viewer{head},display=screen,head={head}")],
                "-serial", f"file:{WORK / f'{name}.serial.log'}",
                "-drive", f"file={disk},if=none,id=disk,cache=unsafe",
                "-device", "virtio-blk-pci,drive=disk,bootindex=0",
                "-drive", f"if=none,id=seed,format=raw,read-only=on,file.driver=vvfat,file.dir={WORK / 'seed'},file.label=CIDATA",
                "-device", "virtio-blk-pci,drive=seed",
                "-netdev", f"user,id=net,hostfwd=tcp:127.0.0.1:{self.port}-:22",
                "-device", "virtio-net-pci,netdev=net",
                "-qmp", f"unix:{control},server=on,wait=off",
            ],
            stdout=self.log,
            stderr=self.log,
        )
        self.control = None
        self.path = control

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait()

    def ask(self, command, **arguments):
        if self.control is None:
            link = socket.socket(socket.AF_UNIX)
            link.connect(str(self.path))
            self.control = link.makefile("rw")
            self.control.readline()
            self.ask("qmp_capabilities")
        self.control.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.control.flush()
        while True:
            answer = json.loads(self.control.readline())
            if "error" in answer:
                raise RuntimeError(answer["error"])
            if "return" in answer:
                return answer["return"]

    def press(self, *keys):
        self.ask("send-key", keys=[{"type": "qcode", "data": key} for key in keys], **{"hold-time": 40})
        time.sleep(0.06)

    def type(self, text):
        for letter in text:
            self.press(letter)

    def hold(self, kind, name, is_down):
        data = {"key": {"type": "qcode", "data": name}} if kind == "key" else {"button": name}
        self.ask("input-send-event", events=[{"type": kind, "data": {"down": is_down, **data}}])
        time.sleep(0.05)

    def move(self, x=0, y=0):
        steps = max(1, (max(abs(x), abs(y)) + 99) // 100)
        for _ in range(steps):
            events = [{"type": "rel", "data": {"axis": axis, "value": round(way / steps)}} for axis, way in (("x", x), ("y", y))]
            self.ask("input-send-event", events=events)
            time.sleep(0.02)

    def plug(self, head, width, height):
        link = self.screens.get(head)
        if link is None:
            link = self.screens[head] = socket.socket(socket.AF_UNIX)
            link.settimeout(5)
            link.connect(str(self.viewers[head]))
            read = link.makefile("rb").read
            assert read(12) == b"RFB 003.008\n"
            link.sendall(b"RFB 003.008\n")
            assert 1 in read(read(1)[0])
            link.sendall(b"\x01")
            assert read(4) == bytes(4)
            link.sendall(b"\x01")
            read(struct.unpack(">20xI", read(24))[0])
            link.sendall(struct.pack(">BxHiii", 2, 3, 0, -223, -308))
        link.sendall(struct.pack(">BxHHBxIHHHHI", 251, width, height, 1, 0, 0, 0, width, height, 0))

    def picture(self, name, head=0):
        path = WORK / f"{self.name}-{name}.png"
        self.ask("screendump", filename=str(path), format="png", device="screen", head=head)
        return path

    def run(self, command, check=True, text=None, seconds=40):
        result = subprocess.run(
            [
                "ssh", "-q", "-i", str(self.key), "-o", "StrictHostKeyChecking=no",
                "-o", "UserKnownHostsFile=/dev/null", "-o", "ConnectTimeout=3",
                "-o", "ServerAliveInterval=2", "-o", "ServerAliveCountMax=2",
                "-p", str(self.port), "tester@127.0.0.1", command,
            ],
            input=text, capture_output=True, check=False, timeout=seconds,
        )
        output = (result.stdout + result.stderr).decode(errors="replace")
        if check and result.returncode != 0:
            raise RuntimeError(f"{command}: {result.returncode}\n{output}")
        return output.strip()

    def wait(self, what, command, wanted=lambda output: bool(output), seconds=30):
        end = time.monotonic() + seconds
        output = ""
        while time.monotonic() < end:
            if self.process.poll() is not None:
                raise RuntimeError("the virtual machine has ended")
            try:
                output = self.run(command, check=False, seconds=5)
            except subprocess.TimeoutExpired:
                print(f"{self.name}: no answer for 5 s while waiting for {what}", flush=True)
                continue
            if wanted(output):
                return output
            time.sleep(0.3)
        raise RuntimeError(f"waited {seconds} s for: {what}\n{output}")

    def boot(self, previous=""):
        return self.wait(
            "the virtual machine to answer",
            "cat /proc/sys/kernel/random/boot_id",
            lambda output: len(output) == 36 and output != previous,
            60,
        )

    def copy(self, source, target):
        folder = Path(target).parent
        archive = subprocess.run(["tar", "-C", str(source.parent), "-c", source.name], capture_output=True, check=True)
        self.run(f"mkdir -p {folder} && tar -C {folder} -x", text=archive.stdout)


def overlay(base, name):
    disk = WORK / name
    disk.unlink(missing_ok=True)
    subprocess.run(
        ["qemu-img", "create", "-q", "-f", "qcow2", "-b", str(base), "-F", "qcow2", str(disk), "16G"],
        check=True,
    )
    return disk


def prepare():
    WORK.mkdir(parents=True, exist_ok=True)
    packages = hashlib.sha256(" ".join(PACKAGES).encode()).hexdigest()[:12]
    prepared = WORK / f"prepared-{packages}.qcow2"
    if prepared.exists():
        return prepared
    fetch_image()
    for name in ("key", "key.pub"):
        (WORK / name).unlink(missing_ok=True)
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "test", "-f", str(WORK / "key")], check=True)
    seed = WORK / "seed"
    seed.mkdir(exist_ok=True)
    (seed / "meta-data").write_text("instance-id: zestwm-test\nlocal-hostname: zestwm-test\n")
    (seed / "user-data").write_text(
        "#cloud-config\nbootcmd:\n  - [touch, /run/systemd/timesync/synchronized]\nusers:\n  - name: tester\n    gecos: Terry Tester\n"
        '    sudo: "ALL=(ALL) NOPASSWD:ALL"\n    shell: /bin/bash\n'
        f'    ssh_authorized_keys: ["{(WORK / "key.pub").read_text().strip()}"]\n'
    )
    disk = overlay(WORK / IMAGE, "preparing.qcow2")
    with Machine(disk) as machine:
        machine.boot()
        machine.run("cloud-init status --wait > /dev/null || true", seconds=180)
        print("Installing packages", flush=True)
        machine.run(f"sudo pacman -Syu --noconfirm --noprogressbar --needed {' '.join(PACKAGES)}", seconds=900)
        machine.run("printf 'tester:orange\\n' | sudo chpasswd")
        machine.run("sudo mkdir -p /etc/systemd/system/getty@tty1.service.d && printf '[Service]\\nExecStart=\\nExecStart=-/usr/bin/agetty --autologin tester --noclear - $TERM\\n' | sudo tee /etc/systemd/system/getty@tty1.service.d/login.conf > /dev/null")
        machine.run("sudo systemctl disable cloud-init.service cloud-init-local.service cloud-config.service cloud-final.service 2>/dev/null; sudo touch /etc/cloud/cloud-init.disabled")
        machine.run("sudo sync; sudo systemctl poweroff", check=False)
        machine.process.wait(60)
    disk.rename(prepared)
    return prepared


if __name__ == "__main__":
    prepare()
    print("Prepared")
