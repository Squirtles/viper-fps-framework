//! Frame-time statistics: a ring buffer of frame times (milliseconds) and the numbers people
//! actually look at — average FPS, 1% / 0.1% lows, median, min/max, jitter, stutter share.
//!
//! Pure logic (no game calls), unit-tested on the host.

use alloc::vec::Vec;

/// Square root without `std` (Newton's method; plenty for statistics).
pub fn sqrt(x: f32) -> f32 {
    if !(x > 0.0) || !x.is_finite() {
        return 0.0;
    }
    let mut r = if x > 1.0 { x * 0.5 } else { 1.0 };
    for _ in 0..24 {
        let n = 0.5 * (r + x / r);
        if (n - r).abs() <= r * 1e-6 {
            return n;
        }
        r = n;
    }
    r
}

/// A summary of a set of frame times.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub samples: usize,
    /// Frames per second over the window: frames / time (the harmonic mean, not the mean of FPS).
    pub avg_fps: f32,
    pub avg_ms: f32,
    /// FPS of the slowest 1% of frames (1000 / mean of the worst 1% frame times).
    pub low1_fps: f32,
    /// FPS of the slowest 0.1% of frames.
    pub low01_fps: f32,
    pub median_ms: f32,
    pub p99_ms: f32,
    pub min_ms: f32,
    pub max_ms: f32,
    /// Standard deviation of frame times (frame pacing jitter).
    pub jitter_ms: f32,
    /// Share of frames that took more than twice the median, in percent.
    pub stutter_pct: f32,
}

/// A fixed-size ring of frame times.
pub struct FrameRing {
    buf: Vec<f32>,
    head: usize,
    len: usize,
    /// Every frame time ever pushed (not just the ones still in the ring).
    pub total: u64,
}

impl FrameRing {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.clamp(16, 1 << 16);
        let mut buf = Vec::with_capacity(capacity);
        buf.resize(capacity, 0.0);
        Self { buf, head: 0, len: 0, total: 0 }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub fn push(&mut self, ms: f32) {
        let cap = self.buf.len();
        self.buf[self.head] = ms;
        self.head = (self.head + 1) % cap;
        self.len = (self.len + 1).min(cap);
        self.total += 1;
    }

    /// The last `n` frame times, oldest first.
    pub fn recent(&self, n: usize) -> Vec<f32> {
        let n = n.min(self.len);
        let cap = self.buf.len();
        let start = (self.head + cap - n) % cap;
        (0..n).map(|i| self.buf[(start + i) % cap]).collect()
    }

    /// The most recent frame time.
    pub fn last(&self) -> Option<f32> {
        if self.len == 0 {
            None
        } else {
            Some(self.buf[(self.head + self.buf.len() - 1) % self.buf.len()])
        }
    }

    pub fn summary(&self) -> Summary {
        summarize(&self.recent(self.len))
    }
}

/// The mean of the largest `share` of `sorted` (ascending), at least one value.
fn worst_mean(sorted: &[f32], share: f32) -> f32 {
    let n = sorted.len();
    let k = ((n as f32 * share) as usize).max(1).min(n);
    let tail = &sorted[n - k..];
    tail.iter().sum::<f32>() / k as f32
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f32 * p + 0.5) as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn fps(ms: f32) -> f32 {
    if ms > 0.0 {
        1000.0 / ms
    } else {
        0.0
    }
}

/// Summarizes frame times (milliseconds), in any order.
pub fn summarize(frames: &[f32]) -> Summary {
    if frames.is_empty() {
        return Summary::default();
    }
    let mut s: Vec<f32> = frames.to_vec();
    s.sort_unstable_by(|a, b| a.total_cmp(b));
    let n = s.len() as f32;
    let total: f32 = s.iter().sum();
    let avg_ms = total / n;
    let var = s.iter().map(|&x| (x - avg_ms) * (x - avg_ms)).sum::<f32>() / n;
    let median = percentile(&s, 0.5);
    let stutters = s.iter().filter(|&&x| x > median * 2.0).count() as f32;
    Summary {
        samples: s.len(),
        avg_fps: fps(avg_ms),
        avg_ms,
        low1_fps: fps(worst_mean(&s, 0.01)),
        low01_fps: fps(worst_mean(&s, 0.001)),
        median_ms: median,
        p99_ms: percentile(&s, 0.99),
        min_ms: s[0],
        max_ms: s[s.len() - 1],
        jitter_ms: sqrt(var),
        stutter_pct: stutters * 100.0 / n,
    }
}

/// Exponential moving average of the frame time, for a steady "now" number.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ema {
    value: Option<f32>,
}

impl Ema {
    pub fn push(&mut self, x: f32, alpha: f32) -> f32 {
        let v = match self.value {
            None => x,
            Some(v) => v + (x - v) * alpha,
        };
        self.value = Some(v);
        v
    }

    pub fn get(&self) -> Option<f32> {
        self.value
    }

    pub fn reset(&mut self) {
        self.value = None;
    }
}

/// Whether a frame time read from the game is worth keeping: positive, finite, not a pause or a
/// load (those are not frames the player waited on in gameplay).
pub fn plausible(ms: f32) -> bool {
    ms.is_finite() && ms >= 0.5 && ms <= 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn sqrt_is_close() {
        for &x in &[0.0f32, 0.25, 1.0, 2.0, 9.0, 1234.5] {
            let r = sqrt(x);
            assert!((r * r - x).abs() <= x * 1e-4 + 1e-6, "{x} -> {r}");
        }
        assert_eq!(sqrt(-1.0), 0.0);
    }

    #[test]
    fn ring_wraps_and_keeps_order() {
        let mut r = FrameRing::new(16);
        for i in 0..40 {
            r.push(i as f32);
        }
        assert_eq!(r.len(), 16);
        assert_eq!(r.total, 40);
        assert_eq!(r.recent(3), vec![37.0, 38.0, 39.0]);
        assert_eq!(r.last(), Some(39.0));
        r.clear();
        assert!(r.is_empty());
        assert_eq!(r.last(), None);
    }

    #[test]
    fn steady_60() {
        let f = vec![16.666_666f32; 600];
        let s = summarize(&f);
        assert!((s.avg_fps - 60.0).abs() < 0.01);
        assert!((s.low1_fps - 60.0).abs() < 0.01);
        assert!(s.jitter_ms < 0.001);
        assert_eq!(s.stutter_pct, 0.0);
    }

    #[test]
    fn lows_catch_hitches() {
        let mut f = vec![10.0f32; 990];
        f.extend(vec![100.0f32; 10]); // 1% of frames at 100 ms
        let s = summarize(&f);
        assert!((s.low1_fps - 10.0).abs() < 0.01, "{s:?}");
        assert!((s.low01_fps - 10.0).abs() < 0.01);
        assert!((s.avg_ms - 10.9).abs() < 0.01);
        assert!((s.stutter_pct - 1.0).abs() < 0.01);
        assert_eq!(s.max_ms, 100.0);
        assert_eq!(s.min_ms, 10.0);
        assert_eq!(s.median_ms, 10.0);
    }

    #[test]
    fn plausibility() {
        assert!(plausible(16.6));
        assert!(!plausible(0.0));
        assert!(!plausible(f32::NAN));
        assert!(!plausible(5000.0));
    }

    #[test]
    fn ema_converges() {
        let mut e = Ema::default();
        assert_eq!(e.push(10.0, 0.5), 10.0);
        for _ in 0..40 {
            e.push(20.0, 0.5);
        }
        assert!((e.get().unwrap() - 20.0).abs() < 0.001);
    }
}
