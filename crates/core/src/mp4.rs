//! Writes an MP4 file while it is being recorded.
//!
//! Compressed frames go to disk as they come. All that stays in memory is a few
//! bytes about each one, which become the index at the end of the file.

use std::io::{Result, Seek, SeekFrom, Write};

/// Ticks per second of every time given to `Writer`.
pub const TICKS: i64 = 90_000;

/// H.264, which plays everywhere.
#[derive(Clone, Debug)]
pub struct Video {
    pub width: u16,
    pub height: u16,
    /// The body of the `avcC` box.
    pub config: Vec<u8>,
}

/// AAC-LC with one channel.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub rate: u32,
    pub bits_per_second: u32,
    /// Samples the encoder puts before the first real one.
    pub priming: u32,
}

/// Samples in one AAC packet.
pub const PACKET: u32 = 1024;

#[derive(Clone, Copy)]
struct Frame {
    size: u32,
    decode: i64,
    /// How much later it is shown than decoded.
    shift: u32,
    key: bool,
}

#[derive(Default)]
struct Chunks(Vec<(u64, u32)>);

impl Chunks {
    /// Samples that follow each other in the file share a chunk.
    fn add(&mut self, at: u64, end_of_last: u64) {
        match self.0.last_mut() {
            Some((_, n)) if at == end_of_last => *n += 1,
            _ => self.0.push((at, 1)),
        }
    }

    fn drop_last(&mut self) {
        if let Some((_, n)) = self.0.last_mut() {
            *n -= 1;
            self.0.pop_if(|(_, n)| *n == 0);
        }
    }
}

pub struct Writer<W> {
    out: W,
    at: u64,
    data: u64,
    video: Option<Video>,
    voice: Option<Voice>,
    frames: Vec<Frame>,
    frame_chunks: Chunks,
    frames_end: u64,
    packets: Vec<u32>,
    packet_chunks: Chunks,
    packets_end: u64,
    /// When the first frame shows and the first voice sample was spoken.
    first: (i64, i64),
}

impl<W: Write + Seek> Writer<W> {
    pub fn new(mut out: W) -> Result<Writer<W>> {
        let head = boxed(b"ftyp", |b| {
            b.extend(b"mp42");
            b.extend(0u32.to_be_bytes());
            b.extend(b"mp42isomavc1");
        });
        out.write_all(&head)?;
        let data = head.len() as u64;
        // A size of 1 means that the real one follows, with room for any length.
        out.write_all(&1u32.to_be_bytes())?;
        out.write_all(b"mdat")?;
        out.write_all(&0u64.to_be_bytes())?;
        Ok(Writer {
            out,
            at: data + 16,
            data,
            video: None,
            voice: None,
            frames: Vec::new(),
            frame_chunks: Chunks::default(),
            frames_end: 0,
            packets: Vec::new(),
            packet_chunks: Chunks::default(),
            packets_end: 0,
            first: (0, 0),
        })
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// Call before the first frame.
    pub fn set_video(&mut self, v: Video) {
        self.video = Some(v);
    }

    /// Call before the first packet, with the time its first real sample was spoken.
    pub fn set_voice(&mut self, v: Voice, at: i64) {
        self.voice = Some(v);
        self.first.1 = at;
    }

    /// Adds a frame, in the order they are decoded.
    pub fn frame(&mut self, bytes: &[u8], decode: i64, show: i64, key: bool) -> Result<()> {
        // Time only moves forward, whatever the encoder says.
        let decode = self.frames.last().map_or(decode, |f| decode.max(f.decode + 1));
        if self.frames.is_empty() {
            self.first.0 = show;
        }
        self.frame_chunks.add(self.at, self.frames_end);
        self.frames.push(Frame { size: bytes.len() as u32, decode, shift: (show - decode).max(0) as u32, key });
        self.out.write_all(bytes)?;
        self.at += bytes.len() as u64;
        self.frames_end = self.at;
        Ok(())
    }

    pub fn packet(&mut self, bytes: &[u8]) -> Result<()> {
        self.packet_chunks.add(self.at, self.packets_end);
        self.packets.push(bytes.len() as u32);
        self.out.write_all(bytes)?;
        self.at += bytes.len() as u64;
        self.packets_end = self.at;
        Ok(())
    }

    /// Bytes written so far.
    pub fn bytes(&self) -> u64 {
        self.at
    }

    /// Writes the index. The last frame shows until `end`, and what came after that is
    /// left out. Returns the length in seconds and the size of the file.
    pub fn finish(mut self, end: i64) -> Result<(f64, u64)> {
        while self.frames.len() > 1 && self.frames.last().is_some_and(|f| f.decode >= end) {
            self.frames.pop();
            self.frame_chunks.drop_last();
        }
        if let Some(v) = self.voice {
            let samples = (end - self.first.1) * i64::from(v.rate) / TICKS;
            let kept = if samples > 0 { (samples + i64::from(v.priming)) as usize / PACKET as usize + 1 } else { 0 };
            while self.packets.len() > kept {
                self.packets.pop();
                self.packet_chunks.drop_last();
            }
        }
        let end = end.max(self.frames.last().map_or(0, |f| f.decode + i64::from(f.shift)) + 1);
        let length = end - self.first.0;
        let index = self.index(length);
        self.out.write_all(&index)?;
        self.out.seek(SeekFrom::Start(self.data + 8))?;
        self.out.write_all(&(self.at - self.data).to_be_bytes())?;
        self.out.flush()?;
        Ok((length as f64 / TICKS as f64, self.at + index.len() as u64))
    }

    fn index(&self, length: i64) -> Vec<u8> {
        boxed(b"moov", |b| {
            b.extend(full(b"mvhd", 0, 0, |b| {
                put(b, &[0, 0, TICKS as u32, length as u32, 0x10000]);
                b.extend(0x0100u16.to_be_bytes());
                b.extend([0; 10]);
                put(b, &MATRIX);
                b.extend([0; 24]);
                put(b, &[3]);
            }));
            if let Some(v) = &self.video {
                b.extend(self.video_track(v, length));
            }
            if let Some(v) = self.voice.as_ref().filter(|_| !self.packets.is_empty()) {
                b.extend(self.voice_track(v, length));
            }
        })
    }

    fn video_track(&self, v: &Video, length: i64) -> Vec<u8> {
        // The first frame shows this long after it is decoded.
        let lead = self.frames.first().map_or(0, |f| f.shift);
        let start = self.frames.first().map_or(0, |f| f.decode);
        let mut lasts: Vec<u32> = self.frames.windows(2).map(|w| (w[1].decode - w[0].decode) as u32).collect();
        let last = self.frames.last().map_or(0, |f| f.decode - start);
        lasts.push((length + i64::from(lead) - last).max(1) as u32);
        let total = lasts.iter().map(|d| u64::from(*d)).sum::<u64>() as u32;
        let size = [u32::from(v.width) << 16, u32::from(v.height) << 16];
        let edits = [(length as u32, lead as i32)];
        track(1, length as u32, 0, size, &edits, (TICKS as u32, total), b"vide", |b| {
            b.extend(full(b"vmhd", 0, 1, |b| b.extend([0; 8])));
            b.extend(data_here());
            b.extend(boxed(b"stbl", |b| {
                b.extend(full(b"stsd", 0, 0, |b| {
                    put(b, &[1]);
                    b.extend(video_entry(v));
                }));
                b.extend(full(b"stts", 0, 0, |b| runs(b, lasts.iter().copied())));
                if self.frames.iter().any(|f| f.shift != 0) {
                    b.extend(full(b"ctts", 0, 0, |b| runs(b, self.frames.iter().map(|f| f.shift))));
                }
                b.extend(full(b"stss", 0, 0, |b| {
                    let keys: Vec<u32> = (1..).zip(&self.frames).filter(|(_, f)| f.key).map(|(i, _)| i).collect();
                    put(b, &[keys.len() as u32]);
                    put(b, &keys);
                }));
                b.extend(places(&self.frame_chunks, self.frames.iter().map(|f| f.size)));
            }));
        })
    }

    fn voice_track(&self, v: &Voice, length: i64) -> Vec<u8> {
        let ticks = |samples: i64| samples * TICKS / i64::from(v.rate);
        let samples = self.packets.len() as i64 * i64::from(PACKET);
        // The voice may begin after the picture, which leaves a gap, or before it.
        let gap = (self.first.1 - self.first.0).max(0).min(length);
        let early = (self.first.0 - self.first.1).max(0) * i64::from(v.rate) / TICKS;
        let skip = i64::from(v.priming) + early;
        let heard = ticks(samples - skip).clamp(0, length - gap);
        let mut edits = Vec::new();
        if gap > 0 {
            edits.push((gap as u32, -1));
        }
        edits.push((heard as u32, skip as i32));
        track(2, (gap + heard) as u32, 0x0100, [0, 0], &edits, (v.rate, samples as u32), b"soun", |b| {
            b.extend(full(b"smhd", 0, 0, |b| b.extend([0; 4])));
            b.extend(data_here());
            b.extend(boxed(b"stbl", |b| {
                b.extend(full(b"stsd", 0, 0, |b| {
                    put(b, &[1]);
                    b.extend(voice_entry(v));
                }));
                b.extend(full(b"stts", 0, 0, |b| put(b, &[1, self.packets.len() as u32, PACKET])));
                b.extend(places(&self.packet_chunks, self.packets.iter().copied()));
            }));
        })
    }
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn put(b: &mut Vec<u8>, words: &[u32]) {
    b.extend(words.iter().flat_map(|w| w.to_be_bytes()));
}

fn boxed(name: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(name);
    fill(&mut b);
    let size = (b.len() as u32).to_be_bytes();
    b[..4].copy_from_slice(&size);
    b
}

fn full(name: &[u8; 4], version: u8, flags: u32, fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    boxed(name, |b| {
        put(b, &[u32::from(version) << 24 | flags]);
        fill(b);
    })
}

/// Counts equal values that follow each other.
fn runs(b: &mut Vec<u8>, values: impl Iterator<Item = u32>) {
    let mut out: Vec<[u32; 2]> = Vec::new();
    for v in values {
        match out.last_mut() {
            Some([n, last]) if *last == v => *n += 1,
            _ => out.push([1, v]),
        }
    }
    put(b, &[out.len() as u32]);
    out.iter().for_each(|r| put(b, r));
}

/// Where each sample is: samples per chunk, sizes and chunk offsets.
fn places(chunks: &Chunks, sizes: impl ExactSizeIterator<Item = u32>) -> Vec<u8> {
    let mut b = full(b"stsc", 0, 0, |b| {
        let mut out: Vec<[u32; 3]> = Vec::new();
        for (i, (_, n)) in (1..).zip(&chunks.0) {
            if out.last().is_none_or(|l| l[1] != *n) {
                out.push([i, *n, 1]);
            }
        }
        put(b, &[out.len() as u32]);
        out.iter().for_each(|r| put(b, r));
    });
    b.extend(full(b"stsz", 0, 0, |b| {
        put(b, &[0, sizes.len() as u32]);
        sizes.for_each(|s| put(b, &[s]));
    }));
    let count = chunks.0.len() as u32;
    b.extend(if chunks.0.last().is_some_and(|c| c.0 > u64::from(u32::MAX)) {
        full(b"co64", 0, 0, |b| {
            put(b, &[count]);
            chunks.0.iter().for_each(|c| b.extend(c.0.to_be_bytes()));
        })
    } else {
        full(b"stco", 0, 0, |b| {
            put(b, &[count]);
            chunks.0.iter().for_each(|c| put(b, &[c.0 as u32]));
        })
    });
    b
}

fn data_here() -> Vec<u8> {
    boxed(b"dinf", |b| {
        b.extend(full(b"dref", 0, 0, |b| {
            put(b, &[1]);
            b.extend(full(b"url ", 0, 1, |_| {}));
        }));
    })
}

#[allow(clippy::too_many_arguments)]
fn track(
    id: u32,
    length: u32,
    volume: u16,
    size: [u32; 2],
    edits: &[(u32, i32)],
    (rate, total): (u32, u32),
    kind: &[u8; 4],
    media: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    boxed(b"trak", |b| {
        b.extend(full(b"tkhd", 0, 3, |b| {
            put(b, &[0, 0, id, 0, length, 0, 0, 0]);
            b.extend(volume.to_be_bytes());
            b.extend([0; 2]);
            put(b, &MATRIX);
            put(b, &size);
        }));
        b.extend(boxed(b"edts", |b| {
            b.extend(full(b"elst", 0, 0, |b| {
                put(b, &[edits.len() as u32]);
                edits.iter().for_each(|(d, from)| put(b, &[*d, *from as u32, 0x10000]));
            }));
        }));
        b.extend(boxed(b"mdia", |b| {
            b.extend(full(b"mdhd", 0, 0, |b| {
                put(b, &[0, 0, rate, total]);
                b.extend([0x55, 0xc4, 0, 0]); // no particular language
            }));
            b.extend(full(b"hdlr", 0, 0, |b| {
                put(b, &[0]);
                b.extend(kind);
                b.extend([0; 12]);
                b.extend(if kind == b"vide" { b"Screen\0" } else { b"Voice\0\0" });
            }));
            b.extend(boxed(b"minf", media));
        }));
    })
}

fn video_entry(v: &Video) -> Vec<u8> {
    boxed(b"avc1", |b| {
        b.extend([0, 0, 0, 0, 0, 0, 0, 1]);
        b.extend([0; 16]);
        b.extend(v.width.to_be_bytes());
        b.extend(v.height.to_be_bytes());
        put(b, &[0x0048_0000, 0x0048_0000, 0]);
        b.extend(1u16.to_be_bytes());
        b.extend([0; 32]);
        b.extend([0, 24, 0xff, 0xff]);
        b.extend(boxed(b"avcC", |b| b.extend(&v.config)));
        // The colours of a screen: BT.709 primaries, the sRGB curve, BT.709 matrix.
        b.extend(boxed(b"colr", |b| b.extend(b"nclx\0\x01\0\x0d\0\x01\0")));
    })
}

fn voice_entry(v: &Voice) -> Vec<u8> {
    const RATES: [u32; 12] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000];
    let rate = RATES.iter().position(|r| *r == v.rate).expect("an AAC rate") as u16;
    // Two bytes that say all there is: AAC-LC, the rate, one channel.
    let config = (2u16 << 11 | rate << 7 | 1 << 3).to_be_bytes();
    let tagged = |tag: u8, body: &[u8]| [&[tag, body.len() as u8], body].concat();
    let decoder = [
        &[0x40, 0x15, 0, 0, 0][..],
        &v.bits_per_second.to_be_bytes(),
        &v.bits_per_second.to_be_bytes(),
        &tagged(5, &config),
    ]
    .concat();
    let stream = [&[0, 2, 0][..], &tagged(4, &decoder), &tagged(6, &[2])].concat();
    boxed(b"mp4a", |b| {
        b.extend([0, 0, 0, 0, 0, 0, 0, 1]);
        b.extend([0; 8]);
        b.extend([0, 1, 0, 16, 0, 0, 0, 0]);
        put(b, &[v.rate << 16]);
        b.extend(full(b"esds", 0, 0, |b| b.extend(tagged(3, &stream))));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Follows a path of boxes and returns the body of the last one.
    fn find<'a>(mut b: &'a [u8], path: &[&str]) -> Option<&'a [u8]> {
        for name in path {
            loop {
                let size = u32::from_be_bytes(b.get(..4)?.try_into().unwrap()) as usize;
                let (size, head) =
                    if size == 1 { (u64::from_be_bytes(b[8..16].try_into().unwrap()) as usize, 16) } else { (size, 8) };
                if &b[4..8] == name.as_bytes() {
                    b = &b[head..size];
                    break;
                }
                b = &b[size..];
            }
        }
        Some(b)
    }

    fn words(b: &[u8]) -> Vec<u32> {
        b.as_chunks::<4>().0.iter().map(|w| u32::from_be_bytes(*w)).collect()
    }

    fn video() -> Video {
        Video { width: 2560, height: 1600, config: vec![1, 2, 3] }
    }

    fn write(fill: impl FnOnce(&mut Writer<&mut Cursor<Vec<u8>>>), end: i64) -> (Vec<u8>, f64) {
        let mut file = Cursor::new(Vec::new());
        let mut w = Writer::new(&mut file).unwrap();
        fill(&mut w);
        let (seconds, bytes) = w.finish(end).unwrap();
        let file = file.into_inner();
        assert_eq!(file.len() as u64, bytes, "says how big the file is");
        (file, seconds)
    }

    const STBL: [&str; 5] = ["moov", "trak", "mdia", "minf", "stbl"];

    fn table(file: &[u8], name: &str) -> Vec<u32> {
        words(&find(file, &[&STBL[..], &[name]].concat()).unwrap()[4..])
    }

    #[test]
    fn what_came_after_the_end_is_left_out() {
        let voice = Voice { rate: 24_000, bits_per_second: 32_000, priming: 2112 };
        let fill = |w: &mut Writer<&mut Cursor<Vec<u8>>>| {
            w.set_video(video());
            w.set_voice(voice, 0);
            w.frame(b"key", 0, 0, true).unwrap();
            (0..10).for_each(|_| w.packet(b"voice").unwrap());
            w.frame(b"a", 9000, 9000, false).unwrap();
            w.frame(b"bc", 18000, 18000, false).unwrap();
            w.packet(b"late").unwrap();
        };
        let (file, seconds) = write(fill, 9001);
        assert_eq!(seconds, 9001.0 / 90000.0);
        assert_eq!(table(&file, "stsz"), [0, 2, 3, 1]);
        assert_eq!(table(&file, "stco").len(), 3, "and so are their places");
        let sound = &file[file.windows(4).position(|w| w == b"soun").unwrap()..];
        let sizes = sound.windows(4).position(|w| w == b"stsz").unwrap() + 4;
        // 2400 samples and the 2112 before them take 5 packets.
        assert_eq!(words(&sound[sizes..sizes + 12]), [0, 0, 5]);
        // Before the voice began there is none.
        let (file, _) = write(
            |w| {
                fill(w);
                w.set_voice(voice, 20000)
            },
            9001,
        );
        assert!(!file.windows(4).any(|w| w == b"soun"));
    }

    #[test]
    fn frames_keep_their_own_times() {
        let (file, seconds) = write(
            |w| {
                w.set_video(video());
                w.frame(b"key", 1000, 1000, true).unwrap();
                w.frame(b"a", 4000, 4000, false).unwrap();
                w.frame(b"bc", 94000, 94000, false).unwrap();
            },
            1000 + 2 * TICKS,
        );
        assert_eq!(seconds, 2.0);
        assert_eq!(table(&file, "stts"), [3, 1, 3000, 1, 90000, 1, 87000], "the last one stays until the end");
        assert_eq!(table(&file, "stsz"), [0, 3, 3, 1, 2]);
        assert_eq!(table(&file, "stss"), [1, 1]);
        assert_eq!(table(&file, "stsc"), [1, 1, 3, 1]);
        assert_eq!(find(&file, &["mdat"]).unwrap(), b"keyabc");
        let at = table(&file, "stco")[1] as usize;
        assert_eq!(&file[at..at + 6], b"keyabc");
        assert!(find(&file, &[&STBL[..], &["ctts"]].concat()).is_none(), "nothing is reordered");
    }

    #[test]
    fn reordered_frames_start_at_zero() {
        let (file, _) = write(
            |w| {
                w.set_video(video());
                w.frame(b"i", -3000, 0, true).unwrap();
                w.frame(b"p", 0, 6000, false).unwrap();
                w.frame(b"b", 3000, 3000, false).unwrap();
            },
            9000,
        );
        assert_eq!(table(&file, "ctts"), [3, 1, 3000, 1, 6000, 1, 0]);
        let edits = words(&find(&file, &["moov", "trak", "edts", "elst"]).unwrap()[4..]);
        assert_eq!(edits, [1, 9000, 3000, 0x10000]);
        assert_eq!(table(&file, "stts"), [2, 2, 3000, 1, 6000], "the edit cuts the lead off again");
    }

    #[test]
    fn a_voice_that_starts_late_or_early_stays_in_step() {
        let voice = Voice { rate: 24000, bits_per_second: 32000, priming: 2112 };
        let edits = |from: i64| {
            let (file, _) = write(
                |w| {
                    w.set_video(video());
                    w.frame(b"i", 90000, 90000, true).unwrap();
                    w.set_voice(voice, from);
                    (0..100).for_each(|_| w.packet(b"voice").unwrap());
                },
                90000 * 3,
            );
            let moov = find(&file, &["moov"]).unwrap();
            let first = u32::from_be_bytes(moov[..4].try_into().unwrap()) as usize; // mvhd
            let second = first + u32::from_be_bytes(moov[first..first + 4].try_into().unwrap()) as usize;
            words(&find(&moov[second..], &["trak", "edts", "elst"]).unwrap()[4..])
        };
        assert_eq!(edits(99000), [2, 9000, u32::MAX, 0x10000, 171000, 2112, 0x10000]);
        assert_eq!(edits(81000), [1, 180000, 2112 + 2400, 0x10000]);
    }

    #[test]
    fn sound_and_picture_take_turns() {
        let (file, _) = write(
            |w| {
                w.set_video(video());
                w.set_voice(Voice { rate: 24000, bits_per_second: 32000, priming: 0 }, 0);
                w.frame(b"i", 0, 0, true).unwrap();
                w.packet(b"xy").unwrap();
                w.packet(b"z").unwrap();
                w.frame(b"p", 3000, 3000, false).unwrap();
                w.frame(b"p", 6000, 6000, false).unwrap();
            },
            9000,
        );
        assert_eq!(find(&file, &["mdat"]).unwrap(), b"ixyzpp");
        assert_eq!(table(&file, "stsc"), [2, 1, 1, 1, 2, 2, 1]);
        assert_eq!(table(&file, "stco").len(), 3);
    }

    #[test]
    fn time_never_runs_backwards() {
        let (file, _) = write(
            |w| {
                w.set_video(video());
                w.frame(b"i", 5000, 5000, true).unwrap();
                w.frame(b"p", 5000, 5000, false).unwrap();
            },
            5002,
        );
        assert_eq!(table(&file, "stts")[1..3], [2, 1]);
    }
}
