#!/usr/bin/env python3
"""Uses Recoon on an emulator as a person would, and measures the videos it makes. For CI.

    tools/shoot-android.py               the whole walk, with dist/Recoon-android.apk and build/Signal.apk
    tools/shoot-android.py check a.mp4   the measurements alone

Pictures go to shots/ and videos to videos/. Every number that it prints comes from the files."""
import json, os, re, subprocess, sys, time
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
    """Everything on the screen, the top window first, as (words, description, centre, kind)."""
    apk = shell(f"pm path {SIGNAL}").strip().split(":", 1)[1]
    said = shell(f"CLASSPATH=/system/framework/uiautomator.jar:{apk} app_process / co.velofy.signal.Look 2>&1", ok=False)
    if "\nend" not in said and not said.startswith("end"):
        print("the screen could not be read:", said[-600:])
    return [(n[0], n[1], (n[2], n[3]), n[4]) for n in (json.loads(line) for line in said.splitlines() if line.startswith("["))]


def look(pattern, wait=15):
    """The first thing on the screen whose words match, or None."""
    until = time.time() + wait
    while True:
        seen = nodes()
        stuck = next((n for n in seen if "responding" in n[0]), None)
        if stuck:  # A slow emulator says that about its own launcher.
            print("the system says:", stuck[0])
            for n in seen:
                if n[0] == "Wait":
                    shell("input tap %d %d" % n[2])
            continue
        for n in seen:
            # Some systems write their buttons in capitals.
            if re.fullmatch(pattern, n[0] or "", re.I) or re.fullmatch(pattern, n[1] or "", re.I):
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
    look(r"Allow .*\?", 6)
    for _ in range(8):
        time.sleep(1)
        seen = nodes()
        question = next((n[0] for n in seen if n[0] and re.search(r"^Allow .*\?$", n[0])), None)
        if not question:
            break
        asked.append(question)
        no = any(word in question for word in refuse)
        for n in seen:
            if re.fullmatch(NO if no else YES, n[0] or "", re.I) and "Button" in n[3]:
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
    complaints = subprocess.run(["ffmpeg", "-v", "warning", "-xerror", "-i", video, "-fps_mode", "passthrough", "-enc_time_base", "demux", "-f", "null", "-"], capture_output=True).stderr.decode().strip()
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


def record(pictures=None):
    """From the main screen to a running recording. Returns when the answer to the system was given."""
    tap("Record")
    consent()
    answered = time.time()
    if pictures:
        time.sleep(1.2)
        shot(pictures)
    until = answered + 15
    while "Recording your screen" not in notifications() and time.time() < until:
        time.sleep(0.2)
    return answered


def notifications():
    return shell(f"dumpsys notification --noredact | grep -A60 'pkg={APP}' | grep -E 'android.(title|text)='", ok=False)


def open_app():
    shell(f"am start -W -n {APP}/.MainActivity")
    time.sleep(3)


def expected(width, height):
    """The encoder of the older emulators ends at 2048 pixels. A phone's does not."""
    most = max(int(x) for x in re.findall(r"encodes \d+x(\d+)", shell("logcat -d -s Recoon:I")) or [0])
    if height <= 2048 or most >= height // 2 * 2:
        return width // 2 * 2, height // 2 * 2
    print(f"this emulator's encoder takes no {width} x {height}")
    return None


def right_size(m, width, height, what):
    size = expected(width, height)
    expect((m["width"], m["height"]) == size if size else abs(m["width"] / m["height"] - width / height) < 0.003, f"{what}: {m['width']} x {m['height']}")


def the_first_time(width, height):
    shell("cmd uimode night no")
    open_app()
    shot("01-first")
    tap("Record")
    print("asked:", answer(refuse=["pictures"]))
    consent("02-consent")
    time.sleep(1.5)
    shot("03-countdown-plain")
    time.sleep(2.5)
    signal()
    time.sleep(5)
    shot("04-recording-plain")
    panel("Stop", "05-notification")
    expect(look("Share", 30) is not None, "the finished recording opens after Stop")
    time.sleep(1)
    shot("06-done-plain")
    m = measure(fetch("plain"))
    right_size(m, width, height, "without the camera's permission, the video has the screen's own size")
    expect(m["audio"] is not None and m["streams"] == 2, "and one track of sound")


def access():
    tap("Back to Recoon")
    tap("Camera( OFF)?")
    print("asked:", answer())
    if not look("Allow, Appear on top", 3):
        expect(int(API) >= 30, "Android lends the place on top to an app that records, so Recoon does not ask for it")
        return
    tap("Allow, Appear on top")
    time.sleep(2)
    shot("07-appear-on-top")
    if not look("Allow display over other apps", 1):
        tap("Recoon")
    tap("Allow display over other apps")
    time.sleep(1)
    expect("allow" in shell(f"appops get {APP} SYSTEM_ALERT_WINDOW"), "the camera may appear on top, set in the system's own screen")


def looks():
    open_app()
    shot("08-main-light")
    shell("cmd uimode night yes")
    time.sleep(3)
    shot("09-main-dark")
    shell("cmd uimode night no")
    shell("settings put system font_scale 1.8")
    time.sleep(3)
    shot("10-main-large-text")
    shell("settings put system font_scale 1.0")
    turn(1)
    shot("11-main-turned")
    turn(0)


def turn(rotation):
    for command in ("cmd window user-rotation", "wm set-user-rotation"):  # The second is the older name.
        shell(f"{command} lock {rotation}", ok=False)
    time.sleep(3)


def with_the_camera(width, height):
    answered = record("12-countdown")
    signal()
    time.sleep(6)
    shot("13-recording")
    pause = panel("Pause")
    time.sleep(0.7)
    expect("Paused at" in notifications(), "the notification says that it is paused")
    shot("14-paused")
    time.sleep(3)
    resume = time.time()
    tap("Resume")
    shell("cmd statusbar collapse")
    time.sleep(3)
    shell(f"input swipe {width // 6} {height - height // 7} {width * 3 // 4} {height // 3 * 2} 600")
    time.sleep(2)
    shot("15-dragged")
    x, y = width * 3 // 4, height // 3 * 2
    shell(f"input tap {x} {y} & input tap {x} {y}")
    time.sleep(3)
    shot("16-larger")
    stop = panel("Stop")
    look("Share", 30)
    time.sleep(1)
    shot("17-done")
    video = fetch("camera")
    m = measure(video)
    right_size(m, width, height, f"{m['codec']} at the screen's own size")
    expect(float(np.diff(m["keys"]).max()) < 3.2, f"a key frame at least every 3 s: {np.round(np.diff(m['keys']), 2).tolist()}")
    expect(m["audio"] is not None and abs(m["audio"]["seconds"] - m["seconds"]) < 0.1, "sound and picture have the same length")
    expected = stop - answered - 3.2 - (resume - pause)
    expect(abs(m["seconds"] - expected) < 2.5, f"the pause of {resume - pause:.1f} s is not in the video: {m['seconds']:.1f} s, about {expected:.1f} s expected")
    resumed = [int(x) / 1000 for x in re.findall(r"resumed at (\d+) ms", shell("logcat -d -s Recoon:I"))]
    near = [min(abs(k - r) for k in m["keys"]) for r in resumed]
    expect(bool(near) and max(near) < 0.15, f"the picture after the pause is a key frame: resumed at {resumed}, nearest key {np.round(near, 3).tolist()} s away")
    flashes, beeps, apart = sync(video, m)
    expect(len(beeps) >= 4, "the phone's own sound is in the video")
    expect(bool(apart) and abs(np.median(apart)) < 0.15, "sound and picture are together")
    voice = tone(sound(video), 440)
    print("440 Hz from the microphone: median", round(float(np.median(voice)), 4), ", present in", f"{np.mean(voice > 0.01):.0%}", "of the video")
    for i, at in enumerate((2.5, resumed[0] + 0.2 if resumed else 5, m["seconds"] - 5)):
        frame(video, at, f"shots/api{API}-18-frame-{i + 1}.png")


def after_it():
    tap("Play")
    time.sleep(3)
    shot("19-playing")
    tap("Share")
    time.sleep(3)
    shot("20-share")
    shell("input keyevent KEYCODE_BACK")
    time.sleep(1)
    before = newest()
    tap("Delete")
    time.sleep(1)
    shot("21-delete")
    tap("Delete")
    time.sleep(2)
    expect(newest() != before, "Delete removes the file")
    expect(look("Record", 10) is not None, "and leads back to the main screen")


def turned_and_locked(width, height):
    open_app()
    record()
    signal()
    time.sleep(2)
    turn(1)
    shot("22-turned")
    turn(0)
    shell("input keyevent KEYCODE_SLEEP")
    time.sleep(3)
    said = notifications()
    saved = "Recording saved" in said
    expect("Paused at" in said or saved, "with the screen off, the recording waits or is saved: " + said.strip().replace("\n", " "))
    shell("input keyevent KEYCODE_WAKEUP")
    shell("wm dismiss-keyguard")
    time.sleep(3)
    if not saved:
        expect("Recording your screen" in notifications(), "it goes on when the phone is unlocked")
        shot("23-unlocked")
        adb("root")
        time.sleep(3)
        adb("wait-for-device")
        apk = shell(f"pm path {SIGNAL}").strip().split(":", 1)[1]
        print(shell(f"CLASSPATH={apk} app_process / co.velofy.signal.EndSharing 2>&1", ok=False).strip()[-600:])
    until = time.time() + 20
    while "Recording saved" not in notifications() and time.time() < until and not look("Android ended the recording.*", 0.1):
        time.sleep(0.5)
    if not look("Android ended the recording.*", 1):  # Android does not let an app open its screen from the background.
        shell("cmd statusbar expand-notifications")
        shot("24-saved-note")
        tap("Recording saved")
    expect(look("Android ended the recording.*", 20) is not None, "when the system ends the sharing, the recording is saved and shown")
    shot("24-ended")
    video = fetch("turned")
    m = measure(video)
    right_size(m, width, height, "the video keeps its size while the phone turns")
    frame(video, 4.5, f"shots/api{API}-25-frame-turned.png")


def too_large():
    shell("wm size 1440x3200")
    shell("wm density 560")
    time.sleep(4)
    open_app()
    record()
    signal()
    time.sleep(3)
    panel("Stop")
    expect(look("Your screen has 1440 . 3200 pixels.*", 30) is not None, "it says so when the encoder takes no such size")
    shot("26-smaller")
    video = fetch("large")
    m = measure(video)
    print("a screen of 1440 x 3200 became", m["width"], "x", m["height"])
    expect(m["height"] < 3200 and abs(m["width"] / m["height"] - 1440 / 3200) < 0.003, "the smaller video has the screen's shape")
    shell("wm size reset")
    shell("wm density reset")
    time.sleep(3)


def walk():
    if os.path.exists("dist/Recoon-android.apk"):
        adb("install", "-r", "dist/Recoon-android.apk")
        adb("install", "-r", "build/Signal.apk")
    width, height = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
    print(f"Android API {API}, a screen of {width} x {height}")
    for part in (lambda: the_first_time(width, height), access, looks, lambda: with_the_camera(width, height), after_it,
                 lambda: turned_and_locked(width, height), too_large):
        name = part.__name__ if part.__name__ != "<lambda>" else part.__code__.co_names[0]
        print(f"\n== {name.replace('_', ' ')}", flush=True)
        try:
            part()
        except Exception as e:
            expect(False, f"{name}: {e!r}"[:1500])
            shot("error-" + name)
            shell("cmd statusbar collapse", ok=False)
    print("\n== what the system says")
    print(shell("logcat -d -s Recoon:* AndroidRuntime:E", ok=False)[-8000:])
    expect(APP not in shell("logcat -d -b crash", ok=False), "nothing crashed")


if __name__ == "__main__":
    if sys.argv[1:2] == ["check"]:
        for name in sys.argv[2:]:
            sync(name, measure(name))
    else:
        walk()
    print("\n" + ("\n".join(["Failed:"] + failures) if failures else "Everything passed."))
    sys.exit(bool(failures))
