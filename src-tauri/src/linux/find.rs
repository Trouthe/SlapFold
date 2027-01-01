//! Finds stickers in a picture of the desktop.
//!
//! File managers don't say where their icons are, and they tint an icon that is selected or under
//! the mouse. So this looks at which spots are brighter than others, which a tint doesn't change.

use crate::frames::{bgra, solid};
use image::RgbaImage;

/// From here on, two pictures are the same one apart from a tint. 1 is a perfect match.
pub const ALIKE: f32 = 0.88;

/// What to look for.
pub struct Mark {
    pub n: usize,
    solid: Vec<(usize, usize, [u8; 3])>,
    /// Two spots and a colour. In the sticker, the first is clearly brighter than the second.
    pairs: Vec<[(usize, usize, usize); 2]>,
}

impl Mark {
    pub fn new(icon: &RgbaImage, n: usize) -> Mark {
        let solid = solid(&bgra(icon, n), n);
        let mut all = Vec::new();
        let mut dice = 1u32;
        let mut roll = |n: usize| {
            dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
            (dice >> 16) as usize % n
        };
        for i in 0..if solid.is_empty() { 0 } else { 6000 } {
            let (a, b, c) = (solid[roll(solid.len())], solid[roll(solid.len())], i % 3);
            let more = a.2[c].saturating_sub(b.2[c]);
            // Very bright spots can't get much brighter, so they are the second choice.
            all.push(((more > 40 && a.2[c] < 200, more.min(40)), [(a.0, a.1, c), (b.0, b.1, c)]));
        }
        all.sort_by_key(|p| std::cmp::Reverse(p.0));
        Mark { n, solid, pairs: all.into_iter().take(24).map(|p| p.1).collect() }
    }

    /// How much the picture at this place looks like the sticker.
    pub fn likeness(&self, px: &[u8], w: usize, at: (usize, usize)) -> f32 {
        let (mut total, mut used) = (0.0, 0.0);
        for c in 0..3 {
            let (mut a, mut b, mut aa, mut bb, mut ab) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
            for (x, y, v) in &self.solid {
                let (p, q) = (v[c] as f64, px[((at.1 + y) * w + at.0 + x) * 4 + c] as f64);
                (a, b, aa, bb, ab) = (a + p, b + q, aa + p * p, bb + q * q, ab + p * q);
            }
            let n = self.solid.len() as f64;
            let (va, vb) = (n * aa - a * a, n * bb - b * b);
            // A colour that is the same everywhere says nothing.
            if va > n * n * 9.0 {
                used += 1.0;
                total += if vb > n * n { (n * ab - a * b) / (va * vb).sqrt() } else { 0.0 };
            }
        }
        if used > 0.0 { (total / used) as f32 } else { 0.0 }
    }

    /// Every place in the picture where the sticker is, with how sure that is.
    pub fn find(&self, px: &[u8], w: usize, h: usize) -> Vec<(f32, (usize, usize))> {
        let mut found: Vec<(f32, (usize, usize))> = Vec::new();
        let pairs: Vec<[usize; 2]> = self.pairs.iter().map(|p| p.map(|(x, y, c)| (y * w + x) * 4 + c)).collect();
        if pairs.is_empty() || w < self.n || h < self.n {
            return found;
        }
        for y in 0..=h - self.n {
            for x in 0..=w - self.n {
                let (o, mut wrong) = ((y * w + x) * 4, 0);
                let fits = pairs.iter().all(|[a, b]| {
                    wrong += (px[o + a] < px[o + b].saturating_add(4)) as u32;
                    wrong < 3
                });
                let like = if fits { self.likeness(px, w, (x, y)) } else { 0.0 };
                if like > ALIKE {
                    match found.iter_mut().find(|f| f.1 .0.abs_diff(x).max(f.1 .1.abs_diff(y)) < self.n / 2) {
                        Some(f) if f.0 < like => *f = (like, (x, y)),
                        Some(_) => {}
                        None => found.push((like, (x, y))),
                    }
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{named, Studio};

    fn sticker() -> RgbaImage {
        let (mut s, look) = (Studio::default(), named("foil").unwrap());
        s.open(include_bytes!("../../icons/icon.png")).unwrap();
        s.paint(&look, crate::look::FULL, 0.0).unwrap()
    }

    /// Draws an icon the way file managers do, after `tint` changed its colours.
    fn draw(screen: &mut [u8], w: usize, at: (usize, usize), icon: &[u8], n: usize, tint: impl Fn(u32, usize) -> u32) {
        for i in 0..n * n {
            let o = ((at.1 + i / n) * w + at.0 + i % n) * 4;
            let a = icon[i * 4 + 3] as u32;
            (0..3).for_each(|c| screen[o + c] = (tint(icon[i * 4 + c] as u32, c).min(a) + screen[o + c] as u32 * (255 - a) / 255) as u8);
        }
    }

    #[test]
    fn finds_stickers_even_when_they_are_tinted() {
        let (w, h, n) = (1280, 720, 48);
        let (foil, mut blue) = (sticker(), sticker());
        blue.pixels_mut().for_each(|p| p.0.swap(0, 2));
        let (foil_px, blue_px) = (bgra(&foil, n), bgra(&blue, n));
        let mut screen: Vec<u8> = (0..w * h * 4).map(|i| ((i % (w * 4)) / 23 + i / (w * 17) + i * 7919 % 31) as u8).collect();
        let plain = screen.clone();
        draw(&mut screen, w, (31, 77), &foil_px, n, |v, _| v);
        draw(&mut screen, w, (400, 301), &foil_px, n, |v, _| v + 24 + v / 8);
        draw(&mut screen, w, (900, 555), &foil_px, n, |v, c| v * [86, 165, 135][c] / 255);
        draw(&mut screen, w, (640, 100), &blue_px, n, |v, _| v);
        let clock = std::time::Instant::now();
        let mut at: Vec<_> = Mark::new(&foil, n).find(&screen, w, h).into_iter().filter(|f| f.0 > 0.9).map(|f| f.1).collect();
        println!("{:?} for one look", clock.elapsed());
        at.retain(|p| *p != (640, 100));
        assert_eq!(at, [(31, 77), (400, 301), (900, 555)]);
        // The right one of two similar stickers is the better match.
        let best = Mark::new(&blue, n).find(&screen, w, h).into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        assert_eq!(best.1, (640, 100));
        assert!(Mark::new(&foil, n).find(&plain, w, h).is_empty());
        assert!(Mark::new(&foil, 64).find(&screen, w, h).is_empty());
    }
}
