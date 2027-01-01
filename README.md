<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/wordmark-dark.svg">
    <img src="assets/wordmark-light.svg" width="300" alt="jshot">
  </picture>
</h1>

<p align="center">
  A small, fast screenshot and screen recording app for macOS.<br>
  Press a shortcut, and it's on your clipboard.
</p>

## Install

Requires macOS 14 or later on Apple silicon or Intel.

1. Download `jshot.zip` from the [latest release](https://github.com/Kron00/jshot/releases/latest) and open it.
2. Open jshot. Because it isn't notarized by Apple, macOS blocks the first launch. Go to **System Settings > Privacy & Security** and click **Open Anyway**.
3. Click **Move to Applications** to install it or replace an older copy.
4. Click **Allow…**, turn on jshot under Screen Recording, and relaunch.

After that, jshot updates itself quietly in the background from GitHub releases. Updates install only when their code signature matches the running app, and you can turn auto-updates off in Settings.

## Screenshots

Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>2</kbd>, grab what you want, and paste. Screenshots go straight to your clipboard and never touch disk.

| Action | Captures |
| --- | --- |
| Drag | An area |
| Click | The window under the pointer |
| Press <kbd>Return</kbd> | The whole screen |

While dragging, hold <kbd>Shift</kbd> for a square, <kbd>Option</kbd> to grow from the center, or <kbd>Space</kbd> to move the selection. Press <kbd>Esc</kbd> to cancel.

After each screenshot, a small popup shows for three seconds. Click **Edit** to mark it up with select, arrow, box, pen, highlighter, text, pixelate, and crop tools, or ignore the popup and paste.

<p align="center">
  <img src="assets/editor.png" width="590" alt="The jshot editor with a box, an arrow, and a label drawn on a chart">
</p>

## Screen recording

Same shortcut, no separate mode to switch into. The first time you record, macOS asks for microphone access.

| Action | Does |
| --- | --- |
| Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>2</kbd> twice | Start recording the screen under your pointer, with voice |
| Press once while recording | Pause or resume (closes the mic completely, no gap in the video) |
| Press twice, or click the menu bar timer | Stop and copy the video to your clipboard |

The video lands on your clipboard as an MP4 file. Paste it straight into a message, an issue, or an AI agent that can watch the frames and hear what you said.

- **Sharp text, tiny files.** jshot uses its own H.264 screen encoder built for text and UI, handing embedded video playback off to macOS's video chip inside the same standard MP4. It records every pixel of your display up to 4096 wide (one pixel per point on 5K and 6K displays). A minute of typing or talking takes about 0.5 MB, reading and scrolling takes 2 to 3.5 MB, and nonstop scrolling through code takes about 9 MB, compared to 400 MB from macOS's built-in recorder.
- **Follows your pointer.** With more than one display, move your pointer to another screen and the recording switches to it automatically.
- **Draw on screen.** Turn on **Show draw button in recording bar** in Settings to point things out live in red with arrow, circle, box, and pen tools. Hold <kbd>Shift</kbd> for straight lines, round circles, or squares, press <kbd>⌘</kbd><kbd>Z</kbd> to undo, or press <kbd>Esc</kbd> to stop and clear. Clicks draw while your keyboard still reaches your app, and you can drag the bar aside anytime.
- **Voice checks and quiet bar.** Voice volume levels itself automatically, and the recording bar warns you right away if your mic is silent, like on a MacBook with the lid closed. The bar never appears in the video. In Settings, you can turn off **Record microphone** or set the bar to fade out after two seconds when the draw button is off.
- **Automatic cleanup.** Recordings save to `Movies/jshot` and move to the Trash after 7 days so they don't pile up. Rename or move a video to keep it, or turn this off in Settings.

## Light and private

jshot is native Rust and AppKit, with no web view, no background helpers, and no idle polling. The universal download is 1.3 MB. It uses about 11 MB of memory when idle and about 25 MB while recording. You can change the shortcut or hide the menu bar icon in Settings, and reopen jshot anytime to get Settings back.

jshot needs no account and sends no telemetry. Screenshots stay on your clipboard, recordings stay in `Movies/jshot`, and the only network traffic is the GitHub update check, which you can turn off in Settings.

## Why I built it

AI agents now let people build their own apps, and most apps don't seem to be keeping up with the times. So I wanted to build something light, simple, fast, and customizable by anyone.

jshot is small and MIT licensed. Fork it, point your agent at the code, and make it yours.

## Build it yourself

```sh
git clone https://github.com/Kron00/jshot.git && cd jshot
scripts/signing-identity.sh
scripts/bundle.sh
open dist/jshot.app
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the code layout and test commands.

## License

[MIT](LICENSE)
