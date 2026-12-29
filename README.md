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
2. Open jshot. Because it doesn't have Apple notarization, macOS blocks the first launch. Go to **System Settings > Privacy & Security** and click **Open Anyway**.
3. Click **Move to Applications** to install it or replace an older copy.
4. Click **Allow…**, turn on jshot under Screen Recording, and relaunch.

After that, jshot updates itself from GitHub releases. Updates install only when their code signature matches the running app, and they happen in the background without opening a window. If you click **Check Now** in Settings instead, jshot comes back with Settings open to show that it updated. You can turn auto-updates off in Settings.

## Screenshots

Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>2</kbd>, grab what you want, and paste. Screenshots go straight to your clipboard and never touch disk.

| Action | Captures |
| --- | --- |
| Drag | An area |
| Click | The window under the pointer |
| Press <kbd>Return</kbd> | The whole screen |

While dragging, hold <kbd>Shift</kbd> for a square, <kbd>Option</kbd> to grow from the center, or <kbd>Space</kbd> to move the selection. Press <kbd>Esc</kbd> to cancel.

After each screenshot, a small popup shows for three seconds. Click **Edit** to mark up the screenshot with select, arrow, box, pen, highlighter, text, pixelate, and crop tools, or ignore the popup and paste.

You can change the shortcut in Settings. You can also hide the menu bar icon there and reopen jshot anytime to get Settings back.

<p align="center">
  <img src="assets/editor.png" width="590" alt="The jshot editor with a box, an arrow, and a label drawn on a chart">
</p>

## Screen recording

Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>2</kbd> twice quickly to record the screen your pointer is on, with your voice. The first time you record, macOS asks for microphone access.

If you have more than one display, the recording follows your pointer. Move to another display and the video switches to it.

Press the shortcut once while recording to pause, and once more to keep going. If someone starts talking in the room, pause, handle it, and pick up right where you left off. The mic really turns off during a pause, and the finished video has no gap. Press the shortcut twice to stop, or click the timer in the menu bar.

The video lands on your clipboard as a file. Paste it straight into a message or an AI agent that can watch the frames and hear what you said.

jshot has its own screen recorder, so files stay small and text stays sharp. A minute of typing or talking takes about 0.5 MB, reading and scrolling takes 2 to 3.5 MB, and nonstop scrolling through code takes about 9 MB. Files are 5 to 108 times smaller than macOS's own recorder, which takes 400 MB for that same scrolling. jshot records every pixel of the display up to 4096 wide, and one pixel per point on 5K and 6K displays. Voice volume levels itself automatically, and jshot warns you right away if the mic is silent, like on a MacBook with the lid closed.

A small bar shows recording status and mic input without appearing in the video. In Settings, you can turn off **Record microphone** or set the bar to fade out after two seconds when the draw button is off.

Turn on **Show draw button in recording bar** in Settings to draw on screen in red, right in the video. Click the button for arrow, circle, box, and pen tools, and drag the bar aside anytime. Hold <kbd>Shift</kbd> for straight lines, round circles, or squares. Press <kbd>⌘</kbd><kbd>Z</kbd> to undo, or <kbd>Esc</kbd> to stop and clear. Clicks draw, while your keyboard still reaches your app.

jshot saves recordings to `Movies/jshot` and moves them to the Trash after 7 days so they don't pile up. Rename or move a video to keep it, or turn this off in Settings.

## Light and private

jshot is native Rust and AppKit, with no web view and no background helpers. The download is 1.3 MB. It uses about 12 MB of memory when idle and about 30 MB while recording.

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
