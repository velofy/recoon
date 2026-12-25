<h1 align="center">Recoon</h1>

<p align="center"><strong>Your screen at full resolution, with your webcam in a small rectangle.</strong></p>

<p align="center">
  <a href="https://github.com/velofy/recoon/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/velofy/recoon?color=FF3B30&label=release"></a>
  <img alt="Runs on Mac, Windows and Android" src="https://img.shields.io/badge/runs_on-Mac,_Windows_and_Android-18181A">
  <a href="#how-it-is-built"><img alt="Engine proved with Rattle" src="https://img.shields.io/badge/engine-proved_with_Rattle-18181A"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-18181A"></a>
</p>

<p align="center">
  <a href="https://github.com/velofy/recoon/releases/latest/download/Recoon-mac.dmg"><strong>Mac</strong></a> ·
  <a href="https://github.com/velofy/recoon/releases/latest/download/Recoon-windows-x64.exe"><strong>Windows</strong></a> ·
  <a href="https://github.com/velofy/recoon/releases/latest/download/Recoon-android.apk"><strong>Android</strong></a> ·
  <a href="https://recoon.velofy.co/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="#how-it-is-built">How it is built</a>
</p>

Recoon records your screen, with your webcam in a small rectangle that you can drag anywhere. Videos
stay on your own machine, in a `Recoon` folder inside Movies or Videos. No account, and no network code.

<p align="center">
  <img alt="Recoon on a Mac: choose the screen, the camera and its size, the microphone, the computer's sound and the frame rate, then press Record" src="https://raw.githubusercontent.com/velofy/recoon/gh-pages/assets/window-mac.webp" width="380">
</p>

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

The Android app needs Android 10 or later. It is tested on emulators with Android 10, 14 and 15, and
untested on a real phone. Android asks for your consent before each recording. Some apps don't share
their sound, and on Android 10 a recording ends at about 3.9 GB.

## Install

**Mac:** open `Recoon-mac.dmg` and drag Recoon to Applications. The app isn't notarised by Apple, so
macOS blocks a downloaded copy the first time: open System Settings, Privacy & Security, and choose
Open Anyway. Then allow screen recording, camera and microphone when Recoon asks.

**Windows:** open `Recoon-windows-x64.exe`. There is nothing to install. The file isn't signed, so
SmartScreen warns the first time: choose More info, then Run anyway.

**Android:** open `Recoon-android.apk` and allow your browser to install it. The certificate of the
released app has the SHA-256 digest
`419942abff6c3eda8ded29eea338ba84441b2883487f9ef6e1aa356340d9a6d3`.

## How it is built

- `core/` is the engine, in [Rattle](https://github.com/anthropics/rattle): the video's clock, the
  sound mixer and the encoding plan.
- `Sources/` is the Mac app, in Swift: capture, the camera, encoding and the interface.
- `windows/` is the Windows app, in Rust.
- `android/` is the Android app, in Java.

The Rattle compiler proves the engine memory safe, and proves the contracts in `core/src/kernel.rt`:
the video's time never runs ahead of the clock, a copy never passes the end of its target, and a
mixed sample is never louder than full scale. Rattle builds only for Linux on x86-64, so the apps
compile the same files with rustc. The proof doesn't cover that build, the interface in
`core/portable/`, or the apps themselves. Rattle is a research preview.

```sh
scripts/build-app.sh        # dist/Recoon.app and the disk image
(cd windows && cargo build --release)   # Recoon.exe, on Windows
tools/package-android.sh    # dist/Recoon-android.apk, with the Android SDK and NDK
(cd core && cargo test)     # the engine's checks
tools/rattle.sh prove       # the proof, in a container
```

## License

[MIT](LICENSE). Made by [Velofy](https://velofy.co/). Co-founder: [Anish Kr Singh](https://anishfyi.com/).
