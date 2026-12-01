use std::time::Duration;

/// Longer frames (window drag, debugger) are cut so the logic does not try to catch up for seconds.
const MAX_FRAME_TIME: Duration = Duration::from_millis(250);

/// Fixed-step accumulator: turns real frame times into whole logic steps plus the render
/// interpolation factor.
#[derive(Debug)]
pub struct FixedStep {
    period: Duration,
    lag: Duration,
}

impl FixedStep {
    pub fn new(rate_hz: u32) -> Self {
        Self {
            period: Duration::from_secs(1) / rate_hz,
            lag: Duration::ZERO,
        }
    }

    /// Adds the time of one rendered frame and returns how many logic steps are due.
    pub fn advance(&mut self, frame: Duration) -> u32 {
        self.lag += frame.min(MAX_FRAME_TIME);
        let steps = self.lag.as_nanos() / self.period.as_nanos();
        self.lag -= self.period * steps as u32;
        steps as u32
    }

    /// Part of the next step already elapsed, in [0, 1): weight of the current state against the
    /// previous one.
    pub fn alpha(&self) -> f32 {
        self.lag.as_secs_f32() / self.period.as_secs_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps after `total` of real time rendered at `render_hz`, with frame times jittering by
    /// ±20%.
    fn steps_after(render_hz: u32, total: Duration) -> (u64, Duration) {
        let mut clock = FixedStep::new(25);
        let base = Duration::from_secs(1) / render_hz;
        let mut elapsed = Duration::ZERO;
        let mut steps = 0u64;
        for frame_index in 0u32.. {
            let jitter = [80, 120, 100, 95, 105][frame_index as usize % 5];
            let frame = (base * jitter / 100).min(total - elapsed);
            if frame.is_zero() {
                break;
            }
            elapsed += frame;
            steps += u64::from(clock.advance(frame));
            assert!(
                (0.0..1.0).contains(&clock.alpha()),
                "alpha {} out of [0, 1)",
                clock.alpha()
            );
        }
        (steps, elapsed)
    }

    #[test]
    fn steps_do_not_depend_on_render_rate() {
        let total = Duration::from_millis(10_030);
        for render_hz in [25, 30, 60, 144, 240, 1000] {
            let (steps, elapsed) = steps_after(render_hz, total);
            assert_eq!(elapsed, total);
            assert_eq!(steps, 250, "render at {render_hz} Hz");
        }
    }

    #[test]
    fn long_frame_is_cut() {
        let mut clock = FixedStep::new(25);
        assert_eq!(clock.advance(Duration::from_secs(5)), 6);
    }
}
