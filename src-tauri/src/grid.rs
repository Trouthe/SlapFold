//! Small image maths on flat, row-by-row grids.

/// Splits `out` into rows of `w` and fills them on every processor core.
pub fn rows<T: Send>(out: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let h = out.len() / w;
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    if h < 64 || cores == 1 {
        return out.chunks_mut(w).enumerate().for_each(|(y, row)| f(y, row));
    }
    let band = h.div_ceil(cores);
    std::thread::scope(|s| {
        for (i, part) in out.chunks_mut(band * w).enumerate() {
            let f = &f;
            s.spawn(move || part.chunks_mut(w).enumerate().for_each(|(y, row)| f(i * band + y, row)));
        }
    });
}

/// Distance in pixels from every pixel to the nearest one that is `true`.
/// Exact, in linear time (Felzenszwalb and Huttenlocher).
pub fn distance(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    const FAR: f32 = 1e6;
    let mut down = vec![FAR; w * h];
    for x in 0..w {
        let mut last = FAR;
        for y in 0..h {
            last = if on[y * w + x] { 0.0 } else { last + 1.0 };
            down[y * w + x] = last;
        }
        for y in (0..h).rev() {
            last = if on[y * w + x] { 0.0 } else { last + 1.0 };
            let d = &mut down[y * w + x];
            *d = d.min(last);
        }
    }
    let mut out = vec![0.0; w * h];
    rows(&mut out, w, |y, row| {
        let g: Vec<f32> = down[y * w..][..w].iter().map(|d| d.min(FAR) * d.min(FAR)).collect();
        let (mut at, mut from) = (vec![0usize; w], vec![0f32; w + 1]);
        let mut k = 0;
        from[0] = f32::NEG_INFINITY;
        from[1] = f32::INFINITY;
        for q in 1..w {
            loop {
                let p = at[k];
                let s = ((g[q] - g[p]) + (q * q) as f32 - (p * p) as f32) / (2 * (q - p)) as f32;
                if s > from[k] {
                    k += 1;
                    at[k] = q;
                    from[k] = s;
                    from[k + 1] = f32::INFINITY;
                    break;
                }
                if k == 0 {
                    at[0] = q;
                    break;
                }
                k -= 1;
            }
        }
        let mut k = 0;
        for (q, o) in row.iter_mut().enumerate() {
            while from[k + 1] < q as f32 {
                k += 1;
            }
            let dx = q as f32 - at[k] as f32;
            *o = (dx * dx + g[at[k]]).sqrt();
        }
    });
    out
}

pub fn shrink(on: &[bool], w: usize, h: usize, r: f32) -> Vec<bool> {
    let off: Vec<bool> = on.iter().map(|v| !v).collect();
    distance(&off, w, h).iter().map(|d| *d > r).collect()
}

/// Signed distance to the edge of a shape: positive inside, negative outside.
pub fn signed(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    let off: Vec<bool> = on.iter().map(|v| !v).collect();
    let (inside, outside) = (distance(&off, w, h), distance(on, w, h));
    inside.iter().zip(&outside).map(|(i, o)| if *i > 0.0 { i - 0.5 } else { 0.5 - o }).collect()
}

/// Gaussian blur. Edges repeat outwards.
pub fn blur(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as isize;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|x| *x /= sum);
    let mut mid = vec![0.0; w * h];
    rows(&mut mid, w, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            let at = |i: usize| (x as isize + i as isize - r).clamp(0, w as isize - 1) as usize;
            *o = k.iter().enumerate().map(|(i, k)| k * v[y * w + at(i)]).sum();
        }
    });
    let mut out = vec![0.0; w * h];
    rows(&mut out, w, |y, row| {
        for (i, k) in k.iter().enumerate() {
            let yy = (y as isize + i as isize - r).clamp(0, h as isize - 1) as usize;
            row.iter_mut().zip(&mid[yy * w..][..w]).for_each(|(o, m)| *o += k * m);
        }
    });
    out
}

/// Marks everything reachable from `start` through pixels that pass `ok`.
pub fn flood(w: usize, h: usize, start: impl Iterator<Item = usize>, ok: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut seen = vec![false; w * h];
    let mut todo: Vec<usize> = Vec::new();
    for i in start {
        if ok(i) && !seen[i] {
            seen[i] = true;
            todo.push(i);
        }
    }
    while let Some(i) = todo.pop() {
        let (x, y) = (i % w, i / w);
        let near = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
        for j in near.into_iter().flatten() {
            if !seen[j] && ok(j) {
                seen[j] = true;
                todo.push(j);
            }
        }
    }
    seen
}

/// Numbers each separate piece from 1. Returns the numbers and how many pieces there are.
pub fn pieces(on: &[bool], w: usize, h: usize) -> (Vec<u32>, usize) {
    let (mut id, mut n) = (vec![0u32; w * h], 0);
    let mut todo = Vec::new();
    for s in 0..w * h {
        if !on[s] || id[s] != 0 {
            continue;
        }
        n += 1;
        id[s] = n;
        todo.push(s);
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if on[j] && id[j] == 0 {
                        id[j] = n;
                        todo.push(j);
                    }
                }
            }
        }
    }
    (id, n as usize)
}

/// Every pixel on the outside edge of a grid.
pub fn border(w: usize, h: usize) -> impl Iterator<Item = usize> {
    (0..w).chain((h - 1) * w..h * w).chain((0..h).flat_map(move |y| [y * w, y * w + w - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_matches_a_slow_check() {
        let (w, h) = (37, 29);
        let on: Vec<bool> = (0..w * h).map(|i| (i * 7919) % 97 == 0).collect();
        let fast = distance(&on, w, h);
        for i in 0..w * h {
            let slow = (0..w * h)
                .filter(|j| on[*j])
                .map(|j| (((i % w) as f32 - (j % w) as f32).powi(2) + ((i / w) as f32 - (j / w) as f32).powi(2)).sqrt())
                .fold(f32::MAX, f32::min);
            assert!((fast[i] - slow).abs() < 0.01, "pixel {i}: {} should be {slow}", fast[i]);
        }
    }

    #[test]
    fn counts_pieces() {
        let on = [true, false, false, true, false, false, false, true, false, false, false, false].to_vec();
        assert_eq!(pieces(&on, 4, 3).1, 2);
    }
}
