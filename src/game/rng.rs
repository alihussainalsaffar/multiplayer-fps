//! A small deterministic random number generator.
//!
//! Shotgun pellets have to land in the same pattern on the server, which
//! decides the damage, and on every client, which draws the tracers. So the
//! server picks a seed per shot, sends it with the SHOT message, and both
//! sides feed it through this generator. `rand` would work too, but its output
//! is not guaranteed stable across versions, and this has to match bit for
//! bit between machines.

#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        // Zero is a fixed point of xorshift; nudge it off so every seed works.
        Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    /// xorshift64*: tiny, fast, and statistically fine for game use.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        // The top 24 bits fill an f32 mantissa exactly, so this never rounds
        // up to 1.0.
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in [low, high).
    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next_f32()
    }

    /// Uniform in 0..n. `n` must be > 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_sequence() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn different_seeds_diverge() {
        let mut a = Rng::new(1);
        let mut b = Rng::new(2);
        let same = (0..20).filter(|_| a.next_u64() == b.next_u64()).count();
        assert!(same < 2);
    }

    #[test]
    fn floats_stay_in_range_and_spread_out() {
        let mut rng = Rng::new(7);
        let mut low = 0;
        let mut high = 0;
        for _ in 0..10_000 {
            let v = rng.next_f32();
            assert!((0.0..1.0).contains(&v));
            if v < 0.5 {
                low += 1;
            } else {
                high += 1;
            }
        }
        // Roughly half each side: a broken generator would be lopsided.
        assert!((4_500..5_500).contains(&low), "{low} vs {high}");
    }

    #[test]
    fn a_zero_seed_still_produces_numbers() {
        let mut rng = Rng::new(0);
        assert_ne!(rng.next_u64(), 0);
    }
}
