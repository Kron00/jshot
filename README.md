<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/wordmark-dark.svg">
    <img src="assets/wordmark-light.svg" width="300" alt="jshot">
  </picture>
</h1>

<p align="center">
  A small, fast screenshot tool for macOS.<br>
  Press a shortcut, select, and it is on your clipboard.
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

## Install

jshot needs macOS 14 or later, on Apple silicon or Intel.

1. Download `jshot.zip` from the [latest release](https://github.com/Kron00/jshot/releases/latest)
   and open it.
2. Open jshot and click **Move to Applications**. It replaces an older copy there.
3. Click **Allow…**, and turn on jshot under Screen Recording.

jshot is not notarized by Apple yet, so macOS blocks the first launch. To allow it,
go to System Settings → Privacy & Security and click **Open Anyway**.

After that jshot keeps itself up to date.

## Light and private

- jshot is native Rust and AppKit: no web view, no background helpers. It
  is a 1 MB download and sits idle at about 12 MB of memory, or about 30 MB
  once you have used the editor.
- Captures go to your clipboard and nowhere else. The only thing jshot sends over
  the network is a check for updates, and you can turn that off.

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
