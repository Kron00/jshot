# Contributing

jshot stays small on purpose: press a shortcut, select, and it is on the
clipboard. Before building a feature, open an issue to see if it fits.

## Build

You need macOS 14 or later, Xcode's command line tools, and
[Rust](https://rustup.rs).

```sh
scripts/signing-identity.sh   # once: makes a local signing certificate
scripts/bundle.sh             # builds dist/jshot.app
open dist/jshot.app
```

macOS ties the Screen Recording permission to an app's signature. The first
script makes a certificate for your Mac, so the permission survives rebuilds.
To test next to an installed jshot, build with `BUNDLE_ID=dev.jshot.test`.

## Layout

| Path | What is in it |
| --- | --- |
| `crates/core` | The rules: selecting, annotating, undo, pixels, video files, voice level, updates. No macOS code, so it builds and tests anywhere. |
| `crates/app/src/mac/sys` | Thin wrappers around macOS: capture, shortcuts, clipboard, permissions. |
| `crates/app/src/mac/sys/record` | The screen recorder: frames, video encoder, microphone. |
| `crates/app/src/mac/ui` | Everything on screen. |
| `crates/app/src/mac/app.rs`, `record.rs` | The flow from shortcut to clipboard. |

## Check

```sh
cargo fmt --check
cargo clippy --release
cargo test
dist/jshot.app/Contents/MacOS/jshot --self-test /tmp/jshot   # captures for real
```

`JSHOT_TRACE=1` prints how long each step takes. Please keep idle memory under
15 MB, memory while recording under 35 MB, and the time from shortcut to overlay
under 100 ms.

## Release

Raise `version` in `Cargo.toml` and merge to `main`. GitHub Actions builds, signs
and publishes the release, and running copies of jshot update themselves.
