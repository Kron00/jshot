//! jshot: a small, fast screenshot tool for macOS.

#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("jshot runs on macOS. The logic in jshot-core builds and tests anywhere.");
    std::process::exit(1);
}
