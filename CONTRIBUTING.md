# Contributing

jshot stays small and fast on purpose. Before working on a new feature, open an issue to check whether it fits.

## Build

You need macOS 14 or later, Xcode Command Line Tools, and [Rust](https://rustup.rs).

```sh
scripts/signing-identity.sh   # once: creates a local signing certificate
scripts/bundle.sh             # builds dist/jshot.app
open dist/jshot.app
```

macOS ties Screen Recording permission to an app's signature. The first script creates a local certificate so your permission survives rebuilds. To run a dev build alongside an installed copy of jshot, build with `BUNDLE_ID=dev.jshot.test`.

## Code layout

| Path | What it handles |
| --- | --- |
| `crates/core` | Pure Rust logic: selection, markup, on-screen drawing, undo, pixels, H.264 video encoder, MP4 writing, voice leveling, and update checks. Builds and tests on any OS. |
| `crates/app/src/mac/sys` | Thin macOS wrappers: capture, shortcuts, clipboard, and permissions. |
| `crates/app/src/mac/sys/record` | Screen recorder: display stream, video chip for films, and microphone capture. |
| `crates/app/src/mac/ui` | Windows, overlays, on-screen drawing, menu bar, and controls. |
| `crates/app/src/mac/app.rs`, `record.rs` | End-to-end screenshot and recording flows. |

## Checks

```sh
cargo fmt --check
cargo clippy --release
cargo test
dist/jshot.app/Contents/MacOS/jshot --self-test /tmp/jshot   # runs a real capture
```

The encoder tests play their videos in ffmpeg and are skipped without it. Run with `JSHOT_TRACE=1` to print step timings. Read [AGENTS.md](AGENTS.md) for the design principles and performance limits for speed, memory, and size.

## Releases

Bump `version` in `Cargo.toml` and merge to `main`. GitHub Actions builds, signs, and publishes the release, and installed copies update themselves.
