//! Pictures for the desktop players that draw every frame themselves, on Windows and Linux.

use crate::foil::{Foil, LOOP};
use image::{imageops, ImageBuffer, Rgba, RgbaImage};

/// Resizes a picture to `n` by `n`. Colours come back multiplied by their opacity, which keeps
/// see-through pixels from darkening the edges.
pub fn resize(im: &RgbaImage, n: usize) -> Vec<[f32; 4]> {
    let px = im.pixels().flat_map(|p| {
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
    });
    let im: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_raw(im.width(), im.height(), px.collect()).expect("the same size");
    let im = imageops::resize(&im, n as u32, n as u32, imageops::FilterType::CatmullRom);
    im.pixels().map(|p| [0, 1, 2, 3].map(|c| p[c].clamp(0.0, p[3].clamp(0.0, 1.0)))).collect()
}

/// A picture as Windows and Linux draw it: blue, green, red, opacity.
pub fn bgra(im: &RgbaImage, n: usize) -> Vec<u8> {
    resize(im, n).iter().flat_map(|p| [p[2], p[1], p[0], p[3]].map(|v| (v * 255.0 + 0.5) as u8)).collect()
}

/// Every frame of one foil, one after another.
pub struct Sheet {
    pub px: Vec<u8>,
    pub frames: usize,
}

impl Sheet {
    pub fn new(foil: &Foil, fps: u32, n: usize) -> Sheet {
        let frames = (LOOP * fps as f32) as usize;
        let painter = foil.painter();
        let mut px = Vec::with_capacity(frames * n * n * 4);
        for i in 0..frames {
            let frame = painter.frame(n, i as f32 / frames as f32);
            px.extend(frame.iter().flat_map(|c| [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0 + 0.5) as u8)));
        }
        Sheet { px, frames }
    }
}

/// A sticker with the foil taken out: what each pixel shows anyway, and how much foil it lets through.
pub struct Weave {
    base: Vec<u8>,
    foil: Vec<u16>,
}

impl Weave {
    /// All three layers have their colours multiplied by their opacity.
    pub fn new(under: &[u8], mask: &[u8], over: &[u8]) -> Weave {
        let n = under.len() / 4;
        let (mut base, mut foil) = (vec![0; n * 4], vec![0; n * 4]);
        for i in 0..n {
            let a = |l: &[u8]| l[i * 4 + 3] as f32 / 255.0;
            let clear = 1.0 - a(over);
            for c in i * 4..i * 4 + 4 {
                base[c] = (under[c] as f32 * (1.0 - a(mask)) * clear + over[c] as f32) as u8;
                foil[c] = (a(mask) * clear * 256.0 + 0.5) as u16;
            }
        }
        Weave { base, foil }
    }

    pub fn draw(&self, frame: &[u8], out: &mut [u8]) {
        for (((o, b), k), f) in out.iter_mut().zip(&self.base).zip(&self.foil).zip(frame) {
            *o = b.saturating_add(((*f as u32 * *k as u32 + 128) >> 8) as u8);
        }
    }
}

/// How different a piece of the screen is from a still icon, from 0 to 255. Only solid pixels count,
/// because the wallpaper shows through the rest.
pub fn gap(screen: &[u8], width: usize, at: (usize, usize), solid: &[(usize, usize, [u8; 3])]) -> f32 {
    let sum: u32 = solid
        .iter()
        .map(|(x, y, c)| {
            let i = ((at.1 + y) * width + at.0 + x) * 4;
            (0..3).map(|k| screen[i + k].abs_diff(c[k]) as u32).sum::<u32>()
        })
        .sum();
    sum as f32 / (solid.len().max(1) * 3) as f32
}

/// Up to about 400 solid pixels spread over a still icon.
pub fn solid(still: &[u8], n: usize) -> Vec<(usize, usize, [u8; 3])> {
    let all: Vec<_> = (0..n * n)
        .filter(|i| still[i * 4 + 3] == 255)
        .map(|i| (i % n, i / n, [still[i * 4], still[i * 4 + 1], still[i * 4 + 2]]))
        .collect();
    let step = (all.len() / 400).max(1);
    all.into_iter().step_by(step).collect()
}

/// Close enough to be the same picture.
#[cfg(windows)]
pub const SAME: f32 = 14.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{named, Studio};

    fn layers(n: usize) -> (Vec<u8>, Weave, Vec<u8>) {
        let (mut s, look) = (Studio::default(), named("foil").unwrap());
        s.open(include_bytes!("../icons/icon.png")).unwrap();
        let still = bgra(&s.paint(&look, crate::look::FULL, 0.0).unwrap(), n);
        let l = s.shape().unwrap().resized(256).layers(&look);
        let weave = Weave::new(&bgra(&l.under, n), &bgra(&l.mask, n), &bgra(&l.over, n));
        let mut out = vec![0; n * n * 4];
        weave.draw(&Sheet::new(&look.foil, 1, n).px[..n * n * 4], &mut out);
        (still, weave, out)
    }

    /// The moving sticker lies on top of the still one, so its first frame has to look the same.
    #[test]
    fn the_first_frame_matches_the_still_icon() {
        for n in [48, 96] {
            let (still, _, first) = layers(n);
            let gap = still.iter().zip(&first).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / still.len() as f32;
            assert!(gap < 2.5, "{gap} at {n}");
        }
    }

    #[test]
    fn finds_an_icon_on_a_busy_wallpaper() {
        let n = 48;
        let (still, _, _) = layers(n);
        let side = n * 2;
        let mut screen: Vec<u8> = (0..side * side * 4).map(|i| (i * 7919 % 251) as u8).collect();
        let to = (19, 31);
        for i in 0..n * n {
            let at = ((to.1 + i / n) * side + to.0 + i % n) * 4;
            let clear = 255 - still[i * 4 + 3] as u32;
            (0..3).for_each(|c| screen[at + c] = (still[i * 4 + c] as u32 + screen[at + c] as u32 * clear / 255) as u8);
        }
        let solid = solid(&still, n);
        let all = (0..=n).flat_map(|j| (0..=n).map(move |i| (i, j)));
        let best = all.map(|at| (gap(&screen, side, at, &solid), at)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        assert_eq!(best.1, to);
        assert!(best.0 < 1.0);
    }
}
