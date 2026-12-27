# Working on jshot

For every agent and every person who changes this app. Read this first.

jshot is a screenshot and screen recording tool for macOS that is light, fast and
simple. That is the whole point of it. A feature that makes it heavier or slower is
not finished, however good it is.

## Principles

1. **Speed is the first feature.** Nothing may delay the shortcut. A snip never
   waits: not for the second press of a double press, not for a file, not for the
   network. Slow work runs on another thread, after the user has what they wanted.
2. **Light, always.** jshot sits in the menu bar all day. When idle it does nothing:
   no polling and no caches, and one timer that looks for updates and clears old
   videos every six hours. What a snip or a recording needs is freed when it is over.
3. **Simple.** One shortcut: press for a snip, press twice for a video. While
   it records, press to pause and to go on, press twice to stop. The result is copied
   at once. Nobody should need Settings.
4. **Few settings.** The default is what most people want. Add a switch only if
   people truly differ, and never to avoid a decision.
5. **The clipboard gets the thing itself.** A snip is a picture, a video is a file.
   No text next to it.
6. **Say what went wrong.** If something does not work, such as a silent microphone,
   the user learns it now and not when they paste.
7. **Hands off other files.** jshot removes only what it made itself: videos in
   `Movies/jshot` that still have the exact name it gave them. They go to the Trash
   and are never deleted for good.
8. **Private.** No account, no telemetry, no cloud. The only network request looks
   for updates on GitHub.

## Limits

These were measured on an Apple silicon MacBook, the videos without a voice, which
adds 0.25 MB a minute. Stay under them. If a change comes
close, find out why before you go on.

| What | Limit | Measured |
| --- | --- | --- |
| Shortcut to overlay | 100 ms, 150 ms for the first one | 45 to 100 ms, 120 to 145 ms |
| Mouse up to clipboard, area | 50 ms | 15 to 30 ms |
| Second press to recording | 250 ms | 100 to 200 ms |
| End of a pause to recording again | 150 ms | 20 to 70 ms |
| Last press to video on the clipboard | 100 ms | 20 to 40 ms |
| Memory, idle | 15 MB | 11 MB |
| Memory, recording | 35 MB | 20 to 29 MB |
| Processor, idle | 0.1 % | under 0.1 % |
| Processor, recording | 10 % of one core | 4 to 7 % |
| Video of a still screen, 1 minute | 0.5 MB | 0.3 MB |
| Video of scrolling code, 1 minute | 12 MB | 8.5 MB |
| `jshot.app` for both kinds of Mac | 3 MB | 2 MB |

## Before you say it is done

- Run the checks in [CONTRIBUTING.md](CONTRIBUTING.md).
- Use the real app on a real Mac. Passing tests do not show that it is fast.
- Measure before and after, and write both numbers in the pull request:
  - time: start jshot with `JSHOT_TRACE=1`
  - memory: `footprint $(pgrep -x jshot)`
  - processor: `ps -o time= -p $(pgrep -x jshot)` twice, a few seconds apart
- For the recorder, try a still screen **and** a moving one, and look at the video. A
  still screen shows waste. A moving one shows lost frames.
- Do not poll jshot through Accessibility while you measure. Answering costs it more
  than recording does.

## Things that are the way they are for a reason

- **Dependencies.** Each one costs size, memory and trust. Prefer the frameworks of
  macOS or a few lines of our own.
- **Recorder settings** (`sys/record/encoder.rs`, `screen.rs`) were chosen by
  measuring file size and how well text recognition reads the video. Measure again
  before you change one.
- **Unchanged frames** are skipped by comparing pixels. While the recording bar is
  left out of the video, macOS sends 30 frames a second even if nothing changes,
  and its list of changed areas is not complete.
- **A pause stops the clock, not the recorder.** Frames and sound keep the time of the
  Mac, and `Film` turns it into the time of the video. So picture and voice stay in
  step however often you pause. The microphone is closed, not muted: people pause
  because of what is said in the room.
- **H.264, not HEVC.** HEVC is a third smaller but does not play everywhere.
- **The signing certificate and the bundle ID** must never change. Installed copies
  would refuse updates and lose their permissions.
- **Logic goes into `crates/core`**, with tests. It has no macOS code. `crates/app`
  stays thin.

## This repository is public

Commits, pull requests, logs and pictures must not contain names, email addresses,
machine names, home folders, keys or somebody's real screen.
