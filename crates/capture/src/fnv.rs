/// 32-bit FNV-1a, the hash `render` uses for frames, here over the bytes of a screen-order
/// frame (two pixels each), so its value differs from `render`'s, which takes a byte a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv(u32);

const START: u32 = 0x811c_9dc5;
const PRIME: u32 = 0x0100_0193;

impl Fnv {
    pub const fn new() -> Self {
        Self(START)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.byte(b);
        }
    }

    /// `n` bytes of `b`.
    pub fn repeat(&mut self, b: u8, n: usize) {
        for _ in 0..n {
            self.byte(b);
        }
    }

    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u32::from(b)).wrapping_mul(PRIME);
    }

    pub fn value(&self) -> u32 {
        self.0
    }
}

impl Default for Fnv {
    fn default() -> Self {
        Self::new()
    }
}
