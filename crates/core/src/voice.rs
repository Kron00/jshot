//! Sets the level of a voice, so that nobody has to: no rumble, and the same
//! loudness for people and for models whether the speaker shouts, whispers, or
//! has the microphone turned down.

/// Samples per second. Speech has nothing above half of this that matters.
pub const RATE: u32 = 24_000;

/// Loudness to aim for, as the root mean square of speech.
const TARGET: f32 = 0.1;
/// At most 32 dB louder.
const MOST: f32 = 40.0;
/// Speech is at least this much louder than the room, about 9 dB.
const ABOVE_ROOM: f32 = 2.8;
/// Below this there is only the microphone itself.
const NOTHING: f32 = 0.0002;
/// Peaks are bent, not cut, above this.
const KNEE: f32 = 0.7;

#[derive(Default)]
pub struct Voice {
    low: f32,
    /// How loud the room is when nobody speaks. The gaps between words tell.
    room: Option<f32>,
    /// How loud the speaker is. 0 until there was speech.
    speech: f32,
    gain: Option<f32>,
}

impl Voice {
    /// Works on the samples in place. Returns how loud they are now, from 0 to 1,
    /// for a meter.
    pub fn process(&mut self, samples: &mut [f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let seconds = samples.len() as f32 / RATE as f32;
        let toward = |speed: f32| 1.0 - (-seconds / speed).exp();
        // Follows the rumble below about 80 Hz and takes it away.
        let follow = 1.0 - (-std::f32::consts::TAU * 80.0 / RATE as f32).exp();
        let mut power = 0.0;
        for s in &mut *samples {
            self.low += (*s - self.low) * follow;
            *s -= self.low;
            power += *s * *s;
        }
        let rms = (power / samples.len() as f32).sqrt();
        // Quieter at once, louder only slowly: a fan may start, but words are not a fan.
        let room = self.room.map_or(rms, |r| rms.min(r.max(NOTHING / 4.0) * 1.5f32.powf(seconds)));
        self.room = Some(room);
        let speaks = rms > (room * ABOVE_ROOM).max(NOTHING);
        if speaks {
            let speed = if self.speech == 0.0 || rms > self.speech { 0.05 } else { 1.5 };
            self.speech += (rms - self.speech) * toward(speed);
        }
        let wanted = if self.speech > 0.0 { (TARGET / self.speech).clamp(0.3, MOST) } else { 1.0 };
        let gain = self.gain.unwrap_or(1.0);
        // Down at once, so that nothing is ever harsh.
        let next = gain + (wanted - gain) * toward(if wanted < gain { 0.03 } else { 0.25 });
        let step = (next - gain) / samples.len() as f32;
        for (i, s) in samples.iter_mut().enumerate() {
            *s = soft(*s * (gain + step * i as f32));
        }
        self.gain = Some(next);
        if speaks { (rms * next / TARGET / 1.5).clamp(0.05, 1.0) } else { 0.0 }
    }
}

/// Straight up to the knee, then ever flatter towards 1.
fn soft(s: f32) -> f32 {
    let over = s.abs() - KNEE;
    if over <= 0.0 { s } else { (KNEE + (1.0 - KNEE) * (over / (1.0 - KNEE)).tanh()).copysign(s) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Six seconds of words with gaps between them, in a room with some noise.
    /// Returns the loudness of the last words and of the last gap.
    fn talk(volume: f32, room: f32) -> (f32, f32) {
        let mut v = Voice::default();
        let mut seed = 1;
        let speaks = |i: usize| i % 12_000 > 4_800;
        let mut all: Vec<f32> = (0..RATE as usize * 6)
            .map(|i| {
                let word = (i as f32 / RATE as f32 * 220.0 * std::f32::consts::TAU).sin() * volume;
                noise(&mut seed) * room + if speaks(i) { word } else { 0.0 }
            })
            .collect();
        all.chunks_mut(1200).for_each(|c| {
            v.process(c);
        });
        assert!(all.iter().all(|s| s.abs() <= 1.0));
        let rms = |s: &[f32]| (s.iter().map(|s| s * s).sum::<f32>() / s.len() as f32).sqrt();
        let end = all.len() - 12_000;
        (rms(&all[end + 6_000..]), rms(&all[end + 1_200..end + 4_800]))
    }

    #[test]
    fn whispers_and_shouts_end_up_alike() {
        // From a microphone that is nearly turned off to one that is far too loud.
        for volume in [0.003, 0.01, 0.05, 0.2, 1.0] {
            let (words, _) = talk(volume, volume / 100.0);
            assert!((0.05..0.3).contains(&words), "{volume} became {words}");
        }
    }

    #[test]
    fn the_gaps_stay_quieter_than_the_words() {
        let (words, gap) = talk(0.02, 0.001);
        assert!(gap < words / 10.0, "{words} and {gap}");
    }

    #[test]
    fn a_room_without_words_is_left_alone() {
        let mut v = Voice::default();
        let mut seed = 7;
        let mut all: Vec<f32> = (0..RATE * 5).map(|_| noise(&mut seed) * 0.005).collect();
        let before = all.clone();
        let loudest = all.chunks_mut(1200).map(|c| v.process(c)).fold(0.0, f32::max);
        assert_eq!(loudest, 0.0, "the meter rests");
        assert!(before.iter().zip(&all).all(|(b, a)| a.abs() <= b.abs() + 0.003));
    }

    #[test]
    fn rumble_goes() {
        let mut v = Voice::default();
        let mut all: Vec<f32> =
            (0..RATE).map(|i| (i as f32 / RATE as f32 * 15.0 * std::f32::consts::TAU).sin() * 0.1).collect();
        all.chunks_mut(1200).for_each(|c| {
            v.process(c);
        });
        assert!(all[12_000..].iter().all(|s| s.abs() < 0.03));
    }

    #[test]
    fn a_shout_is_never_cut_off() {
        assert!(soft(3.0) < 1.0 && soft(3.0) > soft(1.0) && soft(0.5) == 0.5 && soft(-3.0) > -1.0);
    }

    #[test]
    fn the_meter_moves_with_the_voice() {
        let mut v = Voice::default();
        assert_eq!(v.process(&mut [0.0; 1200]), 0.0);
        let mut loud: Vec<f32> = (0..1200).map(|i| (i as f32 * 0.1).sin() * 0.3).collect();
        assert!(v.process(&mut loud) > 0.3);
    }
}
