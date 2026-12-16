use std::f64::consts::PI;

/// Deterministic PCG32 / XSH-RR style PRNG + normal / exponential draws, mirroring Go `quant.Rng`.
pub struct Rng {
    state: u64,
    inc: u64,
    spare: Option<f64>,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Self {
            state: 0,
            inc: ((seed ^ 0x9e37_79b9_7f4a_7c15) << 1) | 1,
            spare: None,
        };
        let _ = r.next_u32();
        r.state = r.state.wrapping_add(seed);
        let _ = r.next_u32();
        r
    }

    pub fn next_u32(&mut self) -> u32 {
        let oldstate = self.state;
        self.state = oldstate
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(self.inc);
        let xorshifted = (((oldstate >> 18) ^ oldstate) >> 27) as u32;
        let rot = (oldstate >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    pub fn next_u64(&mut self) -> u64 {
        ((self.next_u32() as u64) << 32) | (self.next_u32() as u64)
    }

    /// Uniform in [0, 1).
    pub fn float64(&mut self) -> f64 {
        const INV_53: f64 = 1.0 / ((1u64 << 53) as f64);
        ((self.next_u64() >> 11) as f64) * INV_53
    }

    pub fn intn(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % n
    }

    /// Standard normal N(0, 1) via Box-Muller transform.
    pub fn norm_float64(&mut self) -> f64 {
        if let Some(s) = self.spare.take() {
            return s;
        }
        let u1 = self.float64().max(1e-15);
        let u2 = self.float64();
        let r = (-2.0 * u1.ln()).sqrt();
        let theta = 2.0 * PI * u2;
        let (s, c) = theta.sin_cos();
        self.spare = Some(r * s);
        r * c
    }
}
