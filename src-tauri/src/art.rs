//! Opens a picture and finds the artwork in it.

use crate::grid;
use image::{imageops, DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use serde::Serialize;
use std::io::Cursor;

/// How the artwork was separated from what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Cut {
    /// The picture already had a see-through background.
    Clear,
    /// A plain background was removed.
    Plain,
    /// The background is busy, so the whole picture is used.
    Whole,
}

/// Colours are 0 to 1 and already multiplied by their opacity.
pub type Px = [f32; 4];

pub struct Art {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
    pub cut: Cut,
    /// The plain background that was removed.
    pub behind: Option<[f32; 3]>,
    /// The untouched picture.
    pub whole: RgbaImage,
}

const MOST: u32 = 1024;

pub fn open(bytes: &[u8]) -> Result<Art, String> {
    let bad = |_| "This picture can't be opened. Try a PNG or JPG.".to_string();
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut im = DynamicImage::from_decoder(decoder).map_err(bad)?;
    im.apply_orientation(turn);
    if im.width() < 8 || im.height() < 8 {
        return Err("This picture is too small to use.".into());
    }
    let mut im = im.into_rgba8();
    for p in im.pixels_mut() {
        let a = p[3] as u32;
        (0..3).for_each(|c| p[c] = ((p[c] as u32 * a + 127) / 255) as u8);
    }
    let long = im.width().max(im.height());
    if long > MOST {
        let to = |v: u32| (v as u64 * MOST as u64 / long as u64).max(1) as u32;
        im = imageops::resize(&im, to(im.width()), to(im.height()), imageops::FilterType::CatmullRom);
    }
    let (w, h) = (im.width() as usize, im.height() as usize);
    let px: Vec<Px> = im.pixels().map(|p| p.0.map(|v| v as f32 / 255.0)).collect();
    for p in im.pixels_mut() {
        let a = p[3].max(1) as u32;
        (0..3).for_each(|c| p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8);
    }

    let clear = px.iter().filter(|p| p[3] < 0.5).count() as f32 / px.len() as f32;
    let seen = px.iter().any(|p| p[3] > 0.5);
    if !seen {
        return Err("This picture is completely see-through.".into());
    }
    if clear > 0.005 {
        let px = without_specks(px, w, h, 0.0004);
        return Ok(trim(px, w, h, Cut::Clear, None, im));
    }
    if let Some((px, bg)) = lift_off_plain(&px, w, h) {
        let px = without_specks(px, w, h, 0.002);
        return Ok(trim(px, w, h, Cut::Plain, Some(bg), im));
    }
    let r = w.min(h) as f32 * 0.07;
    let px = px.iter().enumerate().map(|(i, p)| {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        let (dx, dy) = ((r - x.min(w as f32 - x)).max(0.0), (r - y.min(h as f32 - y)).max(0.0));
        p.map(|v| v * (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0))
    });
    Ok(Art { w, h, px: px.collect(), cut: Cut::Whole, behind: None, whole: im })
}

/// Removes a plain background, starting from the edges so matching areas inside the art survive.
fn lift_off_plain(px: &[Px], w: usize, h: usize) -> Option<(Vec<Px>, [f32; 3])> {
    let edge: Vec<usize> = grid::border(w, h).collect();
    let mut bg = [0.0; 3];
    for (c, b) in bg.iter_mut().enumerate() {
        let mut v: Vec<f32> = edge.iter().map(|i| px[*i][c]).collect();
        v.sort_by(f32::total_cmp);
        *b = v[v.len() / 2];
    }
    let off: Vec<f32> = px.iter().map(|p| (0..3).map(|c| (p[c] - bg[c]).abs()).fold(0.0, f32::max)).collect();
    if edge.iter().filter(|i| off[**i] < 0.07).count() * 100 < edge.len() * 72 {
        return None;
    }
    let away = grid::flood(w, h, edge.iter().copied(), |i| off[i] < 0.11);
    let kept = away.iter().filter(|v| !**v).count() as f32 / away.len() as f32;
    if !(0.001..0.97).contains(&kept) {
        return None;
    }
    if let Some(one) = one_ink(px, &off, bg) {
        return Some((one, bg));
    }
    // Soften the cut: near the edge, opacity follows how far the colour has moved from the background.
    let kept_mask: Vec<bool> = away.iter().map(|v| !v).collect();
    let (to_art, to_bg) = (grid::distance(&kept_mask, w, h), grid::distance(&away, w, h));
    let mut out = vec![[0.0; 4]; w * h];
    grid::rows(&mut out, w, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            let i = y * w + x;
            if to_bg[i] > 2.5 {
                *o = [px[i][0], px[i][1], px[i][2], 1.0];
            } else if to_art[i] <= 1.5 {
                let mut best = i;
                for yy in y.saturating_sub(2)..=(y + 2).min(h - 1) {
                    for xx in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                        if off[yy * w + xx] > off[best] {
                            best = yy * w + xx;
                        }
                    }
                }
                let a = (off[i] / off[best].max(0.11)).clamp(0.0, 1.0);
                *o = [px[best][0] * a, px[best][1] * a, px[best][2] * a, a];
            }
        }
    });
    Some((out, bg))
}

/// Line art in a single colour. Every pixel is then just "how much ink", so gaps inside the drawing open up too.
fn one_ink(px: &[Px], off: &[f32], bg: [f32; 3]) -> Option<Vec<Px>> {
    let most = off.iter().copied().fold(0.0, f32::max);
    let (mut ink, mut n) = ([0.0f32; 3], 0.0f32);
    for (p, _) in px.iter().zip(off).filter(|(_, o)| **o > most * 0.85) {
        (0..3).for_each(|c| ink[c] += p[c]);
        n += 1.0;
    }
    let ink = ink.map(|v| v / n);
    let axis = [0, 1, 2].map(|c| ink[c] - bg[c]);
    let len2: f32 = axis.iter().map(|v| v * v).sum();
    if len2 < 0.15 {
        return None;
    }
    let (mut stray, mut some, mut half) = (0, 0, 0);
    let amount: Vec<f32> = px
        .iter()
        .map(|p| {
            let v = [0, 1, 2].map(|c| p[c] - bg[c]);
            let t = (0..3).map(|c| v[c] * axis[c]).sum::<f32>() / len2;
            let miss = (0..3).map(|c| (v[c] - t * axis[c]).powi(2)).sum::<f32>().sqrt();
            stray += (miss > 0.1) as usize;
            some += (t > 0.2) as usize;
            half += (t > 0.2 && t < 0.8) as usize;
            ((t - 0.06) / 0.88).clamp(0.0, 1.0)
        })
        .collect();
    (stray * 200 < px.len() && half * 100 < some * 35)
        .then(|| amount.iter().map(|a| [ink[0] * a, ink[1] * a, ink[2] * a, *a]).collect())
}

/// One stray dot in a corner is enough to ruin the outline, so tiny clumps are dropped.
fn without_specks(mut px: Vec<Px>, w: usize, h: usize, least: f32) -> Vec<Px> {
    let on: Vec<bool> = px.iter().map(|p| p[3] > 0.4).collect();
    let near = grid::distance(&on, w, h);
    let reach = w.max(h) as f32 * 0.008;
    let joined: Vec<bool> = near.iter().map(|d| *d <= reach).collect();
    let (id, n) = grid::pieces(&joined, w, h);
    let mut mass = vec![0usize; n + 1];
    id.iter().zip(&on).filter(|(_, on)| **on).for_each(|(i, _)| mass[*i as usize] += 1);
    let total: usize = mass.iter().sum();
    for (p, i) in px.iter_mut().zip(&id) {
        if (mass[*i as usize] as f32) < total as f32 * least {
            *p = [0.0; 4];
        }
    }
    px
}

/// Cuts away the empty space around the artwork.
fn trim(px: Vec<Px>, w: usize, h: usize, cut: Cut, behind: Option<[f32; 3]>, whole: RgbaImage) -> Art {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, p) in px.iter().enumerate().filter(|(_, p)| p[3] > 0.1) {
        let _ = p;
        (x0, x1) = (x0.min(i % w), x1.max(i % w));
        (y0, y1) = (y0.min(i / w), y1.max(i / w));
    }
    if x1 < x0 {
        (x0, y0, x1, y1) = (0, 0, w - 1, h - 1);
    }
    let (nw, nh) = (x1 - x0 + 1, y1 - y0 + 1);
    let px = (0..nw * nh).map(|i| px[(y0 + i / nw) * w + x0 + i % nw]).collect();
    Art { w: nw, h: nh, px, cut, behind, whole }
}
