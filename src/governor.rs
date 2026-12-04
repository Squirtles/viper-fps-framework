//! The adaptive quality governor: watches the frame rate against a target and steps the quality
//! tier down quickly when the game can't keep up, and back up slowly when there is headroom, with
//! hysteresis and a memory of tiers that recently failed (so it doesn't flip-flop).
//!
//! Tiers are indexes: 0 is the best looking (the game's own settings), higher is lighter.
//! Pure logic, unit-tested on the host.

/// What the governor wants after one evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Hold,
    /// Go one tier lighter (index + 1).
    Lighter,
    /// Go one tier prettier (index - 1).
    Prettier,
}

#[derive(Clone, Debug)]
pub struct Governor {
    pub target_fps: f32,
    /// The prettiest tier it may pick.
    pub best_tier: usize,
    /// The lightest tier it may pick.
    pub worst_tier: usize,
    /// Consecutive evaluations below target.
    low_streak: u32,
    /// Consecutive evaluations with headroom.
    high_streak: u32,
    last_change_ms: u64,
    /// A tier that failed soon after the governor moved up to it, and until when it is avoided.
    banned: Option<(usize, u64)>,
    /// When the governor last moved up, and to which tier.
    last_raise: Option<(usize, u64)>,
}

/// Evaluations below target before going lighter (one evaluation a second).
pub const DROP_AFTER: u32 = 3;
/// Evaluations with headroom before going prettier.
pub const RAISE_AFTER: u32 = 12;
/// Least time between two changes going lighter, ms.
pub const DROP_COOLDOWN_MS: u64 = 4_000;
/// Least time after any change before going prettier, ms.
pub const RAISE_COOLDOWN_MS: u64 = 15_000;
/// A tier that fails within this long after moving up to it is avoided ...
pub const FAIL_WINDOW_MS: u64 = 30_000;
/// ... for this long.
pub const BAN_MS: u64 = 120_000;

impl Governor {
    pub fn new(target_fps: f32, best_tier: usize, worst_tier: usize) -> Self {
        Self {
            target_fps,
            best_tier: best_tier.min(worst_tier),
            worst_tier: worst_tier.max(best_tier),
            low_streak: 0,
            high_streak: 0,
            last_change_ms: 0,
            banned: None,
            last_raise: None,
        }
    }

    pub fn reset(&mut self) {
        self.low_streak = 0;
        self.high_streak = 0;
    }

    /// One evaluation (about once a second) from the short-window average and 1% low FPS. `tier`
    /// is the tier in use now. Returns what to do; the caller applies it and the governor records
    /// the change itself.
    pub fn evaluate(&mut self, now_ms: u64, avg_fps: f32, low1_fps: f32, tier: usize) -> Decision {
        if !(self.target_fps > 0.0) || !(avg_fps > 0.0) {
            return Decision::Hold;
        }
        let t = self.target_fps;
        let struggling = avg_fps < t * 0.93 || low1_fps < t * 0.55;
        let headroom = avg_fps > t * 1.15 && low1_fps > t * 0.80;

        self.low_streak = if struggling { self.low_streak + 1 } else { 0 };
        self.high_streak = if headroom { self.high_streak + 1 } else { 0 };

        let since = now_ms.saturating_sub(self.last_change_ms);

        if self.low_streak >= DROP_AFTER && tier < self.worst_tier && since >= DROP_COOLDOWN_MS {
            // Did the tier we just climbed to fail quickly? Then avoid it for a while.
            if let Some((raised_to, at)) = self.last_raise {
                if raised_to == tier && now_ms.saturating_sub(at) < FAIL_WINDOW_MS {
                    self.banned = Some((tier, now_ms + BAN_MS));
                }
            }
            self.changed(now_ms);
            return Decision::Lighter;
        }

        if self.high_streak >= RAISE_AFTER && tier > self.best_tier && since >= RAISE_COOLDOWN_MS {
            let next = tier - 1;
            if let Some((b, until)) = self.banned {
                if now_ms < until && next <= b {
                    return Decision::Hold;
                }
                if now_ms >= until {
                    self.banned = None;
                }
            }
            self.changed(now_ms);
            self.last_raise = Some((next, now_ms));
            return Decision::Prettier;
        }

        Decision::Hold
    }

    fn changed(&mut self, now_ms: u64) {
        self.last_change_ms = now_ms;
        self.low_streak = 0;
        self.high_streak = 0;
    }

    /// The tier being avoided, if any (for the overlay).
    pub fn banned_tier(&self, now_ms: u64) -> Option<usize> {
        self.banned.filter(|&(_, until)| now_ms < until).map(|(t, _)| t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one evaluation a second from `t0`, applying decisions to `tier`.
    fn run(g: &mut Governor, tier: &mut usize, t0: u64, secs: u64, avg: f32, low: f32) -> u64 {
        let mut t = t0;
        for _ in 0..secs {
            t += 1000;
            match g.evaluate(t, avg, low, *tier) {
                Decision::Lighter => *tier += 1,
                Decision::Prettier => *tier -= 1,
                Decision::Hold => {}
            }
        }
        t
    }

    #[test]
    fn drops_fast_and_stops_at_the_floor() {
        let mut g = Governor::new(60.0, 0, 4);
        let mut tier = 0;
        let t = run(&mut g, &mut tier, 10_000, 3, 40.0, 30.0);
        assert_eq!(tier, 1, "after three bad seconds");
        run(&mut g, &mut tier, t, 60, 40.0, 30.0);
        assert_eq!(tier, 4, "all the way down, no further");
    }

    #[test]
    fn raises_slowly() {
        let mut g = Governor::new(60.0, 0, 4);
        let mut tier = 3;
        let t = run(&mut g, &mut tier, 100_000, 11, 90.0, 80.0);
        assert_eq!(tier, 3, "not yet");
        run(&mut g, &mut tier, t, 1, 90.0, 80.0);
        assert_eq!(tier, 2);
    }

    #[test]
    fn steady_on_target_holds() {
        let mut g = Governor::new(60.0, 0, 4);
        let mut tier = 2;
        run(&mut g, &mut tier, 0, 120, 61.0, 50.0);
        assert_eq!(tier, 2);
    }

    #[test]
    fn a_tier_that_fails_right_after_raising_is_avoided() {
        let mut g = Governor::new(60.0, 0, 4);
        let mut tier = 2;
        let t = run(&mut g, &mut tier, 100_000, 12, 90.0, 80.0);
        assert_eq!(tier, 1, "raised");
        let t = run(&mut g, &mut tier, t, 4, 45.0, 30.0);
        assert_eq!(tier, 2, "tier 1 failed quickly");
        assert_eq!(g.banned_tier(t), Some(1));
        let t = run(&mut g, &mut tier, t, 60, 90.0, 80.0);
        assert_eq!(tier, 2, "banned tier not retried yet");
        run(&mut g, &mut tier, t, 120, 90.0, 80.0);
        assert!(tier < 2, "retried after the ban");
    }

    #[test]
    fn respects_bounds() {
        let mut g = Governor::new(60.0, 1, 2);
        let mut tier = 1;
        run(&mut g, &mut tier, 0, 100, 20.0, 10.0);
        assert_eq!(tier, 2);
        run(&mut g, &mut tier, 200_000, 200, 200.0, 190.0);
        assert_eq!(tier, 1);
    }
}
