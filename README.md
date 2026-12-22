# Recoon

Records your Mac's screen at full resolution, with your webcam in a small rectangle that you can
drag anywhere. Videos stay on your Mac, in `Movies/Recoon`. No account, and no network code.

- The whole display at its native pixels, at 60 or 30 frames a second, as an MP4 (H.264, or HEVC on
  displays larger than 4K)
- Your webcam in a small rectangle: drag it, or double-click it to change its size
- Your microphone and the computer's sound, mixed into one track that every player plays
- Pause and resume, a three second countdown, and a control bar that isn't in the video

Control-Option-R starts and stops. Control-Option-P pauses.

Needs Apple silicon and macOS 15 or later. Developed and tested on macOS 27.2 only.

## Install

Open `Recoon-1.0.0.dmg` and drag Recoon to Applications. The app isn't notarised by Apple, so macOS
blocks a downloaded copy the first time: open System Settings, Privacy & Security, and choose Open
Anyway. Then allow screen recording, camera and microphone when Recoon asks.

## How it is built

- `core/` is the engine, in [Rattle](https://github.com/anthropics/rattle): the video's clock, the
  sound mixer and the encoding plan.
- `Sources/` is the Mac app, in Swift: capture, the camera, encoding and the interface.

The Rattle compiler proves the engine memory safe, and proves the contracts in `core/src/kernel.rt`:
the video's time never runs ahead of the clock, a copy never passes the end of its target, and a
mixed sample is never louder than full scale. Rattle builds only for Linux on x86-64, so the Mac app
compiles the same files with rustc. The proof doesn't cover that build, the C interface in
`core/portable/`, or the Swift code. Rattle is a research preview.

```sh
scripts/build-app.sh        # dist/Recoon.app and the disk image
(cd core && cargo test)     # the engine's checks
tools/rattle.sh prove       # the proof, in a container
```

MIT.
