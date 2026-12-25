//! The room the sound is in: a reverb, and an echo for the melody.

/// A delay line that feeds back into itself through a gentle low-pass, so
/// that each repeat is duller than the last, as in a real room.
struct Comb {
    buf: Vec<f32>,
    at: usize,
    feedback: f32,
    damp: f32,
    held: f32,
}

impl Comb {
    fn new(len: usize, feedback: f32, damp: f32) -> Comb {
        Comb {
            buf: vec![0.0; len.max(1)],
            at: 0,
            feedback,
            damp,
            held: 0.0,
        }
    }

    fn next(&mut self, input: f32) -> f32 {
        let out = self.buf[self.at];
        self.held = out * (1.0 - self.damp) + self.held * self.damp;
        self.buf[self.at] = input + self.held * self.feedback;
        self.at = (self.at + 1) % self.buf.len();
        out
    }
}

/// Smears a signal in time without colouring it.
struct Allpass {
    buf: Vec<f32>,
    at: usize,
}

impl Allpass {
    fn new(len: usize) -> Allpass {
        Allpass {
            buf: vec![0.0; len.max(1)],
            at: 0,
        }
    }

    fn next(&mut self, input: f32) -> f32 {
        let held = self.buf[self.at];
        let out = held - input;
        self.buf[self.at] = input + held * 0.5;
        self.at = (self.at + 1) % self.buf.len();
        out
    }
}

/// A small room: four combs in parallel into two all-passes, per ear, with
/// the right ear's lines a little longer so the tail has width.
pub(crate) struct Reverb {
    combs: [[Comb; 4]; 2],
    allpasses: [[Allpass; 2]; 2],
}

/// Delay lengths in samples at 44.1 kHz, the tunings of the classic
/// Schroeder and Moorer reverbs.
const COMBS: [usize; 4] = [1116, 1188, 1277, 1356];
const ALLPASSES: [usize; 2] = [556, 441];
const SPREAD: usize = 23;

impl Reverb {
    pub(crate) fn new(rate: f32) -> Reverb {
        let scale = |len: usize| (len as f32 * rate / 44_100.0) as usize;
        let side = |extra: usize| {
            (
                COMBS.map(|len| Comb::new(scale(len + extra), 0.82, 0.25)),
                ALLPASSES.map(|len| Allpass::new(scale(len + extra))),
            )
        };
        let (left, left_ap) = side(0);
        let (right, right_ap) = side(SPREAD);
        Reverb {
            combs: [left, right],
            allpasses: [left_ap, right_ap],
        }
    }

    /// One sample in, the room's answer out, for each ear.
    pub(crate) fn next(&mut self, input: f32) -> (f32, f32) {
        let mut out = [0.0f32; 2];
        for (ear, sample) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for comb in &mut self.combs[ear] {
                sum += comb.next(input);
            }
            for allpass in &mut self.allpasses[ear] {
                sum = allpass.next(sum);
            }
            *sample = sum * 0.25;
        }
        (out[0], out[1])
    }
}

/// An echo that bounces from one ear to the other.
pub(crate) struct PingPong {
    left: Vec<f32>,
    right: Vec<f32>,
    at: usize,
    feedback: f32,
}

impl PingPong {
    pub(crate) fn new(rate: f32, seconds: f32, feedback: f32) -> PingPong {
        let len = ((rate * seconds) as usize).max(1);
        PingPong {
            left: vec![0.0; len],
            right: vec![0.0; len],
            at: 0,
            feedback,
        }
    }

    pub(crate) fn next(&mut self, input: f32) -> (f32, f32) {
        let (l, r) = (self.left[self.at], self.right[self.at]);
        // What comes out of one side goes into the other.
        self.left[self.at] = input + r * self.feedback;
        self.right[self.at] = l * self.feedback;
        self.at = (self.at + 1) % self.left.len();
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_rings_and_then_dies_away() {
        let mut reverb = Reverb::new(48_000.0);
        let mut energy = |frames: usize, input: f32| {
            let mut sum = 0.0;
            for i in 0..frames {
                let (l, r) = reverb.next(if i == 0 { input } else { 0.0 });
                assert!(l.is_finite() && r.is_finite());
                sum += l * l + r * r;
            }
            sum
        };
        let early = energy(24_000, 1.0);
        let late = energy(24_000, 0.0);
        let later = energy(96_000, 0.0);
        assert!(early > 0.0, "a click makes a tail");
        assert!(late < early, "which fades");
        assert!(later < late * 0.2, "to nothing: {later} vs {late}");
    }

    #[test]
    fn the_echo_alternates_sides() {
        let mut echo = PingPong::new(1000.0, 0.1, 0.5);
        let mut heard = Vec::new();
        for i in 0..450 {
            let (l, r) = echo.next(if i == 0 { 1.0 } else { 0.0 });
            if l.abs() > 1e-6 || r.abs() > 1e-6 {
                heard.push((i, l, r));
            }
        }
        // Left after one delay, right after two, left again after three.
        assert_eq!(heard[0], (100, 1.0, 0.0));
        assert_eq!(heard[1], (200, 0.0, 0.5));
        assert_eq!(heard[2], (300, 0.25, 0.0));
        assert_eq!(heard[3], (400, 0.0, 0.125));
    }
}
