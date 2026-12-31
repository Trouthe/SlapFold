//! Holographic foil that loops without a visible join.
//!
//! The foil knows nothing about the picture it sits behind. That is what lets the desktop
//! player keep one set of frames for every folder that uses the same foil.

use crate::grid;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Seconds for one full loop.
pub const LOOP: f32 = 8.0;

/// Everything except `colors` and `seed` runs from 0 to 100.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Foil {
    pub colors: Vec<String>,
    pub seed: u32,
    pub shift: f32,
    pub wave: f32,
    pub swirl: f32,
    pub angle: f32,
    pub shine: f32,
    pub glitter: f32,
    pub edge: f32,
}

struct Wave {
    x: f32,
    y: f32,
    start: f32,
    size: f32,
    turns: f32,
}

struct Spark {
    x: f32,
    y: f32,
    size: f32,
    turns: f32,
    start: f32,
}

pub struct Painter {
    ramp: Vec<[f32; 3]>,
    waves: Vec<Wave>,
    sparks: Vec<Spark>,
    dir: (f32, f32),
    swirl: f32,
    shift: f32,
    shine: f32,
    glitter: f32,
}

/// A small, repeatable random number source (mulberry32), so a seed always gives the same foil.
fn random(mut s: u32) -> impl FnMut() -> f32 {
    move || {
        s = s.wrapping_add(0x6D2B79F5);
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        (t ^ (t >> 14)) as f32 / 4294967296.0
    }
}

pub fn color(hex: &str) -> Option<[f32; 3]> {
    let v = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok().filter(|_| hex.len() == 7)?;
    Some([v >> 16, v >> 8 & 255, v & 255].map(|c| c as f32 / 255.0))
}

impl Foil {
    /// How far the white rim reaches in from the outline, in 1024-scale pixels.
    pub fn rim(&self) -> f32 {
        self.edge * 0.55
    }

    pub fn painter(&self) -> Painter {
        let mut colors: Vec<[f32; 3]> = self.colors.iter().filter_map(|c| color(c)).collect();
        if colors.is_empty() {
            colors.push([0.8; 3]);
        }
        let n = colors.len();
        let ramp = (0..1024).map(|i| {
            let k = i as f32 / 1024.0 * n as f32;
            let (a, t) = (k as usize, k.fract());
            let t = t * t * (3.0 - 2.0 * t);
            [0, 1, 2].map(|c| colors[a % n][c] * (1.0 - t) + colors[(a + 1) % n][c] * t)
        });
        let mut r = random(self.seed);
        let waves = (0..7).map(|i| {
            let f = if i < 3 { 1.1 } else if i < 5 { 2.4 } else { 4.6 } * (0.7 + 0.6 * r());
            let a = r() * TAU;
            Wave {
                x: a.cos() * f * TAU,
                y: a.sin() * f * TAU,
                start: r() * TAU,
                size: if i < 3 { 0.3 } else if i < 5 { 0.12 } else { 0.045 },
                turns: [1.0, -1.0, 1.0, -2.0, 1.0, 2.0, -1.0][i],
            }
        });
        let waves = waves.collect();
        let sparks = (0..420)
            .map(|_| Spark { x: r(), y: r(), size: r().powi(2), turns: 1.0 + (r() * 3.0).floor().min(2.0), start: r() })
            .collect();
        let (a, len) = (self.angle / 100.0 * TAU / 2.0, 0.18 + self.wave / 100.0 * 0.85);
        Painter {
            ramp: ramp.collect(),
            waves,
            sparks,
            dir: (a.cos() / len, a.sin() / len),
            swirl: self.swirl / 100.0 * 1.25,
            shift: self.shift / 100.0,
            shine: self.shine / 100.0 * 1.2,
            glitter: self.glitter / 50.0,
        }
    }
}

impl Painter {
    /// One frame, `n` by `n`. `t` runs from 0 to 1 over the loop, and 1 looks exactly like 0.
    pub fn frame(&self, n: usize, t: f32) -> Vec<[f32; 3]> {
        let mut out = vec![[0.0f32; 3]; n * n];
        let step = 1.0 / n as f32;
        grid::rows(&mut out, n, |y, row| {
            let v = (y as f32 + 0.5) * step;
            // Working wave by wave lets the compiler do several pixels at once.
            let mut q = vec![0.0f32; n];
            for w in &self.waves {
                let base = w.y * v + w.start + TAU * w.turns * t;
                for (x, q) in q.iter_mut().enumerate() {
                    *q += w.size * wave(w.x * (x as f32 + 0.5) * step + base + *q * 2.2);
                }
            }
            for (x, (o, q)) in row.iter_mut().zip(&q).enumerate() {
                let p = (x as f32 + 0.5) * step * self.dir.0 + v * self.dir.1 + q * self.swirl + self.shift + t;
                let c = self.ramp[((p - p.floor()) * 1024.0) as usize & 1023];
                let bright = (0.5 + 0.5 * wave(TAU * (p * 2.0 + 0.45))).powi(6) * self.shine;
                let dark = (0.5 + 0.5 * wave(TAU * (p * 2.0 + 0.9))).powi(4) * 0.16;
                *o = c.map(|c| {
                    let c = c * (1.0 - dark);
                    c + (1.0 - c) * bright.min(1.0)
                });
            }
        });
        if self.glitter > 0.0 {
            self.sprinkle(&mut out, n, t);
        }
        out
    }

    fn sprinkle(&self, out: &mut [[f32; 3]], n: usize, t: f32) {
        for s in &self.sparks {
            let on = wave(TAU * (s.turns * t + s.start)).max(0.0).powi(2) * s.size * self.glitter;
            // Sparks smaller than a pixel get dimmer instead of vanishing between pixels.
            let want = n as f32 / 512.0 * (1.0 + 2.2 * s.size);
            let r = want.max(0.75);
            let on = on * (want / r).powi(2);
            if on < 0.01 {
                continue;
            }
            let (cx, cy, reach) = (s.x * n as f32, s.y * n as f32, r * 2.6);
            let span = |c: f32| (c - reach).max(0.0) as usize..((c + reach) as usize + 1).min(n);
            for y in span(cy) {
                for x in span(cx) {
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let k = (on * (-(dx * dx + dy * dy) / (r * r)).exp()).min(1.0);
                    out[y * n + x].iter_mut().for_each(|c| *c += (1.0 - *c) * k);
                }
            }
        }
    }
}

/// Sine, close enough for colour and several times faster than the exact one.
#[inline(always)]
fn wave(x: f32) -> f32 {
    let k = x * (1.0 / TAU);
    let k = k - (k + 0.5).floor();
    let y = k * (8.0 - 16.0 * k.abs());
    y * (0.775 + 0.225 * y.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn rainbow() -> Foil {
        let colors = ["#ff5fa0", "#ffb84d", "#f4f36a", "#5df2a0", "#4fc3ff", "#a878ff"].map(String::from).to_vec();
        Foil { colors, seed: 7, shift: 10.0, wave: 52.0, swirl: 46.0, angle: 58.0, shine: 60.0, glitter: 45.0, edge: 26.0 }
    }

    #[test]
    fn the_fast_sine_is_close() {
        for i in -2000..2000 {
            let x = i as f32 * 0.013;
            assert!((wave(x) - x.sin()).abs() < 0.002, "at {x}");
        }
    }

    #[test]
    fn the_loop_has_no_visible_join() {
        let p = rainbow().painter();
        let gap = |a: f32, b: f32| {
            let (a, b) = (p.frame(96, a), p.frame(96, b));
            a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32
        };
        assert!(gap(0.0, 1.0) < 0.002);
        assert!(gap(191.0 / 192.0, 0.0) < gap(0.25, 0.25 + 1.0 / 192.0) * 2.0);
    }
}
