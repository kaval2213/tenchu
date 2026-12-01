//! `rand` of the original's C library: the same numbers in the same order as the original,
//! or the AI and the layouts part from it at once.

#[derive(Clone, Debug, Default)]
pub struct Rand {
    pub seed: u32,
}

impl Rand {
    /// The next number, `0..=0x7fff`.
    pub fn rand(&mut self) -> i32 {
        self.seed = self.seed.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        ((self.seed >> 16) & 0x7fff) as i32
    }

    /// In `−n..n`, `−n` if empty.
    pub fn pm(&mut self, n: i32) -> i32 {
        if n * 2 > 0 {
            self.rand() % (n * 2) - n
        } else {
            -n
        }
    }

    /// In `lo..hi`, `lo` if empty.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi - lo > 0 {
            self.rand() % (hi - lo) + lo
        } else {
            lo
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ANSI C example generator, which the original's library follows: seed 1 gives 16838,
    /// 5758, 10113.
    #[test]
    fn follows_the_ansi_generator() {
        let mut rand = Rand { seed: 1 };
        assert_eq!(
            [rand.rand(), rand.rand(), rand.rand()],
            [16838, 5758, 10113]
        );
    }
}
