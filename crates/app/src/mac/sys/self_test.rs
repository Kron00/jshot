//! `jshot --self-test <folder>` runs the system layer without any UI and writes
//! what it captured, so a script or a person can check the results.

use super::{capture, permissions, record, render};
use jshot_core::Bitmap;
use jshot_core::color::rgb;
use jshot_core::document::{Document, Shape, Style};
use jshot_core::geometry::{pt, rect};
use objc2::MainThreadMarker;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub fn run(dir: Option<&String>) -> i32 {
    match dir.ok_or("usage: jshot --self-test <folder>".to_string()).and_then(|d| test(Path::new(d))) {
        Ok(()) => println!("self-test passed"),
        Err(e) => {
            println!("self-test FAILED: {e}");
            return 1;
        }
    }
    0
}

fn test(dir: &Path) -> Result<(), String> {
    let fail = |e: capture::Error| format!("{e:?}");
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let save = |name: &str, b: &Bitmap| -> Result<(), String> {
        let t = Instant::now();
        let png = b.to_png().map_err(|e| e.to_string())?;
        println!("{name}: {b:?}, {} KB, encoded in {:?}", png.len() / 1024, t.elapsed());
        std::fs::write(dir.join(name), png).map_err(|e| e.to_string())
    };
    if !permissions::can_capture() {
        permissions::request_capture();
        // macOS drops the request if the app that made it is gone.
        std::thread::sleep(std::time::Duration::from_secs(5));
        return Err("allow Screen Recording for jshot, then run this again".into());
    }
    let screens = super::screens(MainThreadMarker::new().unwrap());
    println!("{screens:?}");
    for _ in 0..3 {
        let t = Instant::now();
        capture::freeze(&screens).map_err(fail)?;
        println!("freeze: {:?}", t.elapsed());
    }
    let frozen = capture::freeze(&screens).map_err(fail)?;
    let (frame, s) = (&frozen.frames[0], frozen.frames[0].screen.scale);

    let full = Arc::new(frame.bitmap());
    save("screen.png", &full)?;
    let o = frame.screen.frame;
    let part = frame.crop(&rect(o.x + 100.0, o.y + 100.0, 300.0, 200.0)).ok_or("crop failed")?;
    if part != full.crop(full.clip(&rect(100.0, 100.0, 300.0, 200.0).scaled(s)).unwrap()) {
        return Err("an area differs from the same part of the full screen".into());
    }
    save("area.png", &part)?;
    let w = frozen.windows.iter().find(|w| w.frame.w > 300.0).ok_or("no window to capture")?;
    let t = Instant::now();
    let shot = capture::window(&frozen.content, w.id).map_err(fail)?;
    println!("window: {:?}", t.elapsed());
    save("window.png", &shot)?;
    if (shot.width() as f64 - w.frame.w * s).abs() > 2.0 {
        return Err(format!("window is {shot:?}, expected {:?}", w.frame));
    }
    save("edited.png", &edited(&full))?;

    let file = dir.join("screen.mp4");
    let _ = std::fs::remove_file(&file);
    let t = Instant::now();
    // Without a voice: asking for the microphone is up to the app.
    let r = record::start((&screens[0], 0), &file, false, || println!("the recording ended early")).map_err(fail)?;
    println!("recording after {:?}", t.elapsed());
    std::thread::sleep(std::time::Duration::from_secs(3));
    // With a second display, the last second or so of the video shows that one.
    let mut length = 3.0;
    if let Some(other) = screens.get(1) {
        let t = Instant::now();
        r.camera().turn_to(other).map_err(fail)?;
        println!("on another screen after {:?}", t.elapsed());
        std::thread::sleep(std::time::Duration::from_secs(1));
        length += t.elapsed().as_secs_f64();
    }
    let t = Instant::now();
    let v = r.stop().map_err(fail)?;
    println!("screen.mp4: {:.1} s, {} KB, stopped in {:?}", v.seconds, v.bytes / 1000, t.elapsed());
    if (v.seconds - length).abs() > 0.5 { Err("the recording has the wrong length".into()) } else { Ok(()) }
}

/// One of everything the editor can draw, on a real screenshot.
fn edited(full: &Arc<Bitmap>) -> Bitmap {
    let s = full.scale;
    let mut d = Document::new(full.clone());
    let p = |x: f64, y: f64| pt(x * s, y * s);
    let r = |x: f64, y: f64, w: f64, h: f64| rect(x, y, w, h).scaled(s);
    let red = Style::default();
    d.set_crop(r(50.0, 50.0, 700.0, 450.0));
    d.add(Shape::Arrow { from: p(80.0, 80.0), to: p(300.0, 160.0) }, red);
    d.add(Shape::Box(r(330.0, 80.0, 160.0, 90.0)), red);
    d.add(Shape::Pen((0..40).map(|i| p(80.0 + i as f64 * 5.0, 260.0 + (i as f64 / 4.0).sin() * 20.0)).collect()), red);
    d.add(Shape::Highlighter(vec![p(330.0, 260.0), p(600.0, 260.0)]), Style { color: rgb(0xffd60a), ..red });
    let text = "Hello from jshot\nsecond line";
    let size = render::measure_text(text, d.font_size(&red));
    d.add(Shape::Text { at: p(330.0, 310.0), text: text.into(), size }, red);
    d.add(Shape::Pixelate(r(80.0, 380.0, 220.0, 90.0)), red);
    render::export(&d)
}
