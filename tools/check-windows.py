#!/usr/bin/env python3
"""Checks the videos that tools/record-windows.ps1 made: streams, length, frames, a full decode,
what is in the picture, and that sound and picture fit together."""
import array
import json
import os
import re
import subprocess
import sys

folder = sys.argv[1]
failures = []


def run(*command):
    return subprocess.run(command, capture_output=True, check=True).stdout


def check(ok, text):
    print(("  ok    " if ok else "  WRONG ") + text)
    if not ok:
        failures.append(text)


class Video:
    def __init__(self, name):
        self.name, self.path = name, os.path.join(folder, name + ".mp4")
        print(f"{name}: {os.path.getsize(self.path)} bytes")
        self.log = open(os.path.join(folder, name + ".txt"), encoding="utf-8", errors="replace").read()
        said = re.search(r"ok (\d+)x(\d+) ([\d.]+)s frames=(\d+) dropped=(\d+)", self.log)
        self.width, self.height = int(said[1]), int(said[2])
        self.seconds, self.frames, self.dropped = float(said[3]), int(said[4]), int(said[5])
        self.windows = {m[1]: (m[2] == "true", *map(int, m.groups()[2:])) for m in
                        re.finditer(r"window (\w+) visible=(\w+) x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.log)}
        info = json.loads(run("ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", self.path))
        self.video = [s for s in info["streams"] if s["codec_type"] == "video"]
        self.audio = [s for s in info["streams"] if s["codec_type"] == "audio"]
        self.length = float(info["format"]["duration"])
        self.times = [float(t) for t in run("ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time",
                                            "-of", "csv=p=0", self.path).decode().replace(",", " ").split()]

    def basics(self, seconds=None, sound=True):
        v = self.video[0]
        check(len(self.video) == 1 and v["codec_name"] in ("h264", "hevc") and v["pix_fmt"] == "yuv420p",
              f"one {v['codec_name']} {v.get('profile')} video, {v['width']}x{v['height']}, {int(v.get('bit_rate', 0)) // 1000} kbit/s")
        check((v["width"], v["height"]) == (self.width, self.height), "the size is what Recoon said")
        check([v.get(k) for k in ("color_range", "color_space", "color_transfer", "color_primaries")] == ["tv", "bt709", "bt709", "bt709"],
              f"colour: {v.get('color_range')} {v.get('color_space')} {v.get('color_transfer')} {v.get('color_primaries')}")
        if sound:
            a = self.audio[0]
            check(len(self.audio) == 1 and (a["codec_name"], a["sample_rate"], a["channels"]) == ("aac", "48000", 2),
                  f"one {a['codec_name']} track, {a['sample_rate']} Hz, {a['channels']} channels, {float(a['duration']):.2f} s")
            check(abs(float(a["duration"]) - float(v["duration"])) < 0.1, "sound and picture have the same length")
        if seconds:
            check(abs(self.length - seconds) < 0.3, f"{self.length:.2f} s long, {seconds} s asked")
        check(abs(self.length - self.seconds) < 0.1, f"Recoon said {self.seconds} s")
        check(len(self.times) == self.frames, f"{len(self.times)} frames, Recoon said {self.frames}, {self.dropped} dropped")
        gaps = [b - a for a, b in zip(self.times, self.times[1:])]
        check(min(gaps) > 0 and max(gaps) < 1.2 and self.times[0] == 0, f"between frames: {min(gaps) * 1000:.1f} to {max(gaps) * 1000:.1f} ms")
        bad = subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", self.path, "-fps_mode", "passthrough", "-enc_time_base", "1/90000",
                              "-f", "null", "-"], capture_output=True, text=True)
        check(bad.returncode == 0 and not bad.stderr, "decodes from end to end" + bad.stderr[:300])
        data, at, order = open(self.path, "rb"), 0, []
        while head := data.read(8):
            size = int.from_bytes(head[:4], "big")
            if size == 1:
                size = int.from_bytes(data.read(8), "big")
            order.append(head[4:].decode("latin1"))
            at += size
            data.seek(at)
        print("        parts of the file:", " ".join(order))

    def frame(self, seconds):
        """One picture as rows of RGB bytes, also kept as a PNG."""
        png = os.path.join(folder, f"{self.name}.png")
        run("ffmpeg", "-v", "error", "-y", "-ss", str(seconds), "-i", self.path, "-frames:v", "1", png)
        self.pixels = run("ffmpeg", "-v", "error", "-i", png, "-f", "rawvideo", "-pix_fmt", "rgb24", "-")
        return self

    def at(self, x, y):
        i = (int(y) * self.width + int(x)) * 3
        return tuple(self.pixels[i:i + 3])

    def near(self, x, y, colour, by=28):
        return all(abs(a - b) <= by for a, b in zip(self.at(x, y), colour))

    def count(self, box, colour, by=24):
        _, x, y, w, h = box
        return sum(self.near(i, j, colour, by) for j in range(max(y, 0), min(y + h, self.height), 2)
                   for i in range(max(x, 0), min(x + w, self.width), 2))

    def has_camera(self):
        """The test camera is green on its left and violet on its right. Mirrored, it is the other way."""
        _, x, y, w, h = self.windows["Camera"]
        # The white bar that moves over it can cover one point of three, never two.
        sides = {"left": (0.12, 0.25, 0.38), "right": (0.62, 0.75, 0.88)}
        colours = {"left": (150, 30, 200), "right": (20, 160, 60)}
        good = {side: sum(self.near(x + w * part, y + h * 0.8, colours[side]) for part in parts) for side, parts in sides.items()}
        check(min(good.values()) >= 2,
              f"the camera is in the video at {x},{y} and mirrored: {good['left']} of 3 points violet on the left, {good['right']} of 3 green on the right")


def onsets(levels, step):
    """Times at which a row of on and off turns on."""
    return [i * step for i, (a, b) in enumerate(zip([True] + levels, levels)) if b and not a]


def sync(v):
    """The test camera flashes when the beep starts. Compares both in the finished file."""
    _, x, y, w, h = v.windows["Camera"]
    fps = 120
    raw = run("ffmpeg", "-v", "error", "-i", v.path, "-vf",
              f"crop=40:20:{x + w // 2 - 20}:{y + h // 2 - 10},fps={fps},scale=1:1:flags=area,format=gray", "-f", "rawvideo", "-")
    flashes = onsets([p > 200 for p in raw], 1 / fps)
    sound = array.array("h", run("ffmpeg", "-v", "error", "-i", v.path, "-ac", "1", "-ar", "48000", "-f", "s16le", "-"))
    loud = [max(map(abs, sound[i:i + 48])) > 3000 for i in range(0, len(sound) - 48, 48)]
    # Quiet between two waves of the tone is not the end of a beep.
    beeps = [t for t in onsets(loud, 0.001) if not any(loud[max(0, int(t * 1000) - 50):int(t * 1000)])]
    pairs = [(f - min(beeps, key=lambda b: abs(b - f))) * 1000 for f in flashes if beeps]
    print("        flashes at", [round(t, 2) for t in flashes], "beeps at", [round(t, 3) for t in beeps])
    check(len(pairs) >= 3 and all(-40 < p < 120 for p in pairs),
          "the picture comes after its sound by " + ", ".join(f"{p:.0f}" for p in pairs) + " ms")


def played(v, reference=None):
    """Beeps that another program played, with silence between them, where the device was idle.
    The reference is the loudest value that another recorder heard from the same speaker."""
    sound = array.array("h", run("ffmpeg", "-v", "error", "-i", v.path, "-ac", "1", "-ar", "48000", "-f", "s16le", "-"))
    loud = [max(map(abs, sound[i:i + 48])) > 1000 for i in range(0, len(sound) - 48, 48)]
    heard = [t for t in onsets(loud, 0.001) if not any(loud[max(0, int(t * 1000) - 100):int(t * 1000)])]
    began = [float(t) for t in re.search(r"beeps (.*)", v.log)[1].split()]
    print("        began at", began, "heard at", [round(t, 3) for t in heard], "loudest", max(map(abs, sound)))
    if reference is not None:
        print(f"        another recorder on the same machine heard {reference:.6f} at the loudest")
        if not heard and reference == 0:
            print("  NOT TESTABLE HERE: this machine gives every recorder silence instead of the computer's sound")
            return
    check(len(heard) == len(began), f"{len(heard)} of {len(began)} beeps are in the video")
    if len(heard) == len(began):
        late = [((h - heard[0]) - (b - began[0])) * 1000 for h, b in zip(heard, began)]
        check(all(abs(x) < 60 for x in late), "the time between them is right within " + ", ".join(f"{x:.0f}" for x in late[1:]) + " ms")


RED = (255, 59, 48)

plain = Video("plain")
plain.basics(5)
check(5 <= plain.frames < 60, f"a still screen gets few frames: {plain.frames}")
plain.frame(2)

pause = Video("pause")
pause.basics(6)
pause.frame(4).has_camera()
sync(pause)

everything = Video("all")
everything.basics(3)
everything.frame(1.5).has_camera()
for name in ("Main", "Bar"):
    box, other = everything.windows[name], pause.windows[name]
    check(box[0] and other[0], f"the {name.lower()} window was on screen in both videos")
    seen, left_out = everything.count(box, RED), pause.count(other, RED)
    check(seen > 20 and left_out == 0, f"its red shows when it is let in ({seen} points) and not in a normal video ({left_out})")

Video("file").basics(3)

camera = Video("camera")
camera.basics(8)
camera.frame(4).has_camera()
sync(camera)
print(f"        {camera.frames / camera.length:.1f} frames a second, {camera.dropped} dropped")

close = Video("close")
close.basics()

for name in ("computer", "microphone", "both"):
    v = Video(name)
    v.basics(9)
    if name == "computer":
        check(" computer=0 " not in v.log, "the computer's sound arrived, silent or not")
        with open(os.path.join(folder, "computer.reference")) as f:
            played(v, float(f.read().split()[0]))
    else:
        played(v)

# Made in the real app with Ctrl+Alt+R and Ctrl+Alt+P. With the two seconds of pause it would be about eight long.
path = os.path.join(folder, "shortcuts.mp4")
length = float(run("ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path))
bad = subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", path, "-f", "null", "-"], capture_output=True, text=True)
print("shortcuts:")
check(bad.returncode == 0 and not bad.stderr, "the video made with the shortcuts decodes from end to end" + bad.stderr[:300])
check(3 < length < 6.5, f"it is {length:.2f} s long, so the pause is not in it")

if failures:
    sys.exit(f"{len(failures)} wrong")
