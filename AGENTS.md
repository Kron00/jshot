# Working on jshot

For every agent and person changing this app. Read this first.

jshot is a light, fast, simple screenshot and screen recording app for macOS. That's the whole point of it. A feature that makes it heavier or slower isn't finished, no matter how good it is.

## Principles

1. **Speed comes first.** Nothing may delay the shortcut. A screenshot never waits: not for the second press of a double press, not for disk, not for the network. Run slow work on another thread after the user gets their result.
2. **Stay light.** jshot sits in the menu bar all day. When idle it does nothing: no polling, no caches, and one timer every six hours to check for updates and clear old videos. Free whatever a screenshot or recording needs as soon as it finishes.
3. **Keep it simple.** One shortcut: press once for a screenshot, press twice for a video. While recording, press once to pause or resume, and press twice to stop. The result copies immediately. Nobody should need Settings.
4. **Few settings.** Pick the default most people want. Add a switch only when people genuinely differ, never to avoid a decision.
5. **Copy only the result.** A screenshot puts an image on the clipboard; a video puts a file on the clipboard. Never add text next to it.
6. **Surface failures right away.** When something breaks, like a silent microphone, tell the user now instead of letting them find out when they paste.
7. **Hands off other files.** jshot removes only what it created: videos in `Movies/jshot` that still have the exact filename it gave them. Move them to the Trash; never delete permanently.
8. **Stay private.** No account, no telemetry, no cloud. The only network request checks GitHub for updates.

## Limits

Measured on an Apple silicon MacBook without voice, which adds 0.25 MB a minute. Stay under these limits. If a change comes close, find out why before moving on.

| What | Limit | Measured |
| --- | --- | --- |
| Shortcut to overlay | 100 ms, 150 ms for the first one | 45 to 100 ms, 120 to 145 ms |
| Mouse up to clipboard, area | 50 ms | 15 to 30 ms |
| Second press to recording | 250 ms | 90 to 160 ms |
| Resume from pause to recording | 150 ms | 20 to 70 ms |
| Last press to video on clipboard | 100 ms | 20 to 60 ms |
| Idle memory | 15 MB | 11 MB |
| Recording memory | 35 MB | 22 to 26 MB |
| Idle CPU | 0.1 % | under 0.1 % |
| Recording CPU | 15 % of one core, 50 % while the whole screen scrolls | 4 to 14 % still to typing, 23 to 46 % scrolling or film |
| 1-minute still-screen video | 0.5 MB | 0.04 MB |
| 1-minute scrolling-code video | 12 MB | 2.1 MB reading, 9 MB nonstop |
| `jshot.app` for Apple silicon and Intel | 3 MB | 2.5 MB |

## Before you call it done

- Run the checks in [CONTRIBUTING.md](CONTRIBUTING.md).
- Test the real app on a real Mac. Passing tests don't prove it feels fast.
- Measure before and after, and include both sets of numbers in the pull request:
  - time: run jshot with `JSHOT_TRACE=1`
  - memory: `footprint $(pgrep -x jshot)`
  - CPU: run `ps -o time= -p $(pgrep -x jshot)` twice, a few seconds apart
- For recorder changes, test both a still screen **and** a moving one, then watch the video. A still screen exposes wasted size; a moving screen exposes dropped frames.
- Don't poll jshot through Accessibility while measuring. Answering Accessibility queries costs more than recording.

## Why things are built this way

- Keep dependencies minimal. Each one adds size, memory, and risk. Prefer macOS frameworks or a small amount of our own code.
- The encoder settings in `crates/core/src/h264/mod.rs` (`sharp`, `rough`, `photo`) and, for films, `sys/record/chip.rs` come from measuring file size and text recognition. Measure again before changing any of them.
- Recordings keep the display's own pixels (up to 4096 wide) because the screen encoder copies only what moved by whole pixels. Scaling down breaks whole-pixel motion and makes files both larger and blurrier.
- macOS mixes shades in real apps (not in static pictures of apps), so pixels of one plain color differ by one level and shift as a page scrolls; a one-level difference therefore counts as the same. Test encoder changes with real apps, not only with pictures, because pictures alone missed this and made files 8 times larger.
- Blocks of one single color are written nearly exactly. Next to each other, even small errors show up as visible patches.
- A standalone keyframe comes every 300 frames. Fewer keyframes would save a little space, but jumping around in the video would take longer.
- What a player shows must match what the encoder expects bit for bit, or errors stay and spread across frames. That is why the encoder tests play their output in ffmpeg and check every frame.
- Only films go to the Mac's video chip. For everything else, the chip produces larger files and blurrier text.
- Pixel comparison skips unchanged frames. When jshot excludes the recording bar from the video, macOS sends 30 frames a second even when nothing changes, and its list of changed areas is incomplete.
- Pausing stops the video clock, not the capture stream. Frames and audio keep macOS timestamps, and `Film` maps them into video time so picture and voice stay in sync across pauses. Pausing closes the microphone instead of muting it because people pause when someone talks in the room.
- A video keeps the size of the display it started on, because many players can't handle a size that changes. Other displays are scaled to fit, with black at the edges.
- To follow the pointer to another display, the recorder opens a second stream and closes the first once the new one delivers a frame. Changing a running stream takes two separate calls, and frames that arrive between them may be wrong. The recorder keeps the bar's window from the start, because macOS doesn't list it while it's hidden.
- Drawings are plain layers on a clear window over the recorded screen. macOS films it like any other window, so the recorder doesn't know about them. The window stays below the menu bar, where a click on the clock must still stop the recording. It never takes the keyboard, because web pages close their menus when they lose it.
- The crosshair for drawing needs `SetsCursorInBackground`, a private window server switch, because macOS ignores cursor changes from an app that isn't in front. jshot looks it up at run time; without it the pointer stays an arrow.
- Use H.264 instead of HEVC. HEVC files are a third smaller, but they don't play everywhere.
- Never change the signing certificate or bundle ID. Installed copies would refuse updates and lose their permissions.
- Keep logic in `crates/core` with tests. It has no macOS code, and `crates/app` stays thin.

## This repository is public

Commits, pull requests, logs, and screenshots must never contain personal names, email addresses, machine names, home folders, keys, or someone's real screen.
