mod app;
mod install;
mod record;
mod sys;
mod ui;
mod updates;

use objc2::MainThreadMarker;

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--self-test") => std::process::exit(sys::self_test::run(args.get(1))),
        Some("--update") => std::process::exit(updates::run_once()),
        Some("--version") => println!("jshot {}", env!("CARGO_PKG_VERSION")),
        _ => app::run(MainThreadMarker::new().expect("main thread")),
    }
}
