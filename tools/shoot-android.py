#!/usr/bin/env python3
"""Uses Recoon on an emulator as a person would, and measures the videos it makes. For CI.

    tools/shoot-android.py               the whole walk, with dist/Recoon-android.apk and build/Signal.apk
    tools/shoot-android.py check a.mp4   the measurements alone

Pictures go to shots/ and videos to videos/. Every number that it prints comes from the files."""
import json, os, re, subprocess, sys, time
import xml.etree.ElementTree as ET
import numpy as np

APP, SIGNAL = "co.velofy.recoon", "co.velofy.signal"
API = os.environ.get("API", "0")
failures = []


def run(*args, ok=True, binary=False):
    p = subprocess.run([str(a) for a in args], capture_output=True, timeout=120)
    if ok and p.returncode:
        raise RuntimeError(f"{args}: {p.stdout[-800:]!r} {p.stderr[-1500:]!r}")
    return p.stdout if binary else p.stdout.decode(errors="replace")


def adb(*args, **more):
    return run("adb", *args, **more)


def shell(command, **more):
    return adb("shell", command, **more)


def expect(good, what):
    print(("ok      " if good else "FAILED  ") + what, flush=True)
    if not good:
        failures.append(what)


# The screen


def shot(name):
    os.makedirs("shots", exist_ok=True)
    with open(f"shots/api{API}-{name}.png", "wb") as f:
        f.write(adb("exec-out", "screencap -p", binary=True))


def nodes():
    """Everything on the screen, as (words, description, centre, kind, checked)."""
    for _ in range(6):
        said = shell("uiautomator dump /sdcard/ui.xml", ok=False)
        if "dumped" in said:
            break
        time.sleep(0.5)
    else:
        return []
    found = []
    for n in ET.fromstring(shell("cat /sdcard/ui.xml")).iter("node"):
        l, t, r, b = map(int, re.findall(r"-?\d+", n.get("bounds")))
        found.append((n.get("text"), n.get("content-desc"), ((l + r) // 2, (t + b) // 2), n.get("class"), n.get("checked") == "true", n.get("resource-id")))
    return found


def look(pattern, wait=15):
    """The first thing on the screen whose words match, or None."""
    until = time.time() + wait
    while True:
        for n in nodes():
            if re.fullmatch(pattern, n[0] or "") or re.fullmatch(pattern, n[1] or ""):
                return n
        if time.time() > until:
            return None


def tap(pattern, wait=15):
    n = look(pattern, wait)
    if not n:
        shot("missing-" + re.sub(r"\W+", "-", pattern)[:40])
        words = [x[0] or x[1] for x in nodes() if x[0] or x[1]]
        raise RuntimeError(f"nothing on the screen matches {pattern}: {words}")
    shell("input tap %d %d" % n[2])
    return n


YES = r"While using the app|Allow only while using the app|Allow"
NO = r"Don.t allow|Deny"


def answer(refuse=()):
    """Answers the system's questions about access. Returns what it was asked."""
    asked = []
    for _ in range(8):
        time.sleep(1)
        seen = nodes()
        question = next((n[0] for n in seen if n[0] and re.search(r"^Allow .*\?$", n[0])), None)
        if not question:
            break
        asked.append(question)
        no = any(word in question for word in refuse)
        for n in seen:
            if re.fullmatch(NO if no else YES, n[0] or "") and "Button" in n[3]:
                shell("input tap %d %d" % n[2])
                break
    return asked


def consent(name=None):
    """The system's own question before each recording. It cannot be skipped."""
    start = r"Start now|Start|Start recording|Share screen|Share entire screen"
    if not look(start):
        shot("no-consent")
        raise RuntimeError("the system did not ask: %s" % [n[0] for n in nodes() if n[0]])
    if name:
        shot(name)
    tap(start)


def panel(button, name=None):
    """Taps a button of Recoon's notification."""
    shell("cmd statusbar expand-notifications")
    time.sleep(1.2)
    if name:
        shot(name)
    if not look(button, 2):  # The notification is folded.
        n = look(r"Recording your screen|Paused at .*", 5)
        if n:
            shell("input swipe %d %d %d %d 200" % (n[2][0], n[2][1], n[2][0], n[2][1] + 500))
            time.sleep(1)
    before = time.time()
    tap(button)
    return before


def signal():
    shell(f"am start -W -n {SIGNAL}/.SignalActivity")


def newest():
    names = [n for n in shell("ls -t /sdcard/Movies/Recoon/ 2>/dev/null", ok=False).splitlines() if n.endswith(".mp4") and not n.startswith(".")]
    return names[0] if names else None


def fetch(name):
    os.makedirs("videos", exist_ok=True)
    source = newest()
    if not source:
        raise RuntimeError("there is no recording: " + shell("ls -la /sdcard/Movies/ /sdcard/Movies/Recoon/", ok=False))
    expect(bool(re.fullmatch(r"Recoon \d{4}-\d\d-\d\d at \d\d\.\d\d\.\d\d\.mp4", source)), f"the file's name is right: {source}")
    to = f"videos/api{API}-{name}.mp4"
    adb("pull", f"/sdcard/Movies/Recoon/{source}", to)
    return to


# The videos


def frame(video, at, to):
    os.makedirs("shots", exist_ok=True)
    run("ffmpeg", "-y", "-loglevel", "error", "-ss", at, "-i", video, "-frames:v", 1, to)


def measure(video):
    """What is in the file, by its own account and by decoding all of it."""
    p = json.loads(run("ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", video))
    v = next(s for s in p["streams"] if s["codec_type"] == "video")
    a = next((s for s in p["streams"] if s["codec_type"] == "audio"), None)
    packets = json.loads(run("ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time,flags,size", "-of", "json", video))["packets"]
    times = np.array([float(x["pts_time"]) for x in packets])
    keys = [float(x["pts_time"]) for x in packets if "K" in x["flags"]]
    complaints = subprocess.run(["ffmpeg", "-v", "warning", "-xerror", "-i", video, "-f", "null", "-"], capture_output=True).stderr.decode().strip()
    m = dict(codec=v["codec_name"], profile=v.get("profile"), width=v["width"], height=v["height"], seconds=float(v["duration"]), frames=len(times),
             times=times, keys=keys, longest=float(np.diff(times).max()) if len(times) > 1 else 0, bits=int(v.get("bit_rate", 0)), colour=v.get("color_space"),
             audio=a and dict(codec=a["codec_name"], rate=a["sample_rate"], channels=a["channels"], seconds=float(a["duration"])),
             streams=len(p["streams"]), size=int(p["format"]["size"]))
    print({k: x for k, x in m.items() if k != "times"})
    expect(not complaints, f"{video}: every frame decodes" + (": " + complaints[:400] if complaints else ""))
    expect(bool(np.all(np.diff(times) > 0)), "the times of the pictures only go up")
    return m


def sound(video):
    raw = run("ffmpeg", "-v", "error", "-i", video, "-vn", "-ac", 1, "-ar", 48000, "-f", "f32le", "-", binary=True)
    return np.frombuffer(raw, dtype=np.float32)


def tone(samples, hertz, step=240, width=480):
    """How loud one tone is, every 5 ms."""
    count = max(0, (len(samples) - width) // step)
    wave = np.exp(-2j * np.pi * hertz * np.arange(width) / 48000) * np.hanning(width)
    return np.array([abs(np.dot(samples[i * step:i * step + width], wave)) for i in range(count)]) * 4 / width


def rises(level, times, least):
    on = level > least
    return [times[i] for i in range(1, len(on)) if on[i] and not on[i - 1]]


def sync(video, m):
    """When the band turns white against when the tone begins."""
    raw = run("ffmpeg", "-v", "error", "-i", video, "-vf", "crop=iw*0.8:ih*0.02:iw*0.1:ih*0.20,scale=1:1:flags=area,format=gray", "-fps_mode", "passthrough", "-f", "rawvideo", "-", binary=True)
    band = np.frombuffer(raw, dtype=np.uint8)[:len(m["times"])]
    flashes = rises(band, m["times"][:len(band)], 150)
    level = tone(sound(video), 1000)
    beeps = rises(level, np.arange(len(level)) * 0.005 + 0.005, 0.1)
    apart = [min((b - f for b in beeps), key=abs) for f in flashes if beeps]
    apart = [x for x in apart if abs(x) < 0.45]
    print("flashes", np.round(flashes, 3).tolist(), "\nbeeps  ", np.round(beeps, 3).tolist(), "\nsound after picture, ms", [round(x * 1000) for x in apart])
    return flashes, beeps, apart


def walk():
    if os.path.exists("dist/Recoon-android.apk"):
        adb("install", "-r", "dist/Recoon-android.apk")
        adb("install", "-r", "build/Signal.apk")
    shell("settings put global window_animation_scale 1", ok=False)
    width, height = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
    print(f"Android API {API}, a screen of {width} x {height}")

    print("\n== The first time, and a recording without the camera")
    shell("cmd uimode night no")
    shell(f"am start -W -n {APP}/.MainActivity")
    time.sleep(3)
    shot("1-first")
    tap("Record")
    print("asked:", answer(refuse=["pictures"]))
    consent("2-consent")
    time.sleep(1.5)
    shot("3-countdown-plain")
    time.sleep(2.5)
    signal()
    time.sleep(6)
    shot("4-recording-plain")
    panel("Stop", "5-notification")
    expect(look("Share", 30) is not None, "the finished recording opens after Stop")
    time.sleep(1)
    shot("6-done-plain")
    m = measure(fetch("plain"))
    expect((m["width"], m["height"]) == (width // 2 * 2, height // 2 * 2), "the video has the screen's own size")
    expect(m["audio"] is not None and m["streams"] == 2, "one track of sound")

    print("\n== Access to the camera, then a recording with it, with a pause")
    tap("Back to Recoon")
    tap("Camera")
    print("asked:", answer())
    if look("Allow, Appear on top", 5):
        tap("Allow, Appear on top")
        time.sleep(2)
        shot("7-appear-on-top")
        if look("Recoon", 1) and not look("Allow display over other apps", 1):
            tap("Recoon")
        if look("Allow display over other apps", 4):
            tap("Allow display over other apps")
        time.sleep(1)
    allowed = "allow" in shell(f"appops get {APP} SYSTEM_ALERT_WINDOW")
    expect(allowed, "the camera may appear on top, set in the system's own screen")
    if not allowed:
        shell(f"appops set {APP} SYSTEM_ALERT_WINDOW allow")
    shell(f"am start -W -n {APP}/.MainActivity")
    time.sleep(4)
    shot("8-main-light")
    shell("cmd uimode night yes")
    time.sleep(4)
    shot("9-main-dark")
    shell("cmd uimode night no")
    time.sleep(2)
    tap("Record")
    consent()
    time.sleep(1.2)
    shot("10-countdown")
    time.sleep(2.8)
    signal()
    time.sleep(6)
    shot("11-recording")
    panel("Pause")
    time.sleep(0.5)
    shot("12-paused")
    time.sleep(4)
    tap("Resume")
    shell("cmd statusbar collapse")
    time.sleep(3)
    s = 160 * width // 411 // 2
    shell(f"input swipe {width // 10 + s // 2} {height - height // 6} {width * 3 // 4} {height // 3 * 2} 600")
    time.sleep(3)
    shot("13-dragged")
    panel("Stop")
    look("Share", 30)
    shot("14-done")
    video = fetch("camera")
    m = measure(video)
    expect(m["codec"] == "h264" and (m["width"], m["height"]) == (width // 2 * 2, height // 2 * 2), "H.264 at the screen's own size")
    expect(m["audio"] is not None and abs(m["audio"]["seconds"] - m["seconds"]) < 0.1, "sound and picture have the same length")
    sync(video, m)
    for i, at in enumerate((1.5, m["seconds"] / 2, m["seconds"] - 4)):
        frame(video, at, f"shots/api{API}-frame-{i + 1}.png")

    print("\n== What the system says")
    print(shell("logcat -d -s Recoon:* AndroidRuntime:E", ok=False)[-6000:])
    expect("co.velofy.recoon" not in shell("logcat -d -b crash", ok=False), "nothing crashed")


if __name__ == "__main__":
    if sys.argv[1:2] == ["check"]:
        for name in sys.argv[2:]:
            sync(name, measure(name))
    else:
        try:
            walk()
        except Exception as e:
            failures.append(repr(e))
            shot("error")
            print(shell("logcat -d", ok=False)[-20000:])
    print("\n" + ("\n".join(["Failed:"] + failures) if failures else "Everything passed."))
    sys.exit(bool(failures))
