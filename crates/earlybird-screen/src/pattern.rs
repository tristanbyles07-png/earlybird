//! A made-up screen, for tests and test builds: colour bars with a white square moving across them, so there is
//! motion to encode and nothing private is ever captured.

/// The bars, as blue, green, red.
pub const BARS: [[u8; 3]; 8] =
    [[255, 255, 255], [0, 255, 255], [255, 255, 0], [0, 255, 0], [255, 0, 255], [0, 0, 255], [255, 0, 0], [0, 0, 0]];

pub struct Pattern {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red, alpha.
    pub pixels: Vec<u8>,
    square: u32,
}

impl Pattern {
    pub fn new(width: u32, height: u32) -> Self {
        let mut pattern = Self { width, height, pixels: vec![0; (width * height * 4) as usize], square: 0 };
        pattern.fill(0, 0, width, height, None);
        pattern
    }

    /// Moves the square on; `frame` counts from zero.
    pub fn draw(&mut self, frame: u64) {
        let side = (self.height / 8).max(2);
        let top = self.height / 4;
        let step = u64::from((self.width / 120).max(1));
        let left = (frame * step % u64::from((self.width - side).max(1))) as u32;
        self.fill(self.square, top, side, side, None);
        self.fill(left, top, side, side, Some([255, 255, 255]));
        self.square = left;
    }

    /// Paints a rectangle one colour, or back to the bars underneath.
    fn fill(&mut self, left: u32, top: u32, width: u32, height: u32, colour: Option<[u8; 3]>) {
        for y in top..(top + height).min(self.height) {
            for x in left..(left + width).min(self.width) {
                let colour = colour.unwrap_or(BARS[(x * 8 / self.width) as usize]);
                let at = ((y * self.width + x) * 4) as usize;
                self.pixels[at..at + 3].copy_from_slice(&colour);
                self.pixels[at + 3] = 255;
            }
        }
    }
}
