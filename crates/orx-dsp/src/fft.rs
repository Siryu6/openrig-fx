//! Fast Fourier transforms of fixed power-of-two sizes.
//!
//! [`Fft`] is an iterative radix-2 complex transform; [`RealFft`] packs a
//! real signal of `n` samples into a complex one of `n/2` and untangles
//! the halves, so a real frame costs about half a complex transform. Both
//! precompute their twiddles and bit-reversal table in the constructor
//! (in `f64`, stored as `f32`) and then never allocate.
//!
//! Conventions: the forward transform is `X[k] = Σ x[j]·e^(-2πi·jk/n)`,
//! unscaled; the inverse divides by `n`, so `inverse(forward(x)) = x`. A
//! real frame of `n` samples has `n/2 + 1` bins, from DC to Nyquist (whose
//! imaginary parts are zero).

use crate::alloc;

/// A complex number in `f32`
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };

    #[inline]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    /// `r·e^(iθ)` with θ in turns
    #[inline]
    pub fn from_polar_turns(r: f32, turns: f32) -> Self {
        Self { re: r * crate::math::cos_turns(turns), im: r * crate::math::sin_turns(turns) }
    }

    #[inline]
    pub fn conj(self) -> Self {
        Self { re: self.re, im: -self.im }
    }

    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self { re: self.re + o.re, im: self.im + o.im }
    }

    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self { re: self.re - o.re, im: self.im - o.im }
    }

    #[inline]
    pub fn mul(self, o: Self) -> Self {
        Self { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self { re: self.re * s, im: self.im * s }
    }

    /// `|z|²`
    #[inline]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    /// `|z|`
    #[inline]
    pub fn norm(self) -> f32 {
        self.norm_sqr().sqrt()
    }

    /// Argument in turns, in [-0.5, 0.5]. Computed in `f64`: glibc 2.43
    /// versioned `atan2f` anew, which the OpenRig image (2.41) lacks.
    #[inline]
    pub fn arg_turns(self) -> f32 {
        (f64::from(self.im).atan2(f64::from(self.re)) * (1.0 / core::f64::consts::TAU)) as f32
    }
}

/// `e^(-2πi·k/n)` in `f64`, rounded to `f32`
fn twiddle(k: usize, n: usize) -> Complex {
    let a = -core::f64::consts::TAU * k as f64 / n as f64;
    Complex::new(a.cos() as f32, a.sin() as f32)
}

/// Complex FFT of a fixed power-of-two size
pub struct Fft {
    n: usize,
    /// `e^(-2πi·k/n)` for `k < n/2`
    twiddles: Box<[Complex]>,
    /// Bit-reversed index of each index
    bitrev: Box<[u32]>,
}

impl Fft {
    /// A transform of `n` points (rounded up to a power of two, at least 2)
    pub fn new(n: usize) -> Self {
        let n = n.max(2).next_power_of_two();
        let bits = n.trailing_zeros();
        Self {
            n,
            twiddles: alloc::from_fn(n / 2, |k| twiddle(k, n)),
            bitrev: alloc::from_fn(n, |i| (i as u32).reverse_bits() >> (32 - bits)),
        }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Forward transform in place. `x` shorter than [`Fft::len`] is left
    /// untouched.
    pub fn forward(&self, x: &mut [Complex]) {
        let n = self.n;
        let Some(x) = x.get_mut(..n) else {
            return;
        };
        for (i, j) in self.bitrev.iter().enumerate() {
            let j = *j as usize;
            if j > i {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let stride = n / len;
            for block in x.chunks_exact_mut(len) {
                let (lo, hi) = block.split_at_mut(half);
                for (k, (a, b)) in lo.iter_mut().zip(hi.iter_mut()).enumerate() {
                    let w = self.twiddles.get(k * stride).copied().unwrap_or(Complex::ZERO);
                    let t = b.mul(w);
                    *b = a.sub(t);
                    *a = a.add(t);
                }
            }
            len *= 2;
        }
    }

    /// Inverse transform in place, divided by the size
    pub fn inverse(&self, x: &mut [Complex]) {
        let Some(x) = x.get_mut(..self.n) else {
            return;
        };
        for z in x.iter_mut() {
            *z = z.conj();
        }
        self.forward(x);
        let s = 1.0 / self.n as f32;
        for z in x.iter_mut() {
            *z = z.conj().scale(s);
        }
    }
}

/// FFT of real frames of a fixed power-of-two size
pub struct RealFft {
    n: usize,
    half: Fft,
    /// `e^(-2πi·k/n)` for `k < n/2`
    twiddles: Box<[Complex]>,
    scratch: Box<[Complex]>,
}

impl RealFft {
    /// A transform of `n` real samples (rounded up to a power of two, at
    /// least 4)
    pub fn new(n: usize) -> Self {
        let n = n.max(4).next_power_of_two();
        Self {
            n,
            half: Fft::new(n / 2),
            twiddles: alloc::from_fn(n / 2, |k| twiddle(k, n)),
            scratch: alloc::filled(n / 2),
        }
    }

    /// Samples per frame
    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Bins of a frame: `n/2 + 1`
    pub fn bins(&self) -> usize {
        self.n / 2 + 1
    }

    /// Spectrum of `input` (`len()` samples) into `output` (`bins()`
    /// values). Shorter slices leave `output` untouched.
    pub fn forward(&mut self, input: &[f32], output: &mut [Complex]) {
        let m = self.n / 2;
        let (Some(input), Some(output)) = (input.get(..self.n), output.get_mut(..=m)) else {
            return;
        };
        for (z, [re, im]) in self.scratch.iter_mut().zip(input.as_chunks::<2>().0) {
            *z = Complex::new(*re, *im);
        }
        self.half.forward(&mut self.scratch);
        let z = &self.scratch;
        for (k, x) in output.iter_mut().enumerate() {
            let zk = z[k % m];
            let zm = z[(m - k) % m].conj();
            let even = zk.add(zm).scale(0.5);
            // (zk - zm) / 2i
            let d = zk.sub(zm);
            let odd = Complex::new(d.im * 0.5, -d.re * 0.5);
            let w = if k < m { self.twiddles[k] } else { Complex::new(-1.0, 0.0) };
            *x = even.add(w.mul(odd));
        }
    }

    /// Frame of `output` (`len()` samples) from the spectrum `input`
    /// (`bins()` values), divided by `len()`. The imaginary parts of DC
    /// and Nyquist are ignored. Shorter slices leave `output` untouched.
    pub fn inverse(&mut self, input: &[Complex], output: &mut [f32]) {
        let m = self.n / 2;
        let (Some(input), Some(output)) = (input.get(..=m), output.get_mut(..self.n)) else {
            return;
        };
        for (k, z) in self.scratch.iter_mut().enumerate() {
            let xk = input[k];
            let xm = input[m - k].conj();
            let even = xk.add(xm).scale(0.5);
            let odd = xk.sub(xm).mul(self.twiddles[k].conj()).scale(0.5);
            // even + i·odd
            *z = Complex::new(even.re - odd.im, even.im + odd.re);
        }
        // DC and Nyquist are real in a real signal's spectrum
        if let Some(z0) = self.scratch.first_mut() {
            let (dc, ny) = (input[0].re, input[m].re);
            *z0 = Complex::new(0.5 * (dc + ny), 0.5 * (dc - ny));
        }
        self.half.inverse(&mut self.scratch);
        for ([re, im], z) in output.as_chunks_mut::<2>().0.iter_mut().zip(self.scratch.iter()) {
            *re = z.re;
            *im = z.im;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::Rng;

    fn dft(x: &[f32]) -> Vec<(f64, f64)> {
        let n = x.len();
        (0..=n / 2)
            .map(|k| {
                x.iter().enumerate().fold((0.0, 0.0), |(re, im), (j, v)| {
                    let a = -core::f64::consts::TAU * (j * k) as f64 / n as f64;
                    (re + f64::from(*v) * a.cos(), im + f64::from(*v) * a.sin())
                })
            })
            .collect()
    }

    #[test]
    fn real_forward_matches_the_dft() {
        let mut rng = Rng::new(7);
        for n in [4, 8, 16, 64, 512] {
            let x: Vec<f32> = (0..n).map(|_| rng.bipolar()).collect();
            let mut fft = RealFft::new(n);
            let mut out = vec![Complex::ZERO; fft.bins()];
            fft.forward(&x, &mut out);
            for (k, (got, want)) in out.iter().zip(dft(&x)).enumerate() {
                let err = (f64::from(got.re) - want.0).hypot(f64::from(got.im) - want.1);
                assert!(err < 1e-4 * n as f64, "n {n} bin {k}: {got:?} against {want:?}");
            }
        }
    }

    #[test]
    fn inverse_undoes_forward() {
        let mut rng = Rng::new(3);
        for n in [4, 32, 4096] {
            let x: Vec<f32> = (0..n).map(|_| rng.bipolar()).collect();
            let mut fft = RealFft::new(n);
            let mut spec = vec![Complex::ZERO; fft.bins()];
            let mut back = vec![0.0; n];
            fft.forward(&x, &mut spec);
            fft.inverse(&spec, &mut back);
            let err = x.iter().zip(&back).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(err < 2e-6, "n {n}: {err:e}");
        }
    }

    #[test]
    fn a_bin_is_a_cosine() {
        let n = 64;
        let mut fft = RealFft::new(n);
        let mut spec = vec![Complex::ZERO; fft.bins()];
        // Bin 5 at n/2 with phase 0: a cosine of amplitude 1
        spec[5] = Complex::new(n as f32 / 2.0, 0.0);
        let mut out = vec![0.0; n];
        fft.inverse(&spec, &mut out);
        for (j, y) in out.iter().enumerate() {
            let want = (core::f64::consts::TAU * 5.0 * j as f64 / n as f64).cos();
            assert!((f64::from(*y) - want).abs() < 1e-6, "{j}");
        }
    }

    #[test]
    fn complex_round_trip() {
        let mut rng = Rng::new(9);
        let fft = Fft::new(256);
        let x: Vec<Complex> = (0..256).map(|_| Complex::new(rng.bipolar(), rng.bipolar())).collect();
        let mut y = x.clone();
        fft.forward(&mut y);
        fft.inverse(&mut y);
        let err = x.iter().zip(&y).map(|(a, b)| a.sub(*b).norm()).fold(0.0, f32::max);
        assert!(err < 1e-6, "{err:e}");
    }
}
