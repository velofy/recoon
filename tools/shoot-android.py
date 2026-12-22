#!/usr/bin/env python3
"""Uses Recoon on an emulator as a person would, and measures the videos it makes. For CI.

    tools/shoot-android.py               the whole walk, with dist/Recoon-android.apk and build/Signal.apk
    tools/shoot-android.py check a.mp4   the measurements alone

Pictures go to shots/ and videos to videos/. Every number that it prints comes from the files."""
import json, os, re, subprocess, sys, time
import numpy as np

APP, SIGNAL = "co.velofy.recoon", "co.velofy.signal"
API = os.environ.get("API", "0")
failures, limits = [], []
heard_elsewhere = 0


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


def limit(what):
    """Something that this emulator cannot show, so nothing is said about it. It is not a fault of the app."""
    print("EMULATOR " + what, flush=True)
    limits.append(what)


# The screen


def shot(name):
    os.makedirs("shots", exist_ok=True)
    with open(f"shots/api{API}-{name}.png", "wb") as f:
        f.write(adb("exec-out", "screencap -p", binary=True))


def screen(*arguments):
    apk = shell(f"pm path {SIGNAL}").strip().split(":", 1)[1]
    said = shell(f"CLASSPATH=/system/framework/uiautomator.jar:{apk} app_process / co.velofy.signal.Look {' '.join(map(str, arguments))} 2>&1", ok=False)
    if "\nend" not in said and not said.startswith("end"):
        print("the screen could not be read:", said[-600:])
    return said


def nodes():
    """Everything on the screen, the top window first, as (words, description, centre, kind, on)."""
    return [(n[0], n[1], (n[2], n[3]), n[4], n[5]) for n in (json.loads(line) for line in screen().splitlines() if line.startswith("["))]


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
            if re.fullmatch(pattern, n[0], re.I | re.S) or re.fullmatch(pattern, n[1], re.I | re.S):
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


START = r"Start now|Start|Start recording|Share screen|Share entire screen"


def answer(refuse=()):
    """Answers the system's questions about access. Returns what it was asked."""
    asked, until = [], time.time() + 12
    while time.time() < until:
        time.sleep(1)
        seen = nodes()
        # The question about recording comes last, and it is not answered here.
        if any(re.fullmatch(START, n[0], re.I) and "Button" in n[3] for n in seen):
            break
        question = next((n[0] for n in seen if re.search(r"^Allow .*\?$", n[0])), None)
        if not question:
            look("nothing", 0)  # The system may say that its own launcher hangs.
            continue
        until = time.time() + 12
        if question not in asked:
            asked.append(question)
        no = any(word in question for word in refuse)
        for n in seen:
            if re.fullmatch(NO if no else YES, n[0] or "", re.I) and "Button" in n[3]:
                shell("input tap %d %d" % n[2])
                break
    return asked


def consent(name=None):
    """The system's own question before each recording. It cannot be skipped."""
    if not look(START):
        shot("no-consent")
        raise RuntimeError("the system did not ask: %s" % [n[0] for n in nodes() if n[0]])
    if name:
        shot(name)
    tap(START)


def panel(button, name=None):
    """Taps a button of Recoon's notification."""
    shell("cmd statusbar expand-notifications")
    time.sleep(1.2)
    if name:
        shot(name)
    if not look(button, 2):  # The notification is folded.
        n = look(r"Recording your screen|Paused at .*", 5)
        if n:
            down = 500 * int(re.findall(r"(\d+)x\d+", shell("wm size"))[-1]) // 1080
            shell("input swipe %d %d %d %d 200" % (n[2][0], n[2][1], n[2][0], n[2][1] + down))
            time.sleep(1)
    tap(button)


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
    """From the main screen to a running recording."""
    tap("Record")
    consent()
    if pictures:
        time.sleep(1.2)
        shot(pictures)
    until = time.time() + 15
    while "Recording your screen" not in notifications() and time.time() < until:
        time.sleep(0.2)


def notifications():
    return shell(f"dumpsys notification --noredact | grep -A60 'pkg={APP}' | grep -E 'android.(title|text)='", ok=False)


def open_app():
    shell(f"am start -W -n {APP}/.MainActivity")
    time.sleep(3)


def expected(width, height):
    """An emulator encodes in software: up to 2048 pixels, or far fewer on Android 10. A phone has a chip for it."""
    if height <= 2048 and int(API) >= 30:
        return width // 2 * 2, height // 2 * 2
    limit(f"its software encoder takes no {width} x {height}, so only the smaller size is tested here")
    return None


def right_size(m, width, height, what):
    size = expected(width, height)
    if size:
        expect((m["width"], m["height"]) == size, f"{what} is the screen's own: {m['width']} x {m['height']}")
    else:
        expect(m["height"] < height and abs(m["width"] / m["height"] - width / height) < 0.003, f"{what} has the screen's shape: {m['width']} x {m['height']}")


def the_first_time(width, height):
    shell("cmd uimode night no")
    open_app()
    shot("01-first")
    tap("Record")
    print("asked:", answer(refuse=["pictures"]))
    tap("Cancel")
    expect(look("Record", 8) is not None and "Recording" not in notifications(), "without a yes to the system's question, nothing is recorded")
    tap("Record")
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
    right_size(m, width, height, "without the camera's permission there is a video, and its size")
    expect(m["audio"] is not None and m["streams"] == 2, "and one track of sound")


def access():
    tap("Back to Recoon")
    tap("Camera( OFF)?")
    print("asked:", answer())
    if not look("Allow, Appear on top", 3):
        expect(int(API) >= 30, "Android lends the place on top to an app that records, so Recoon does not ask for it")
        return
    tap("Record")
    expect(look("Show your camera while you record.", 5) is not None, "Recoon says what the camera needs before it records without it")
    shot("07-ask")
    tap("Open Settings")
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


def line(down):
    """One line of the pixels on the screen, from left to right."""
    raw = adb("exec-out", "screencap", binary=True)
    width, height = (int(x) for x in np.frombuffer(raw[:8], dtype="<u4"))
    return np.frombuffer(raw[-width * height * 4:], dtype=np.uint8).reshape(height, width, 4)[int(height * down), :, :3].astype(int)


def size_of_camera():
    """How wide the camera's rectangle is, counted in the pixels of the screen. All else on this line is blue."""
    pixels = line(0.68)
    other = np.flatnonzero(np.abs(pixels - np.median(pixels, axis=0)).sum(axis=1) > 60)
    return int(other[-1] - other[0] + 1) if len(other) else 0


def times():
    """What the app noted about its last recording, with the phone's own clock in seconds."""
    found = {}
    for line in shell("logcat -d -v epoch -s Recoon:I").splitlines():
        m = re.match(r"\s*([\d.]+) .*: (began|paused|resumed|stopped)(?: at (\d+) ms)?(?:, asked (\d+) ms before)?$", line.rstrip())
        if m and m[2] == "began":
            found = {}
        if m:
            found.setdefault(m[2], []).append((float(m[1]) - int(m[4] or 0) / 1000, int(m[3] or 0) / 1000))
    return found


def keys_often(m):
    # A key frame can only be where there is a picture, and an emulator makes few of them.
    most = 2.2 + 3 * m["longest"]
    ends = np.append(m["keys"], m["seconds"])
    expect(float(np.diff(ends).max()) < most, f"a key frame about every 2 s, and never more than {most:.1f} s apart: {np.round(np.diff(ends), 2).tolist()}")


def back_to_the_signal():
    """Closes the system's panel, and waits until the test's own picture is all there is."""
    until = time.time() + 30
    while time.time() < until:
        shell("cmd statusbar collapse")  # A slow emulator can miss it.
        time.sleep(1.5)
        if np.abs(np.median(line(0.68), axis=0) - (20, 60, 140)).sum() < 40:
            return
    print("the system's panel did not close")


def deaf():
    """Android can keep the sound from an app that is not in front. It notes when it does."""
    since, longest = {}, 0
    said = shell(f"dumpsys audio | grep 'pack:{APP}' | grep silenced", ok=False)
    for line in said.splitlines():
        m = re.search(r"(\d+):(\d+):(\d+)[:.](\d+) .*session:(\d+) src:(\S+) (not )?silenced", line)
        if not m:
            continue
        print("  ", line.strip())
        at = int(m[1]) * 3600 + int(m[2]) * 60 + int(m[3]) + int(m[4]) / 1000
        if not m[7] and "rec stop" not in line:
            since.setdefault(m[5], at)
        elif m[5] in since:
            longest = max(longest, at - since.pop(m[5]))
    now_deaf = "silenced:true" in said or bool(since)  # Android 10 only says how it is now.
    expect(said and not now_deaf and longest < 0.3, f"Android lets Recoon hear while it is behind another app. It was deaf for {longest * 1000:.0f} ms at most" + (", and it still is" if now_deaf else ""))


def with_the_camera(width, height):
    record("12-countdown")
    signal()
    time.sleep(6)
    shot("13-recording")
    deaf()
    panel("Pause")
    time.sleep(0.7)
    expect("Paused at" in notifications(), "the notification says that it is paused")
    shot("14-paused")
    time.sleep(3)
    tap("Resume")
    back_to_the_signal()
    shell(f"input swipe {width // 6} {height - height // 7} {width * 3 // 4} {height // 3 * 2} 600")
    time.sleep(2)
    shot("15-dragged")
    until = time.time() + 10
    while not size_of_camera() and time.time() < until:
        time.sleep(1)
    x, y = width * 3 // 4, height // 3 * 2
    before = after = size_of_camera()
    tries = 0
    while after == before and tries < 5:  # Android misses a double tap when the machine is too slow, as it does for a person.
        screen(x, y)
        tries += 1
        time.sleep(3)
        after = size_of_camera()
    expect(before > 0 and 1.2 < after / before < 1.5, f"two taps make the camera larger: from {before} to {after} pixels wide, at try {tries}")
    shot("16-larger")
    panel("Stop")
    look("Share", 30)
    time.sleep(1)
    shot("17-done")
    words = " ".join(n[0] for n in nodes())
    expect("could not be opened" not in words and "did not let" not in words, "the microphone, the phone's sound and the camera were all there")
    video = fetch("camera")
    m = measure(video)
    right_size(m, width, height, f"the size of the {m['codec']} video")
    keys_often(m)
    apart = m["audio"] and m["audio"]["seconds"] - m["seconds"]
    expect(apart is not None and abs(apart) < 0.1, f"sound and picture have the same length: {apart * 1000:.0f} ms apart")
    t = times()
    clock = t["stopped"][0][0] - t["began"][0][0]
    waited = t["resumed"][0][0] - t["paused"][0][0]
    expect(abs(m["seconds"] - (clock - waited)) < 0.3, f"the pause of {waited:.2f} s is cut out: {clock:.2f} s by the clock, a video of {m['seconds']:.2f} s")
    resumed = [r[1] for r in t["resumed"]]
    near = [min(abs(k - r) for k in m["keys"]) for r in resumed]
    expect(max(near) < 0.15, f"the picture after the pause is a key frame: resumed at {resumed}, nearest key {np.round(near, 3).tolist()} s away")
    flashes, beeps, apart = sync(video, m)
    expect(len(beeps) >= 4, "the phone's own sound is in the video")
    # The flash is in the video from the next picture on, so few pictures make it late. small() is the strict one.
    most = 0.1 + float(np.median(np.diff(m["times"]))) / 2
    if len(apart) < 3:
        limit("it draws too few pictures at full size to catch the flashes. The small screen shows whether sound and picture are together")
    else:
        expect(abs(np.median(apart)) < most, f"sound and picture are together: {np.median(apart) * 1000:.0f} ms, and {most * 1000:.0f} is the most")
    voice = tone(sound(video), 440)
    heard = float(np.mean(voice > 0.01))
    if heard < 0.05 and heard_elsewhere < 100:
        limit("its microphone is silent for every app, so a voice is not tested here")
    else:
        expect(heard > 0.8, f"the microphone is in the same track: 440 Hz in {heard:.0%} of the video")
    for i, at in enumerate((2.5, resumed[0] + 0.2 if resumed else 5, m["seconds"] - 5)):
        frame(video, at, f"shots/api{API}-18-frame-{i + 1}.png")


def loudness():
    """What another app hears from the emulator's microphone."""
    shell(f"am start -W -n {SIGNAL}/.SignalActivity --es listen yes")
    said, until = [], time.time() + 25
    while not said and time.time() < until:
        time.sleep(1)
        said = re.findall(r"loudness is (\d+)", shell("logcat -d -s Signal:I"))
    shell(f"am force-stop {SIGNAL}")
    return int(said[-1]) if said else 0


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
    said = notifications()
    until = time.time() + 15  # A slow emulator tells its apps late.
    while "Paused at" not in said and "Recording saved" not in said and time.time() < until:
        time.sleep(0.5)
        said = notifications()
    saved = "Recording saved" in said
    expect("Paused at" in said or saved, "with the screen off, the recording waits or is saved: " + said.strip().replace("\n", " "))
    shell("input keyevent KEYCODE_WAKEUP")
    shell("wm dismiss-keyguard")
    time.sleep(3)
    if not saved:
        until = time.time() + 15
        while "Recording your screen" not in notifications() and time.time() < until:
            time.sleep(0.5)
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
    right_size(m, width, height, "the size stays while the phone turns, and")
    frame(video, 4.5, f"shots/api{API}-25-frame-turned.png")


def without_sound():
    """The other choices, and whether they are kept."""
    open_app()
    for choice in ("Microphone( ON)?", r"Phone sound\n.*", "30 fps"):
        tap(choice)
        time.sleep(0.5)
    shell(f"am force-stop {APP}")
    open_app()
    kept = [look(c)[4] for c in ("Microphone( OFF)?", r"Phone sound\n.*", "30 fps")]
    expect(kept == [False, False, True], f"the choices are kept when the app ends: {kept}")
    record()
    signal()
    time.sleep(4)
    panel("Stop")
    look("Share", 30)
    m = measure(fetch("silent"))
    expect(m["streams"] == 1 and m["audio"] is None, "with both sounds off, the video has no sound track")
    most = max(int(np.sum((m["times"] >= t) & (m["times"] < t + 1))) for t in m["times"])
    expect(most <= 31, f"30 frames a second are the most: {most} in the busiest second")
    open_app()
    for choice in ("Microphone( OFF)?", r"Phone sound\n.*", "60 fps"):
        tap(choice)
        time.sleep(0.5)


def small():
    """A small screen, which this machine can draw and encode in time. So it shows how fast the app itself is.
    The emulator paints its make-believe camera in software, so the camera is off here."""
    shell("wm size 240x432")
    shell("wm density 107")
    time.sleep(3)
    open_app()
    tap("Camera( ON)?")
    record()
    signal()
    time.sleep(8)
    panel("Pause")
    time.sleep(3.3)
    tap("Resume")
    back_to_the_signal()
    time.sleep(12)
    panel("Stop")
    look("Share", 30)
    shot("27-small")
    video = fetch("small")
    m = measure(video)
    expect((m["width"], m["height"]) == (240, 432), f"a small screen has a video of its own size: {m['width']} x {m['height']}")
    pause = times()["resumed"][0][1]
    moving = m["times"][(m["times"] > m["seconds"] - 13) & (m["times"] < m["seconds"] - 4)]
    rate = 1 / np.diff(moving).mean()
    # A slow machine says nothing about the app. So Android's own recorder has to do the same there. It records no
    # sound, and it paints each picture once where Recoon paints it twice. So half of its rate is the least.
    signal()
    shell("screenrecord --time-limit 8 --bit-rate 1000000 /sdcard/own.mp4", ok=False)
    adb("pull", "/sdcard/own.mp4", "own.mp4", ok=False)
    own = 0
    if os.path.exists("own.mp4"):
        t = np.array([float(x) for x in run("ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time", "-of", "csv=p=0", "own.mp4", ok=False).replace(",", " ").split()])
        own = 1 / np.diff(t[t > 1]).mean() if len(t) > 20 else 0
    expect(rate > 24 or 0 < own * 0.5 < rate, f"{rate:.0f} pictures a second where the screen moves all the time. Android's own recorder makes {own:.0f} there")
    keys_often(m)
    flashes, beeps, apart = sync(video, m)
    for when, part in (("before", [f for f in flashes if f < pause - 0.5]), ("after", [f for f in flashes if f > pause + 0.5])):
        off = [x for x in (min((b - f for b in beeps), key=abs) for f in part) if abs(x) < 0.45] if beeps else []
        expect(len(off) >= 3 and abs(np.median(off)) < 0.1, f"sound and picture are together {when} the pause: " + (f"{np.median(off) * 1000:.0f} ms, seen {len(off)} times" if off else "nothing to compare"))
    shell("wm size reset")
    shell("wm density reset")
    open_app()
    tap("Camera( OFF)?")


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
        adb("install", "-r", "-g", "build/Signal.apk")
    # Windows about the emulator's own hanging launcher would cover the app. What hung is printed at the end,
    # and a hang or a crash of Recoon itself still fails.
    shell("settings put global hide_error_dialogs 1")
    width, height = map(int, re.findall(r"(\d+)x(\d+)", shell("wm size"))[-1])
    print(f"Android API {API}, a screen of {width} x {height}")
    global heard_elsewhere
    heard_elsewhere = loudness()
    print(f"the test's own app hears a loudness of {heard_elsewhere} from the microphone")
    for part in (lambda: the_first_time(width, height), access, looks, lambda: with_the_camera(width, height), after_it,
                 lambda: turned_and_locked(width, height), without_sound, small, too_large):
        name = part.__name__ if part.__name__ != "<lambda>" else part.__code__.co_names[0]
        print(f"\n== {name.replace('_', ' ')}", flush=True)
        try:
            part()
        except Exception as e:
            expect(False, f"{name}: {e!r}"[:1500])
            shot("error-" + name)
            shell("cmd statusbar collapse", ok=False)
    print("\n== what the system says")
    stuck = re.findall(r"ANR in .*", shell("logcat -d", ok=False))
    expect(not any(APP in line for line in stuck), "Recoon always answered")
    for name in sorted(set(re.findall(r"com\.android\.\w+", " ".join(stuck)))):
        limit(f"{name}, a part of the emulator's own system, stopped answering")
    print(shell("logcat -d -s Recoon:* AndroidRuntime:E", ok=False)[-8000:])
    expect(APP not in shell("logcat -d -b crash", ok=False), "nothing crashed")


if __name__ == "__main__":
    if sys.argv[1:2] == ["check"]:
        for name in sys.argv[2:]:
            sync(name, measure(name))
    else:
        walk()
    print("\n" + "\n".join(["Limits of this emulator, which say nothing about the app:"] + list(dict.fromkeys(limits))) if limits else "")
    print("\n" + ("\n".join(["Failed:"] + failures) if failures else "Everything passed."))
    sys.exit(bool(failures))
