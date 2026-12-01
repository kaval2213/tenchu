//! The pad's vibration and its envelope.

pub const FULL: i32 = 0xFF;
pub const HALF: i32 = 0x7F;

/// The envelope and the motors of pad 1 it drives.
#[derive(Default)]
pub struct Vibration {
    time: i32,
    amp: i32,
    attack: i32,
    release: i32,
    /// The small motor (on or off) and the large one (0–255), as `update` set them this tick.
    pub motors: (bool, u8),
}

impl Vibration {
    /// The large motor grows to `amp` over `attack` and fades over `release`.
    pub fn vibrate(&mut self, amp: i32, attack: i32, release: i32) {
        *self = Self {
            time: 0,
            amp,
            attack,
            release,
            motors: self.motors,
        };
    }

    /// Before anyone acts. `time` goes up 2 a tick while the motors run: `attack` and `release` are
    /// in halves of a tick.
    pub fn update(&mut self) {
        let (t, end) = (self.time, self.attack + self.release);
        // Unlike the original's, `time` stops at the end: past it, it no longer matters and cannot
        // overflow.
        if t >= end {
            self.motors = (false, 0);
            return;
        }
        self.motors = match t < self.attack {
            true => (true, (self.amp * t / self.attack) as u8),
            false => (false, (self.amp * (end - t) / self.release) as u8),
        };
        self.time += 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `vibrate(FULL, 10, 20)` then `update` a tick, as the original's envelope goes.
    #[test]
    fn the_envelope_grows_and_fades_as_pad_update() {
        let mut v = Vibration::default();
        v.vibrate(FULL, 10, 20);
        let ticks: Vec<_> = (0..16)
            .map(|_| {
                v.update();
                v.motors
            })
            .collect();
        #[rustfmt::skip]
        let expected = [
            (true, 0), (true, 51), (true, 102), (true, 153), (true, 204),
            (false, 255), (false, 229), (false, 204), (false, 178), (false, 153),
            (false, 127), (false, 102), (false, 76), (false, 51), (false, 25),
            (false, 0),
        ];
        assert_eq!(ticks, expected);
    }
}
