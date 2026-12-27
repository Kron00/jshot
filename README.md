<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/wordmark-dark.svg">
    <img src="assets/wordmark-light.svg" width="300" alt="jshot">
  </picture>
</h1>

<p align="center">
  A small, fast screenshot and screen recording tool for macOS.<br>
  Press a shortcut, and it is on your clipboard.
</p>

## Why I built it

AI agents now let people build their own apps, and most apps don't seem to be
keeping up with the times. So I wanted to build something light, simple, fast,
and customizable by anyone.

That last part is meant literally. jshot is small and MIT licensed: fork it, point
your agent at the code, and make it yours.

## Use it

Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>2</kbd>, then:

| Do this | To capture |
| --- | --- |
| Drag | an area |
| Click | the window under the pointer |
| Press <kbd>Return</kbd> | the whole screen |

Then paste. That is all there is to it.

While dragging, hold <kbd>Shift</kbd> for a square, <kbd>Option</kbd> to grow from
the centre, or <kbd>Space</kbd> to move the area. <kbd>Esc</kbd> cancels.

Choose your own shortcut in Settings. You can also turn on **Show Edit after a
snip** there: a small popup then offers an editor with arrows, boxes, pen,
highlighter, text, pixelate and crop. The popup leaves after a few seconds, or
as soon as you click somewhere else.

You can hide the menu bar icon there too. Open jshot again to get Settings back.

<p align="center">
  <img src="assets/editor.png" width="590" alt="The jshot editor with a box, an arrow and a label drawn on a chart">
</p>

## Record the screen

Press the shortcut **twice** to record the screen you are on, with your voice.
Press it **twice** again to stop. The video is on your clipboard, ready to paste into
a chat, a ticket or an AI agent.

Somebody comes in? Press it **once** to pause, and once more to go on. In a pause the
microphone is off and nothing is recorded. The video has no gap.

This is made for showing a problem instead of describing it:

- **Small files.** jshot has its own recorder, made for screens. A minute takes
  about 0.5 MB while you type or talk, and about 9 MB while you scroll through code
  without a break. For the same scrolling, the recorder built into macOS takes 280 MB.
- **Sharp text.** Up to 2560 pixels wide, and more on larger displays. The quality
  is set where text recognition still reads the smallest code.
- **A clear voice.** The level sets itself, whether you whisper or shout. If the
  microphone gives no sound, as on a MacBook with the lid closed, jshot tells you.

A small bar shows that jshot is recording and that it hears you. It is not in the
video. In Settings you can turn your voice off, or let the bar fade out after two
seconds.

Videos are kept in `Movies/jshot` for 7 days and then go to the Trash, so that they
never fill your disk. To keep one, rename it or move it. To keep all of them, turn
this off in Settings.

## Install

jshot needs macOS 14 or later, on Apple silicon or Intel.

1. Download `jshot.zip` from the [latest release](https://github.com/Kron00/jshot/releases/latest)
   and open it.
2. Open jshot and click **Move to Applications**. It replaces an older copy there.
3. Click **Allow…**, and turn on jshot under Screen Recording.

jshot is not notarized by Apple yet, so macOS blocks the first launch. To allow it,
go to System Settings → Privacy & Security and click **Open Anyway**.

After that jshot keeps itself up to date. The first time you record, macOS asks
whether jshot may use the microphone.

## Light and private

- jshot is native Rust and AppKit: no web view, no background helpers. It
  is a 1 MB download and sits idle at about 12 MB of memory, or about 30 MB
  while it records or once you have used the editor.
- Screenshots go to your clipboard and nowhere else. Videos also go to your Movies
  folder. The only thing jshot sends over the network is a check for updates, and
  you can turn that off.

## Build it yourself

```sh
git clone https://github.com/Kron00/jshot.git && cd jshot
scripts/signing-identity.sh
scripts/bundle.sh
open dist/jshot.app
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for how the code is laid out.

## License

[MIT](LICENSE)
