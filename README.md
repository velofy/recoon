# Recoon

Records your screen at full resolution, with your webcam in a small rectangle that you can drag
anywhere. For Mac and Windows. Videos stay on your computer, in a `Recoon` folder inside Movies or
Videos. No account, and no network code.

Download it at [recoon.velofy.co](https://recoon.velofy.co/).

- The whole display at its native pixels, at 60 or 30 frames a second, as an MP4 (H.264, or HEVC on
  displays larger than 4K)
- Your webcam in a small rectangle: drag it, or double-click it to change its size
- Your microphone and the computer's sound, mixed into one track that every player plays
- Pause and resume, a three second countdown, and a control bar that isn't in the video

Control-Option-R starts and stops. Control-Option-P pauses. On Windows, Option is Alt.

The Mac app needs Apple silicon and macOS 15 or later. It is developed and tested on macOS 27.2 only.

The Windows app needs 64-bit Windows 10 version 2004 or later. It is tested on Windows Server 2025
machines without a sound card, a webcam or a graphics card, so three things are untested on a real
PC: the computer's sound, real webcams, and the graphics card's encoder. Windows 10 may show a yellow
border around the screen while Recoon records.

## Install

**Mac:** open `Recoon-mac.dmg` and drag Recoon to Applications. The app isn't notarised by Apple, so
macOS blocks a downloaded copy the first time: open System Settings, Privacy & Security, and choose
Open Anyway. Then allow screen recording, camera and microphone when Recoon asks.

**Windows:** open `Recoon-windows-x64.exe`. There is nothing to install. The file isn't signed, so
SmartScreen warns the first time: choose More info, then Run anyway.

## How it is built

- `core/` is the engine, in [Rattle](https://github.com/anthropics/rattle): the video's clock, the
  sound mixer and the encoding plan.
- `Sources/` is the Mac app, in Swift: capture, the camera, encoding and the interface.
- `windows/` is the Windows app, in Rust.

The Rattle compiler proves the engine memory safe, and proves the contracts in `core/src/kernel.rt`:
the video's time never runs ahead of the clock, a copy never passes the end of its target, and a
mixed sample is never louder than full scale. Rattle builds only for Linux on x86-64, so the apps
compile the same files with rustc. The proof doesn't cover that build, the interface in
`core/portable/`, or the apps themselves. Rattle is a research preview.

```sh
scripts/build-app.sh        # dist/Recoon.app and the disk image
(cd windows && cargo build --release)   # Recoon.exe, on Windows
(cd core && cargo test)     # the engine's checks
tools/rattle.sh prove       # the proof, in a container
```

MIT.
