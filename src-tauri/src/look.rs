//! Turns artwork into a finished icon.

use crate::art::{Art, Px};
use crate::foil::{color, Foil, Painter};
use crate::grid;
use image::{imageops, ImageBuffer, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

/// Icons are drawn this many pixels wide and high.
pub const FULL: usize = 1024;
/// The sticker fits inside this, which leaves room for its shadow.
const FIT: f32 = 940.0;
/// Outlines are worked out at half size, on a grid with spare room around the icon.
const HALF: usize = FULL / 2;
const SPARE: usize = 128;
const GRID: usize = HALF + SPARE * 2;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Sticker,
    Foil,
    Original,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub kind: Kind,
    /// Space between the artwork and the sticker's edge, 0 to 100.
    pub padding: f32,
    /// Border colour such as `#ffffff`. Nothing means pick one that suits the artwork.
    pub border: Option<String>,
    pub foil: Foil,
}

impl Look {
    fn pad(&self) -> f32 {
        0.008 + self.padding.clamp(0.0, 100.0) / 100.0 * 0.13
    }
}

/// The artwork placed on a square, with its sticker outline.
pub struct Shape {
    n: usize,
    pad: f32,
    art: Vec<Px>,
    /// Distance from the outline in 1024-scale pixels. Positive is inside.
    edge: Vec<f32>,
    shadow: Vec<f32>,
    border: [f32; 3],
}

/// A shape split up for the desktop player, which slides the moving foil in between.
pub struct Layers {
    pub under: RgbaImage,
    pub mask: RgbaImage,
    pub over: RgbaImage,
}

type Float4 = ImageBuffer<Rgba<f32>, Vec<f32>>;

fn resize4(px: &[Px], w: usize, h: usize, nw: usize, nh: usize) -> Vec<Px> {
    let im: Float4 = ImageBuffer::from_raw(w as u32, h as u32, px.iter().flatten().copied().collect()).unwrap();
    let out = imageops::resize(&im, nw as u32, nh as u32, imageops::FilterType::CatmullRom);
    out.pixels().map(|p| {
        let a = p[3].clamp(0.0, 1.0);
        [p[0].clamp(0.0, a), p[1].clamp(0.0, a), p[2].clamp(0.0, a), a]
    }).collect()
}

/// Reads a grid between its pixels.
fn between(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = (x.clamp(0.0, w as f32 - 1.001), y.clamp(0.0, h as f32 - 1.001));
    let (i, fx, fy) = (y as usize * w + x as usize, x.fract(), y.fract());
    (v[i] * (1.0 - fx) + v[i + 1] * fx) * (1.0 - fy) + (v[i + w] * (1.0 - fx) + v[i + w + 1] * fx) * fy
}

fn light(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

impl Shape {
    pub fn new(art: &Art, look: &Look) -> Shape {
        let pad = look.pad();
        let long = FIT / (1.0 + 2.0 * pad);
        let k = long / art.w.max(art.h) as f32;
        let (w, h) = (((art.w as f32 * k) as usize).max(1), ((art.h as f32 * k) as usize).max(1));
        let placed = resize4(&art.px, art.w, art.h, w, h);

        // Outline: bridge the gaps between parts, pad, fill the holes, then smooth.
        let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
        let (ox, oy) = ((GRID - hw) / 2, (GRID - hh) / 2);
        let mut on = vec![false; GRID * GRID];
        for (i, p) in placed.iter().enumerate().filter(|(_, p)| p[3] > 0.4) {
            let _ = p;
            on[(oy + i / w / 2) * GRID + ox + i % w / 2] = true;
        }
        let half = long / 2.0;
        let near = grid::distance(&on, GRID, GRID);
        let mut shape = Vec::new();
        for close in [0.055, 0.09, 0.13, 0.18] {
            let grown: Vec<bool> = near.iter().map(|d| *d <= (close + pad) * half).collect();
            shape = grid::shrink(&grown, GRID, GRID, close * half);
            let outside = grid::flood(GRID, GRID, grid::border(GRID, GRID), |i| !shape[i]);
            shape = outside.iter().map(|v| !v).collect();
            if grid::pieces(&shape, GRID, GRID).1 <= 1 {
                break;
            }
        }
        let solid: Vec<f32> = shape.iter().map(|v| *v as u8 as f32).collect();
        let soft = grid::blur(&solid, GRID, GRID, (half * 0.013).max(1.0));
        let shape: Vec<bool> = soft.iter().map(|v| *v > 0.5).collect();
        let edge = grid::blur(&grid::signed(&shape, GRID, GRID), GRID, GRID, 0.8);

        // Centre the outline rather than the artwork, a touch high to balance the shadow.
        let (mut x0, mut y0, mut x1, mut y1) = (GRID, GRID, 0, 0);
        for i in (0..GRID * GRID).filter(|i| shape[*i]) {
            (x0, x1) = (x0.min(i % GRID), x1.max(i % GRID));
            (y0, y1) = (y0.min(i / GRID), y1.max(i / GRID));
        }
        let mid = |a: usize, b: usize| (a + b + 1) as isize - GRID as isize;
        let (sx, sy) = (mid(x0, x1), mid(y0, y1) + 6);
        let mut full = vec![0.0; FULL * FULL];
        grid::rows(&mut full, FULL, |y, row| {
            for (x, o) in row.iter_mut().enumerate() {
                let at = |v: usize, s: isize| (v as f32 + 0.5 + s as f32) / 2.0 - 0.5 + SPARE as f32;
                *o = between(&edge, GRID, GRID, at(x, sx), at(y, sy)) * 2.0;
            }
        });
        let mut art_px = vec![[0.0; 4]; FULL * FULL];
        let (ax, ay) = ((ox * 2) as isize - (SPARE * 2) as isize - sx, (oy * 2) as isize - (SPARE * 2) as isize - sy);
        for (i, p) in placed.iter().enumerate() {
            let (x, y) = ((i % w) as isize + ax, (i / w) as isize + ay);
            if (0..FULL as isize).contains(&x) && (0..FULL as isize).contains(&y) {
                art_px[y as usize * FULL + x as usize] = *p;
            }
        }

        // Shadow: 8 pixels down, blurred by 11, at 38%.
        let cover: Vec<f32> = (0..HALF * HALF)
            .map(|i| (full[(i / HALF * 2) * FULL + i % HALF * 2] + 0.5).clamp(0.0, 1.0))
            .collect();
        let cover = grid::blur(&cover, HALF, HALF, 5.5);
        let mut shadow = vec![0.0; FULL * FULL];
        grid::rows(&mut shadow, FULL, |y, row| {
            for (x, o) in row.iter_mut().enumerate() {
                *o = between(&cover, HALF, HALF, x as f32 / 2.0, (y as f32 - 8.0) / 2.0) * 0.38;
            }
        });
        let border = suits(art);
        Shape { n: FULL, pad, art: art_px, edge: full, shadow, border }
    }

    /// Only the padding changes the outline. Everything else is painted on afterwards.
    pub fn fits(&self, look: &Look) -> bool {
        self.pad == look.pad()
    }

    pub fn resized(&self, n: usize) -> Shape {
        // Resizing clips everything to between 0 and 1, so distances are squeezed into that range first.
        const RANGE: f32 = FULL as f32 * 2.0;
        let both: Vec<Px> = self.edge.iter().zip(&self.shadow).map(|(e, s)| [e / RANGE + 0.5, *s, 0.0, 1.0]).collect();
        let im: Float4 = ImageBuffer::from_raw(self.n as u32, self.n as u32, both.into_iter().flatten().collect()).unwrap();
        let im = imageops::resize(&im, n as u32, n as u32, imageops::FilterType::Triangle);
        Shape {
            n,
            pad: self.pad,
            art: resize4(&self.art, self.n, self.n, n, n),
            edge: im.pixels().map(|p| (p[0] - 0.5) * RANGE).collect(),
            shadow: im.pixels().map(|p| p[1]).collect(),
            border: self.border,
        }
    }

    fn cover(&self, i: usize, inset: f32) -> f32 {
        ((self.edge[i] - inset) * self.n as f32 / FULL as f32 + 0.5).clamp(0.0, 1.0)
    }

    fn border(&self, look: &Look) -> [f32; 3] {
        look.border.as_deref().and_then(color).unwrap_or(self.border)
    }

    /// Paints the icon. `t` is the point in the foil's loop, from 0 to 1.
    pub fn paint(&self, look: &Look, painter: Option<&Painter>, t: f32) -> RgbaImage {
        let n = self.n;
        let border = self.border(look);
        let foil = painter.filter(|_| look.kind == Kind::Foil).map(|p| p.frame(n, t));
        let rim = look.foil.rim();
        let mut out = vec![0u8; n * n * 4];
        grid::rows(&mut out, n * 4, |y, row| {
            for (x, o) in row.chunks_exact_mut(4).enumerate() {
                let i = y * n + x;
                let (cover, art, shade) = (self.cover(i, 0.0), self.art[i], self.shadow[i]);
                let mut base = border;
                if let Some(f) = &foil {
                    let inner = self.cover(i, rim);
                    (0..3).for_each(|c| base[c] += (f[i][c] - base[c]) * inner);
                }
                let a = cover + shade * (1.0 - cover);
                let c = [0, 1, 2].map(|c| (base[c] * (1.0 - art[3]) + art[c]) * cover);
                store(o, c, a);
            }
        });
        RgbaImage::from_raw(n as u32, n as u32, out).unwrap()
    }

    pub fn layers(&self, look: &Look) -> Layers {
        let n = self.n;
        let border = self.border(look);
        let rim = look.foil.rim();
        let make = |f: &(dyn Fn(usize) -> ([f32; 3], f32) + Sync)| {
            let mut out = vec![0u8; n * n * 4];
            grid::rows(&mut out, n * 4, |y, row| {
                for (x, o) in row.chunks_exact_mut(4).enumerate() {
                    let (c, a) = f(y * n + x);
                    store(o, c, a);
                }
            });
            RgbaImage::from_raw(n as u32, n as u32, out).unwrap()
        };
        Layers {
            under: make(&|i| {
                let c = self.cover(i, 0.0);
                (border.map(|b| b * c), c + self.shadow[i] * (1.0 - c))
            }),
            mask: make(&|i| ([0.0; 3], self.cover(i, rim))),
            over: make(&|i| {
                let (c, p) = (self.cover(i, 0.0), self.art[i]);
                ([p[0] * c, p[1] * c, p[2] * c], p[3] * c)
            }),
        }
    }
}

/// Writes a colour that is multiplied by its opacity as an ordinary pixel.
fn store(o: &mut [u8], c: [f32; 3], a: f32) {
    let k = 255.0 / a.max(1e-4);
    (0..3).for_each(|i| o[i] = (c[i] * k + 0.5).clamp(0.0, 255.0) as u8);
    o[3] = (a * 255.0 + 0.5) as u8;
}

/// White, unless the artwork is so light that it would disappear into it.
fn suits(art: &Art) -> [f32; 3] {
    let (mut c, mut n) = ([0.0; 3], 0.0);
    for p in art.px.iter().filter(|p| p[3] > 0.5) {
        (0..3).for_each(|i| c[i] += p[i]);
        n += p[3];
    }
    let pale = art.px.iter().filter(|p| p[3] > 0.5 && light([p[0], p[1], p[2]]) / p[3] > 0.82).count() as f32;
    if n == 0.0 || pale / n < 0.7 || art.cut == crate::art::Cut::Whole {
        return [1.0; 3];
    }
    art.behind.filter(|b| light(*b) < 0.6).unwrap_or([0.063, 0.075, 0.169])
}

/// The picture as it is, fitted into a square.
pub fn original(whole: &RgbaImage, n: usize) -> RgbaImage {
    let (w, h) = whole.dimensions();
    let k = n as f32 / w.max(h) as f32;
    let to = |v: u32| ((v as f32 * k).round() as u32).clamp(1, n as u32);
    let small = imageops::resize(whole, to(w), to(h), imageops::FilterType::CatmullRom);
    let mut out = RgbaImage::new(n as u32, n as u32);
    imageops::overlay(&mut out, &small, (n as u32 - small.width()) as i64 / 2, (n as u32 - small.height()) as i64 / 2);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::named;

    fn made(name: &str) -> (Shape, Look) {
        let art = crate::art::open(include_bytes!("../icons/icon.png")).unwrap();
        let look = named(name).unwrap();
        (Shape::new(&art, &look), look)
    }

    fn gap(a: &RgbaImage, b: &RgbaImage) -> f32 {
        let mul = |p: &Rgba<u8>, c: usize| if c == 3 { p[3] as f32 } else { p[c] as f32 * p[3] as f32 / 255.0 };
        let sum: f32 = a.pixels().zip(b.pixels()).map(|(a, b)| (0..4).map(|c| (mul(a, c) - mul(b, c)).abs()).sum::<f32>()).sum();
        sum / (a.width() * a.height() * 4) as f32
    }

    #[test]
    fn small_previews_match_the_real_icon() {
        let (shape, look) = made("sticker");
        let real = imageops::resize(&shape.paint(&look, None, 0.0), 128, 128, imageops::FilterType::Triangle);
        assert!(gap(&real, &shape.resized(128).paint(&look, None, 0.0)) < 1.5);
    }

    /// The desktop player stacks these layers, so together they must look like the still icon below them.
    #[test]
    fn stacked_layers_match_the_still_icon() {
        let (shape, look) = made("foil");
        let (shape, painter, n) = (shape.resized(256), look.foil.painter(), 256);
        let (l, foil) = (shape.layers(&look), painter.frame(n, 0.0));
        let mut stack = l.under.clone();
        let middle = RgbaImage::from_fn(n as u32, n as u32, |x, y| {
            let c = foil[y as usize * n + x as usize].map(|c| (c * 255.0) as u8);
            Rgba([c[0], c[1], c[2], l.mask.get_pixel(x, y)[3]])
        });
        imageops::overlay(&mut stack, &middle, 0, 0);
        imageops::overlay(&mut stack, &l.over, 0, 0);
        assert!(gap(&stack, &shape.paint(&look, Some(&painter), 0.0)) < 1.0);
    }

    #[test]
    fn nothing_touches_the_edge() {
        let (shape, look) = made("sticker");
        let icon = shape.paint(&look, None, 0.0);
        assert!(grid::border(FULL, FULL).all(|i| icon.get_pixel((i % FULL) as u32, (i / FULL) as u32)[3] < 12));
    }
}
