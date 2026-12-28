use super::*;
use std::io::Write;
use std::process::{Command, Stdio};

const SIZE: (usize, usize) = (650, 414);

/// A screen in the way macOS hands it over: brightness, then pairs of colours.
#[derive(Clone, PartialEq)]
struct Screen {
    pixels: Vec<u8>,
    size: (usize, usize),
}

/// The same noise each time.
fn noise(n: usize) -> usize {
    let n = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((n ^ n >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40) as usize
}

impl Screen {
    fn new(size: (usize, usize), look: impl Fn(usize, usize) -> [u8; 3]) -> Screen {
        let (w, h) = size;
        let mut pixels = vec![0; w * h * 3 / 2];
        let (y, c) = pixels.split_at_mut(w * h);
        y.iter_mut().enumerate().for_each(|(i, p)| *p = look(i % w, i / w)[0]);
        for (i, pair) in c.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            pair.copy_from_slice(&look(i % (w / 2) * 2, i / (w / 2) * 2)[1..]);
        }
        Screen { pixels, size }
    }

    /// An editor: a bar on top that stays, and coloured code that scrolled this far.
    fn page(scrolled: usize) -> Screen {
        Screen::new(SIZE, |x, y| if y < 38 { Screen::code(x, y + 9000) } else { Screen::code(x, y + scrolled) })
    }

    /// Something like letters, 12 by 20 pixels, with soft edges.
    fn code(x: usize, y: usize) -> [u8; 3] {
        let (column, line) = (x / 12, y / 30);
        let (u, v) = (x % 12 / 2, y % 30 / 3);
        let letter = noise(line * 1000 + column);
        if column >= 8 + noise(line) % 40 || letter.is_multiple_of(6) || v >= 7 || u == 5 {
            return [30, 131, 126];
        }
        let on = noise(letter * 64 + v * 8 + u) % 5;
        let colour = [[215, 128, 128], [150, 90, 190], [160, 170, 90]][noise(line * 1000 + column / 6) % 3];
        match on {
            0 | 1 => colour,
            2 => [colour[0].midpoint(30), colour[1].midpoint(131), colour[2].midpoint(126)],
            _ => [30, 131, 126],
        }
    }

    /// With a pointer on top.
    fn with_pointer(&self, at: (usize, usize)) -> Screen {
        let under = self.clone();
        let (w, h) = self.size;
        Screen::new(self.size, |x, y| {
            let c = w * h + y / 2 * w + x / 2 * 2;
            let (u, v) = (x.wrapping_sub(at.0), y.wrapping_sub(at.1));
            match (u < 14 && v < 24 && u <= v, u == 0 || u == v) {
                (true, true) => [235, 128, 128],
                (true, false) => [16, 128, 128],
                _ => [under.pixels[y * w + x], under.pixels[c], under.pixels[c + 1]],
            }
        })
    }

    /// With two red circles drawn on top.
    fn with_drawing(&self) -> Screen {
        let under = self.clone();
        let (w, h) = self.size;
        let ring = |x: usize, y: usize, r: f32| {
            let (u, v) = (x as f32 - 420.0, y as f32 - 220.0);
            ((u * u + v * v).sqrt() - r).abs() < 3.0
        };
        Screen::new(self.size, |x, y| {
            let c = w * h + y / 2 * w + x / 2 * 2;
            if ring(x, y, 150.0) || ring(x, y, 70.0) {
                [90, 100, 225]
            } else {
                [under.pixels[y * w + x], under.pixels[c], under.pixels[c + 1]]
            }
        })
    }

    /// With a film in the middle.
    fn with_film(&self, n: usize) -> Screen {
        let under = self.clone();
        let (w, h) = self.size;
        Screen::new(self.size, |x, y| {
            let c = w * h + y / 2 * w + x / 2 * 2;
            if (200..500).contains(&x) && (100..300).contains(&y) {
                let wave = ((x * 3 + n * 17) as f32 / 40.0).sin() + ((y * 2 + n * 29) as f32 / 30.0).cos();
                [(120.0 + wave * 45.0) as u8 + (noise(y * w + x + n * 7919) % 6) as u8, 120 + (n % 9) as u8, 140]
            } else {
                [under.pixels[y * w + x], under.pixels[c], under.pixels[c + 1]]
            }
        })
    }

    /// The way macOS shows shades in between two: some pixels are one level brighter, and
    /// which ones depends on the place on screen.
    fn mixed(&self) -> Screen {
        let brighter = |(i, p): (usize, &u8)| p + u8::from(noise(i).is_multiple_of(7));
        Screen { pixels: self.pixels.iter().enumerate().map(brighter).collect(), size: self.size }
    }

    fn picture(&self) -> Picture<'_> {
        let (y, c) = self.pixels.split_at(self.size.0 * self.size.1);
        Picture { y, y_row: self.size.0, c, c_row: self.size.0 }
    }

    fn change(&self, before: &Screen) -> Option<Change> {
        (0..TURNS).find_map(|turn| Change::between(&self.picture(), &before.picture(), self.size, turn))
    }

    /// The largest difference in brightness.
    fn differs(&self, other: &Screen) -> u8 {
        let n = self.size.0 * self.size.1;
        self.pixels[..n].iter().zip(&other.pixels[..n]).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }
}

/// Encodes screens like the app, and keeps the frames and what a player should show.
struct Film {
    encoder: Encoder,
    last: Option<Screen>,
    stream: Vec<u8>,
    shown: Vec<Screen>,
    /// The size of each frame.
    bytes: Vec<usize>,
}

impl Film {
    fn new() -> Film {
        Film { encoder: Encoder::new(SIZE), last: None, stream: Vec::new(), shown: Vec::new(), bytes: Vec::new() }
    }

    fn add(&mut self, now: Screen) -> usize {
        let bytes = match &self.last {
            None => self.encoder.key(&now.picture()),
            Some(before) => match now.change(before) {
                Some(c) => self.encoder.change(&now.picture(), &before.picture(), &c, true),
                None => self.encoder.sharpen(&now.picture()),
            },
        };
        self.last = Some(now);
        self.keep(bytes)
    }

    fn keep(&mut self, bytes: Vec<u8>) -> usize {
        self.stream.extend(units(&bytes));
        self.bytes.push(bytes.len());
        let (y, c, row) = self.encoder.shown();
        let mut pixels = Vec::new();
        y.chunks(row).take(SIZE.1).for_each(|r| pixels.extend(&r[..SIZE.0]));
        c.chunks(row).take(SIZE.1 / 2).for_each(|r| pixels.extend(&r[..SIZE.0]));
        self.shown.push(Screen { pixels, size: SIZE });
        bytes.len()
    }

    fn latest(&self) -> &Screen {
        self.shown.last().unwrap()
    }

    /// Whether a player shows every frame exactly as the encoder thinks it does. If not,
    /// what is wrong stays on screen and spreads.
    fn check(&self) {
        let Some(played) = play(&self.encoder.config(), &self.stream) else { return };
        assert_eq!(played.len(), self.shown.len() * SIZE.0 * SIZE.1 * 3 / 2, "the number of frames");
        for (i, (played, shown)) in played.chunks(SIZE.0 * SIZE.1 * 3 / 2).zip(&self.shown).enumerate() {
            assert!(played == shown.pixels, "frame {i} looks different in a player");
        }
    }
}

/// Frames in a file say how long their parts are. In a bare stream, each starts with a mark.
fn units(mut frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some((n, rest)) = frame.split_first_chunk() {
        let (unit, rest) = rest.split_at(u32::from_be_bytes(*n) as usize);
        out.extend([0, 0, 0, 1]);
        out.extend(unit);
        frame = rest;
    }
    out
}

/// What comes before the first frame.
fn heads(config: &[u8]) -> Vec<u8> {
    let (mut out, mut at) = (Vec::new(), 5);
    for mask in [31, 255] {
        let count = config[at] & mask;
        at += 1;
        for _ in 0..count {
            let n = usize::from(u16::from_be_bytes([config[at], config[at + 1]]));
            out.extend([0, 0, 0, 1]);
            out.extend(&config[at + 2..at + 2 + n]);
            at += 2 + n;
        }
    }
    out
}

/// What a player makes of a stream: all its frames, one after the other. Nothing without
/// ffmpeg, which is only a must on the build server.
fn play(config: &[u8], stream: &[u8]) -> Option<Vec<u8>> {
    let args = "-v error -xerror -f h264 -i - -fps_mode passthrough -f rawvideo -pix_fmt nv12 -".split(' ');
    let player = Command::new("ffmpeg").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
    let mut player = match player {
        Ok(p) => p,
        Err(e) if std::env::var_os("CI").is_some_and(|_| cfg!(target_os = "linux")) => panic!("ffmpeg: {e}"),
        Err(_) => {
            eprintln!("skipped, there is no ffmpeg");
            return None;
        }
    };
    let mut input = player.stdin.take().unwrap();
    let all = [heads(config), stream.to_vec()].concat();
    let feed = std::thread::spawn(move || input.write_all(&all));
    let out = player.wait_with_output().unwrap();
    feed.join().unwrap().unwrap();
    assert!(out.status.success(), "the player gave up");
    Some(out.stdout)
}

#[test]
fn players_show_what_the_encoder_thinks() {
    let mut film = Film::new();
    let page = Screen::page(0);
    film.add(page.clone());
    // A pointer, over a calm screen that then has to come back.
    for i in 0..12 {
        film.add(page.with_pointer((40 + i * 31, 60 + i * 23)));
    }
    film.add(page.clone());
    film.add(page);
    // Down, up, by odd steps, far, and to a page with nothing in common.
    let mut at = 0;
    for step in [3, 8, 31, 64, 120, 37, 1, 1, 1, -5, -40, -90, 7, 5000] {
        at += step;
        film.add(Screen::page(at as usize));
    }
    // Many small odd steps, until the colours need help.
    for i in 1..60 {
        film.add(Screen::page(at as usize + i));
    }
    let rest = film.last.clone().unwrap();
    film.add(rest.clone());
    // To the side.
    let (w, h) = SIZE;
    film.add(Screen::new(SIZE, |x, y| {
        let (x, c) = ((x + 22).min(w - 1), w * h + y / 2 * w);
        [rest.pixels[y * w + x], rest.pixels[c + x / 2 * 2], rest.pixels[c + x / 2 * 2 + 1]]
    }));
    for i in 0..8 {
        film.add(rest.with_film(i));
    }
    film.add(rest.clone());
    film.add(rest);
    // On its own again.
    let bytes = film.encoder.key(&Screen::page(77).picture());
    film.keep(bytes);

    film.check();
}

#[test]
fn right_after_a_frame_that_stands_alone_there_is_one_to_copy_from() {
    // Code scrolls in a small pane whose edges cut through blocks. Around it, nothing moves.
    let screen = |scrolled: usize| {
        Screen::new(SIZE, |x, y| match (x, y) {
            (100..212, 100..228) => Screen::code(x - 100, y + scrolled),
            _ => {
                let tint = |k: usize| noise((y / 8 * 90 + x / 8) * 2 + k) as u8;
                [60 + ((x + y) / 7) as u8, tint(0), tint(1)]
            }
        })
    };
    let mut film = Film::new();
    for i in 0..4 {
        film.add(screen(i * 16));
    }
    film.check();
}

#[test]
fn players_show_whatever_happens() {
    let mut film = Film::new();
    let mut screen = Screen::page(0);
    let (w, h) = SIZE;
    for i in 0..120 {
        let any = |k: usize, n: usize| noise(i * 16 + k) % n;
        let (x0, y0) = (any(0, w / 2), any(1, h / 2));
        let (x1, y1) = (x0 + 1 + any(2, w - x0), y0 + 1 + any(3, h - y0));
        let step = 1 + any(4, 40);
        let colours_stay = any(8, 2) == 0;
        let old = screen.clone();
        let look = |x: usize, y: usize| {
            let c = w * h + y / 2 * w + x / 2 * 2;
            [old.pixels[y * w + x], old.pixels[c], old.pixels[c + 1]]
        };
        let inside = |x: usize, y: usize| (x0..x1).contains(&x) && (y0..y1).contains(&y);
        let noisy = |x: usize, y: usize, k: usize| noise((i * h + y) * w * 3 + x * 3 + k) as u8;
        screen = match any(5, 7) {
            0 if colours_stay => Screen::page(any(6, 5000)),
            // A slope, where smoothing has the most to do.
            0 => Screen::new(SIZE, |x, y| [((x * step / 8 + y) % 256) as u8, look(x, y)[1], look(x, y)[2]]),
            1 => old.with_pointer((x0, y0)),
            2 => Screen::new(SIZE, |x, y| look(x, y).map(|v| 255 - v)),
            3 => Screen::new(SIZE, |x, y| if inside(x, y) { [0, 1, 2].map(|k| noisy(x, y, k)) } else { look(x, y) }),
            // A little grain, a pane that scrolls, and a rest.
            4 => Screen::new(SIZE, |x, y| look(x, y).map(|v| v.saturating_add(noisy(x, y, 0) % 6))),
            5 => Screen::new(SIZE, |x, y| {
                let ([_, u, v], [p, r, s]) =
                    (look(x, y), look(x, if inside(x, y) { (y + step).min(h - 1) } else { y }));
                if colours_stay { [p, u, v] } else { [p, r, s] }
            }),
            _ => old.clone(),
        };
        if any(7, 3) == 0 {
            let bytes = film.encoder.key(&screen.picture());
            film.last = Some(screen.clone());
            film.keep(bytes);
        } else {
            film.add(screen.clone());
        }
    }
    film.check();
}

#[test]
fn a_calm_screen_is_sharp_and_nothing_stays_behind() {
    let mut film = Film::new();
    film.add(Screen::page(0));
    let sharp = film.latest().differs(&Screen::page(0));
    for i in 1..30 {
        film.add(Screen::page(i * 13).with_pointer((30 + i * 11, 80 + i * 7)));
    }
    let end = Screen::page(29 * 13);
    film.add(end.clone());
    film.add(end.clone());
    let left = film.latest().differs(&end);
    assert!(left <= sharp + 15, "off by {left} after a rest, {sharp} in a first frame");
}

#[test]
fn one_colour_stays_one_colour() {
    let mut film = Film::new();
    let (page, (w, h)) = (Screen::page(39 * 7), SIZE);
    for i in 0..40 {
        film.add(Screen::page(i * 7));
    }
    film.add(page.clone());
    // Brightness and both colours of a block.
    let parts = |s: &Screen, x: usize, y: usize| {
        let row = |at: usize| s.pixels[at..at + 16].iter().map(|v| i32::from(*v));
        let colour = |k| (0..8).flat_map(|i| row(w * h + (y / 2 + i) * w + x).skip(k).step_by(2)).collect();
        [(0..16).flat_map(|i| row((y + i) * w + x)).collect::<Vec<_>>(), colour(0), colour(1)]
    };
    let (mut even, mut wrong) = (0, 0);
    for (x, y) in (0..h / 16).flat_map(|y| (0..w / 16).map(move |x| (x * 16, y * 16))) {
        let (is, shown) = (parts(&page, x, y), parts(film.latest(), x, y));
        if is.iter().all(|p| p.iter().all(|v| *v == p[0])) {
            even += 1;
            // Next to letters, single pixels are off. A patch is when all are.
            let off = |(a, b): (&Vec<i32>, &Vec<i32>)| (a.iter().sum::<i32>() - b.iter().sum::<i32>()).abs();
            wrong += usize::from(is.iter().zip(&shown).any(|p| off(p) * 4 > p.0.len() as i32 * 3));
        }
    }
    assert!(even > 200 && wrong * 20 < even, "{wrong} of {even} blocks of one colour are off");
}

#[test]
fn what_moves_costs_little() {
    let mut film = Film::new();
    let first = film.add(Screen::page(0));
    let pointer = film.add(Screen::page(0).with_pointer((300, 200)));
    film.add(Screen::page(0));
    let scroll = film.add(Screen::page(16));
    let same = film.add(Screen::page(16));
    assert!(pointer * 20 < first, "a pointer takes {pointer} bytes, the whole screen {first}");
    assert!(scroll * 8 < first, "a few new rows take {scroll} bytes, the whole screen {first}");
    assert!(same * 8 < first, "a rest takes {same} bytes, the whole screen {first}");
}

#[test]
fn mixed_shades_still_move() {
    let mut film = Film::new();
    let first = film.add(Screen::page(0).mixed());
    for i in 1..20 {
        let scroll = film.add(Screen::page(i * 22).mixed());
        assert!(scroll * 5 < first, "a few new rows take {scroll} bytes, the whole screen {first}");
    }
    film.check();
}

#[test]
fn what_stands_still_leaves_no_trace_on_what_moves() {
    // The bar on top ends six rows into a block, and a pointer stands on the page.
    let mut film = Film::new();
    let mut wrong = 0;
    for i in 0..40 {
        let page = Screen::page(1000 - i * 7).with_pointer((300, 200));
        film.add(page.clone());
        let shown = &film.latest().pixels[..SIZE.0 * SIZE.1];
        wrong += shown.iter().zip(&page.pixels).filter(|(a, b)| a.abs_diff(**b) > 110).count();
    }
    assert!(wrong < 40, "{wrong} points are clearly wrong");
    film.check();
}

#[test]
fn a_drawing_leaves_no_trace_on_empty_space() {
    let mut film = Film::new();
    let (mut all, mut wrong) = (0, 0);
    for i in 0..40 {
        let page = Screen::page(i * 10).with_drawing();
        film.add(page.clone());
        let shown = film.latest();
        for b in 0..SIZE.0 / 16 * (SIZE.1 / 16) {
            let (x, y) = (b % (SIZE.0 / 16) * 16, b / (SIZE.0 / 16) * 16);
            let points = || (0..256).map(|i| (y + i / 16) * SIZE.0 + x + i % 16);
            if points().all(|i| page.pixels[i] == 30) {
                all += 256;
                wrong += points().filter(|i| shown.pixels[*i].abs_diff(30) > 2).count();
            }
        }
    }
    assert!(wrong * 50 < all, "{wrong} of {all} points show traces");
    film.check();
}

#[test]
fn what_fades_on_the_move_stays_right() {
    // It gets darker by one level with every step, too little to call it a change.
    let page = |i: usize| {
        let page = Screen::page(i * 16);
        let (w, h) = SIZE;
        Screen::new(SIZE, |x, y| {
            let (c, fade) = (w * h + y / 2 * w + x / 2 * 2, if x < 320 { 0 } else { i as u8 });
            [page.pixels[y * w + x].saturating_sub(fade), page.pixels[c], page.pixels[c + 1]]
        })
    };
    let mut film = Film::new();
    for i in 0..25 {
        film.add(page(i));
    }
    let end = page(24);
    film.add(end.clone());
    let sum = |s: &Screen| (0..SIZE.0 * 400).filter(|i| i % SIZE.0 > 330).map(|i| f64::from(s.pixels[i])).sum::<f64>();
    let off = (sum(film.latest()) - sum(&end)).abs() / (320.0 * 400.0);
    assert!(off < 2.0, "too bright by {off:.1} levels");
    film.check();
}

#[test]
fn nothing_new_is_no_change() {
    let page = Screen::page(5);
    assert!(page.change(&page.clone()).is_none());
    // Even one pixel is, wherever it is.
    for i in [0, 649, 650 * 3 + 7, 650 * 413 + 649, 650 * 414, 650 * 414 * 3 / 2 - 1] {
        let mut other = page.clone();
        other.pixels[i] ^= 1;
        let change = other.change(&page).expect("a pixel changed");
        assert_eq!(change.changed.iter().filter(|c| **c).count(), 1);
    }
}

#[test]
fn finds_out_where_things_moved() {
    let change = Screen::page(48).change(&Screen::page(0)).unwrap();
    assert_eq!(change.moves[0], (0, 48));
    assert!(change.has_moves() && !change.is_new_scene());
    assert!(Screen::page(90_000).change(&Screen::page(0)).unwrap().is_new_scene());
}

#[test]
fn tells_films_from_screens() {
    let plays_with = |since: u8, frames: &mut dyn FnMut(usize) -> Screen| {
        let mut films = Films::new(SIZE);
        let all: Vec<Screen> = (0..40).map(frames).collect();
        all.windows(2).map(|w| films.look(w[1].change(&w[0]).as_ref(), since)).filter(|p| *p).count()
    };
    let plays = |frames: &mut dyn FnMut(usize) -> Screen| plays_with(1, frames);
    let page = Screen::page(0);
    assert!(plays(&mut |i| page.with_film(i)) > 15);
    // Even if frames take so long that only every fourth makes it.
    assert!(plays_with(4, &mut |i| page.with_film(i)) > 15);
    // Two or three times a second is no film.
    assert_eq!(plays_with(12, &mut |i| page.with_film(i)), 0);
    assert_eq!(plays(&mut |i| Screen::page(i * 9)), 0);
    assert_eq!(plays(&mut |i| page.with_pointer((i * 14, i * 9))), 0);
    // Nor is what stands still while a page scrolls below.
    assert_eq!(plays(&mut |i| Screen::page(i * 10).with_drawing()), 0);
}

/// `chip.bin` has a film of four frames from the video chip of a Mac, 208 by 112 pixels:
/// the body of its `avcC` box, then the frames, each with its length in front.
#[test]
fn frames_of_the_chip_fit_in() {
    let mut rest = &include_bytes!("chip.bin")[..];
    let mut parts = Vec::new();
    while let Some((n, r)) = rest.split_first_chunk() {
        let (part, r) = r.split_at(u32::from_be_bytes(*n) as usize);
        parts.push(part);
        rest = r;
    }
    let (config, frames) = parts.split_first().unwrap();
    let size = (208, 112);
    assert!(Graft::new(config, (192, 112)).is_none());
    let mut graft = Graft::new(config, size).expect("a film that fits");
    let mut own = Encoder::new(size);
    let [a, b] = [0, 1].map(|i| Screen::new(size, |x, y| Screen::code(x + i * 40, y)));
    // Ours, theirs, and ours again.
    let mut stream = units(&own.key(&a.picture()));
    stream.extend(units(&own.change(&b.picture(), &a.picture(), &b.change(&a).unwrap(), true)));
    for f in frames {
        stream.extend(units(&own.graft(&mut graft, f).expect("a frame that fits")));
    }
    stream.extend(units(&own.key(&a.picture())));

    let alone: Vec<u8> = frames.iter().flat_map(|f| units(f)).collect();
    let (Some(together), Some(alone)) = (play(&own.config_with(&graft), &stream), play(config, &alone)) else { return };
    let n = size.0 * size.1 * 3 / 2;
    assert_eq!((together.len(), alone.len()), (7 * n, 4 * n));
    assert!(together[2 * n..6 * n] == alone, "the film looks different");
}
