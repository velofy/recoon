# recoon.velofy.co

The site for [Recoon](https://github.com/velofy/recoon). Static HTML, CSS and JavaScript, served by GitHub Pages from this branch. No build step, no analytics, no cookies.

- The artwork is made for this page: one ray-marched valley at first light and at night, its map in cut paper, and drawn pines. The first screen puts six plates (`sky`, `far`, `mast`, `near`, `shore`, `front`) at six distances. Without JavaScript, `dawn.webp` is the same picture, still.
- `app.js` paints the valley, moves the camera rectangle, and records the first screen into a clip with the browser's own `MediaRecorder`. The camera's picture and the clip stay in the page.
- `theme.js` names the visitor's system before the page paints, so its download is the filled button.
- The download links point to the latest release's files. The release has to keep these names: `Recoon-mac.dmg`, `Recoon-windows-x64.exe`, `Recoon-android.apk`.
- Red is the record light and nothing else.
- Fonts: Mona Sans and Commit Mono, both under the SIL Open Font License (`fonts/`).
