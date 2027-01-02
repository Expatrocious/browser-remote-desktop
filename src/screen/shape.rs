//! Which of the theme's pointers is on the screen? The window manager says when it changed, but the picture it hands out
//! is empty. So we look at the small piece of the screen around the pointer, once with it and once without, and see which
//! picture of the theme explains the difference. What the page gets is the theme's own picture in a size that is sharp on
//! a phone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub struct Shape {
    /// the same number for the same picture; 0: the desktop shows no pointer at the moment
    pub id: u32,
    pub w: u32,
    pub h: u32,
    /// the point that counts
    pub hot: (i32, i32),
    /// how many pixels of it stand for the size pointers usually have
    pub nominal: u32,
    /// it is the one over text: a click there is a click into something to write in, or to read
    pub text: bool,
    pub rgba: Vec<u8>,
}

impl Shape {
    pub fn hidden() -> Shape {
        Shape { id: 0, w: 0, h: 0, hot: (0, 0), nominal: 1, text: false, rgba: Vec::new() }
    }

    fn new(w: u32, h: u32, hot: (i32, i32), nominal: u32, rgba: Vec<u8>) -> Shape {
        let mut id = 0x811c_9dc5u32;
        let mut add = |b: u8| id = (id ^ b as u32).wrapping_mul(0x0100_0193);
        [w, h, hot.0 as u32, hot.1 as u32, nominal].iter().flat_map(|v| v.to_le_bytes()).for_each(&mut add);
        rgba.iter().for_each(|b| add(*b));
        Shape { id: id.max(1), w, h, hot, nominal, text: false, rgba }
    }

    pub fn png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.w == 0 {
            return out;
        }
        let mut e = png::Encoder::new(&mut out, self.w, self.h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        if let Ok(mut w) = e.write_header() {
            let _ = w.write_image_data(&self.rgba);
        }
        out
    }
}

/// One picture of an Xcursor file: colours multiplied with their transparency, as blue, green, red, alpha.
struct Image {
    w: usize,
    h: usize,
    hot: (u32, u32),
    px: Vec<[u8; 4]>,
}

/// All pictures of an Xcursor file by their nominal size; several of one size are an animation.
fn read(data: &[u8]) -> HashMap<u32, Vec<Image>> {
    let u = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
    let mut all: HashMap<u32, Vec<Image>> = HashMap::new();
    if data.get(..4) != Some(b"Xcur") {
        return all;
    }
    for i in 0..u(12).unwrap_or(0).min(1024) as usize {
        let at = 16 + 12 * i;
        let (Some(kind), Some(size), Some(pos)) = (u(at), u(at + 4), u(at + 8)) else { break };
        let pos = pos as usize;
        if kind != 0xfffd_0002 || pos > data.len() {
            continue;
        }
        let (Some(w), Some(h), Some(x), Some(y)) = (u(pos + 16), u(pos + 20), u(pos + 24), u(pos + 28)) else { continue };
        if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
            continue;
        }
        let Some(px) = data.get(pos + 36..pos + 36 + (w * h * 4) as usize) else { continue };
        all.entry(size).or_default().push(Image { w: w as usize, h: h as usize, hot: (x, y), px: px.as_chunks::<4>().0.to_vec() });
    }
    all
}

/// The folder with a theme's pointers, going on to the themes it is built on.
fn folder(places: &[PathBuf], theme: &str, depth: u8) -> Option<PathBuf> {
    if let Some(p) = places.iter().map(|p| p.join(theme).join("cursors")).find(|p| p.is_dir()) {
        return Some(p);
    }
    if depth > 4 {
        return None;
    }
    places.iter().filter_map(|p| std::fs::read_to_string(p.join(theme).join("index.theme")).ok()).find_map(|t| {
        let line = t.lines().find_map(|l| l.trim().strip_prefix("Inherits")?.trim_start().strip_prefix('='))?;
        line.split(',').map(str::trim).filter(|n| !n.is_empty()).find_map(|n| folder(places, n, depth + 1))
    })
}

/// A picture as it comes to lie on the screen.
struct Drawn {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
    /// how much of it hides what is behind it
    solid: usize,
    /// from where to where there is something to be seen
    from: (i32, i32),
    to: (i32, i32),
}

fn draw(i: &Image, f: f32) -> Drawn {
    let (w, h) = (((i.w as f32 * f).round() as usize).max(1), ((i.h as f32 * f).round() as usize).max(1));
    let line = |n: usize, from: usize| -> Vec<(usize, usize, f32)> {
        (0..n).map(|k| {
            let at = ((k as f32 + 0.5) * from as f32 / n as f32 - 0.5).clamp(0.0, from as f32 - 1.0);
            (at as usize, (at as usize + 1).min(from - 1), at.fract())
        }).collect()
    };
    let (xs, ys) = (line(w, i.w), line(h, i.h));
    let mut px = Vec::with_capacity(w * h);
    for &(y0, y1, fy) in &ys {
        for &(x0, x1, fx) in &xs {
            let p = |x: usize, y: usize, c: usize| i.px[y * i.w + x][c] as f32;
            px.push(std::array::from_fn(|c| {
                let (a, b) = (p(x0, y0, c) + (p(x1, y0, c) - p(x0, y0, c)) * fx, p(x0, y1, c) + (p(x1, y1, c) - p(x0, y1, c)) * fx);
                a + (b - a) * fy
            }));
        }
    }
    let solid = px.iter().filter(|p: &&[f32; 4]| p[3] > 250.0).count();
    let (from, to) = bounds(w, px.iter().map(|p| p[3] > 24.0)).unwrap_or_default();
    Drawn { w, h, px, solid, from, to }
}

/// The first and the last column and row in which something is.
fn bounds(w: usize, on: impl Iterator<Item = bool>) -> Option<((i32, i32), (i32, i32))> {
    let mut b: Option<((i32, i32), (i32, i32))> = None;
    for (i, _) in on.enumerate().filter(|(_, on)| *on) {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        b = Some(b.map_or(((x, y), (x, y)), |(f, t)| ((f.0.min(x), f.1.min(y)), (t.0.max(x), t.1.max(y)))));
    }
    b
}

struct Known {
    shape: Arc<Shape>,
    /// every step of it if it moves, with the point that counts (on the desktop's scale of 1)
    steps: Vec<(Drawn, (f32, f32))>,
}

/// A piece of the screen: blue, green, red and a byte that means nothing.
pub struct Piece<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a [[u8; 4]],
}

#[derive(Debug)]
pub enum Found {
    Shape(Arc<Shape>),
    /// nothing is painted there: the desktop hides it, or the piece shows it both times
    Nothing,
    /// something else changed there meanwhile: look again
    Unsure,
}

pub struct Theme {
    known: Vec<Known>,
    size: f32,
    scale: f32,
}

/// Colours that differ by this much together are not the same.
const DIFFERENT: f32 = 14.0;
/// As much of a difference may stay without an explanation.
const GOOD: f32 = 0.2;
/// So much the colours may be off where there is nothing to compare with.
const CLOSE: f32 = 4.0;

impl Theme {
    pub fn usual_places(home: &Path) -> Vec<PathBuf> {
        vec![home.join(".local/share/icons"), home.join(".icons"), "/usr/share/icons".into()]
    }

    /// The pointers of a theme as the window manager paints them: `size` units large on a monitor of this scale.
    pub fn load(places: &[PathBuf], theme: &str, size: u32, scale: f32) -> Theme {
        let mut all = Theme { known: Vec::new(), size: size as f32, scale };
        let Some(dir) = folder(places, theme, 0).or_else(|| folder(places, "Adwaita", 0)) else { return all };
        let over_text: Vec<PathBuf> = ["text", "xterm", "ibeam"].iter().filter_map(|n| dir.join(n).canonicalize().ok()).collect();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()?.path().canonicalize().ok()).collect();
        files.sort();
        files.dedup();
        let target = size as f32 * scale;
        for f in files {
            let sizes = std::fs::read(&f).map(|d| read(&d)).unwrap_or_default();
            // the smallest that is large enough, or the largest there is
            let pick = |least: f32| sizes.keys().filter(|s| **s as f32 >= least).min().or(sizes.keys().max()).copied();
            let (Some(near), Some(sharp)) = (pick(target), pick(size as f32 * 3.0)) else { continue };
            let steps: Vec<_> = sizes[&near].iter().take(64).map(|i| {
                let unit = size as f32 / near as f32;
                (draw(i, target / near as f32), (i.hot.0 as f32 * unit, i.hot.1 as f32 * unit))
            }).filter(|s| s.0.px.iter().any(|p| p[3] > 8.0)).collect();
            if steps.is_empty() {
                continue;
            }
            let i = &sizes[&sharp][0];
            let rgba = i.px.iter().flat_map(|&[b, g, r, a]| {
                let c = |v: u8| if a == 0 { 0 } else { ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
                [c(r), c(g), c(b), a]
            }).collect();
            let shape = Shape::new(i.w as u32, i.h as u32, (i.hot.0 as i32, i.hot.1 as i32), sharp, rgba);
            all.known.push(Known { shape: Arc::new(Shape { text: over_text.contains(&f), ..shape }), steps });
        }
        all
    }

    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// `places`: where the pointer was in this piece between asking for the two pictures and getting them, in units of the
    /// desktop (cut off to whole ones). Only one: it did not move, so that is sure.
    pub fn find(&self, bare: &Piece, painted: &Piece, places: &[(i32, i32)]) -> Found {
        if (bare.w, bare.h) != (painted.w, painted.h) {
            return Found::Unsure;
        }
        let apart: Vec<f32> = bare.px.iter().zip(painted.px).map(|(a, b)| {
            let d = (0..3).map(|c| a[c].abs_diff(b[c]) as f32).sum::<f32>();
            if d > DIFFERENT { d } else { 0.0 }
        }).collect();
        let total: f32 = apart.iter().sum();
        // (the pointer's true place has a fraction that nobody tells: up to one unit further right and down)
        let reach = self.scale.ceil() as i32 + 1;
        let mut best: (f32, Option<&Known>) = (f32::INFINITY, None);
        for at in places {
            for k in &self.known {
                for (d, hot) in &k.steps {
                    let x = ((at.0 as f32 - hot.0) * self.scale).round() as i32;
                    let y = ((at.1 as f32 - hot.1) * self.scale).round() as i32;
                    for (dx, dy) in (-1..=reach).flat_map(|y| (-1..=reach).map(move |x| (x, y))) {
                        let e = if total > 0.0 { explained(d, bare, painted, &apart, total, (x + dx, y + dy), best.0) } else { alone(d, painted, (x + dx, y + dy), best.0) };
                        if e < best.0 {
                            best = (e, Some(k));
                        }
                    }
                }
            }
            if best.0 < if total > 0.0 { GOOD } else { CLOSE } {
                break;
            }
        }
        let still = places.len() == 1;
        if total == 0.0 {
            return match best {
                (e, Some(k)) if e < CLOSE => Found::Shape(k.shape.clone()),
                _ if still => Found::Nothing,
                _ => Found::Unsure,
            };
        }
        let Some((from, to)) = bounds(bare.w, apart.iter().map(|d| *d > 0.0)) else { return Found::Nothing };
        if best.0 >= GOOD {
            // It moved on meanwhile: what is seen has to have the size of one of them, wherever it is.
            for k in &self.known {
                for (d, _) in &k.steps {
                    let fits = |a: i32, b: i32| (a - b).abs() <= 3;
                    if !fits(d.to.0 - d.from.0, to.0 - from.0) || !fits(d.to.1 - d.from.1, to.1 - from.1) {
                        continue;
                    }
                    for (dx, dy) in (-2..=2).flat_map(|y| (-2..=2).map(move |x| (x, y))) {
                        let e = explained(d, bare, painted, &apart, total, (from.0 - d.from.0 + dx, from.1 - d.from.1 + dy), best.0);
                        if e < best.0 {
                            best = (e, Some(k));
                        }
                    }
                }
            }
        }
        match best {
            (e, Some(k)) if e < GOOD => Found::Shape(k.shape.clone()),
            _ if still => own(painted, &apart, (from, to), places[0], self.size, self.scale),
            _ => Found::Unsure,
        }
    }
}

/// How much of the difference between both pieces stays unexplained if this picture lies there: 0 all clear, 1 nothing.
fn explained(d: &Drawn, bare: &Piece, painted: &Piece, apart: &[f32], total: f32, (x, y): (i32, i32), best: f32) -> f32 {
    let mut left = total;
    let limit = best.min(1.0) * total;
    // (what is right only takes away, so first everything it has to answer for is taken away)
    for v in 0..d.h as i32 {
        for u in 0..d.w as i32 {
            let (px, py) = (x + u, y + v);
            if px >= 0 && py >= 0 && px < bare.w as i32 && py < bare.h as i32 && d.px[v as usize * d.w + u as usize][3] >= 2.0 {
                left -= apart[py as usize * bare.w + px as usize];
            }
        }
    }
    if left >= limit {
        return 1.0;
    }
    for v in 0..d.h as i32 {
        for u in 0..d.w as i32 {
            let (px, py) = (x + u, y + v);
            let p = d.px[v as usize * d.w + u as usize];
            if p[3] < 2.0 || px < 0 || py < 0 || px >= bare.w as i32 || py >= bare.h as i32 {
                continue;
            }
            let at = py as usize * bare.w + px as usize;
            let through = 1.0 - p[3] / 255.0;
            left += (0..3).map(|c| (p[c] + bare.px[at][c] as f32 * through - painted.px[at][c] as f32).abs()).sum::<f32>();
        }
        if left >= limit {
            return 1.0;
        }
    }
    left / total
}

/// The pointer is part of the picture on this monitor, so there is none without it: how far the solid parts are off.
fn alone(d: &Drawn, painted: &Piece, (x, y): (i32, i32), best: f32) -> f32 {
    if d.solid < 24 {
        return f32::INFINITY;
    }
    let limit = best * d.solid as f32 * 3.0;
    let (mut off, mut seen) = (0.0, 0);
    for v in 0..d.h as i32 {
        for u in 0..d.w as i32 {
            let (px, py) = (x + u, y + v);
            let p = d.px[v as usize * d.w + u as usize];
            if p[3] > 250.0 && px >= 0 && py >= 0 && px < painted.w as i32 && py < painted.h as i32 {
                let there = painted.px[py as usize * painted.w + px as usize];
                off += (0..3).map(|c| (p[c] - there[c] as f32).abs()).sum::<f32>();
                seen += 1;
            }
        }
        if off >= limit {
            return f32::INFINITY;
        }
    }
    if seen * 2 < d.solid { f32::INFINITY } else { off / (seen as f32 * 3.0) }
}

/// A program's own pointer, cut out where the two pieces differ.
fn own(painted: &Piece, apart: &[f32], (from, to): ((i32, i32), (i32, i32)), at: (i32, i32), size: f32, scale: f32) -> Found {
    let (w, h) = (to.0 - from.0 + 1, to.1 - from.1 + 1);
    // It reaches the edge: more than a pointer changed there. Or it is next to nothing.
    if from.0 == 0 || from.1 == 0 || to.0 == painted.w as i32 - 1 || to.1 == painted.h as i32 - 1 || w.max(h) < 4 {
        return Found::Unsure;
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in from.1..=to.1 {
        for x in from.0..=to.0 {
            let i = y as usize * painted.w + x as usize;
            let p = painted.px[i];
            rgba.extend(if apart[i] > 0.0 { [p[2], p[1], p[0], 255] } else { [0; 4] });
        }
    }
    let hot = |v: i32, from: i32| ((v as f32 + 0.5) * scale) as i32 - from;
    Found::Shape(Arc::new(Shape::new(w as u32, h as u32, (hot(at.0, from.0), hot(at.1, from.1)), (size * scale).round() as u32, rgba)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 128;

    fn ground(kind: u32) -> Vec<[u8; 4]> {
        (0..W * W).map(|i| {
            let (x, y) = (i % W, i / W);
            let v = match kind {
                0 => 24,
                1 => 250,
                _ => ((x * 7 + y * 13) % 200) as u8 + 20,
            };
            [v, v / 2 + 20, v, 0]
        }).collect()
    }

    fn lay(on: &[[u8; 4]], d: &Drawn, (x, y): (i32, i32)) -> Vec<[u8; 4]> {
        let mut out = on.to_vec();
        for v in 0..d.h {
            for u in 0..d.w {
                let p = d.px[v * d.w + u];
                let at = (y as usize + v) * W + x as usize + u;
                for c in 0..3 {
                    out[at][c] = (p[c] + on[at][c] as f32 * (1.0 - p[3] / 255.0)).round() as u8;
                }
            }
        }
        out
    }

    #[test]
    fn every_pointer_of_the_theme_is_recognised_on_any_ground() {
        for scale in [1.0, 1.6, 2.0] {
            let t = Theme::load(&Theme::usual_places(Path::new("/nowhere")), "Adwaita", 24, scale);
            if t.is_empty() {
                return;             // no theme on this computer: nothing to compare with
            }
            assert!(t.known.len() > 15, "{}", t.known.len());
            let (mut wrong, mut unsure) = (0, 0);
            for (i, k) in t.known.iter().enumerate() {
                let (d, hot) = &k.steps[i % k.steps.len()];
                // at 40.6 | 39.3 units, of which the window manager only tells the whole ones
                let at = (((40.6 - hot.0) * scale).round() as i32, ((39.3 - hot.1) * scale).round() as i32);
                if at.0 < 0 || at.1 < 0 || at.0 as usize + d.w > W || at.1 as usize + d.h > W {
                    continue;
                }
                let ground = ground(i as u32 % 3);
                let painted = lay(&ground, d, at);
                let (a, b) = (Piece { w: W, h: W, px: &ground }, Piece { w: W, h: W, px: &painted });
                let same = |f: Found| matches!(f, Found::Shape(s) if s.id == k.shape.id || s.rgba == k.shape.rgba);
                assert!(same(t.find(&a, &b, &[(40, 39)])), "scale {scale}, number {i}");
                // while it moves, the place that was told is an old one
                match t.find(&a, &b, &[(25, 30), (27, 31)]) {
                    Found::Unsure => unsure += 1,
                    f => assert!(same(f), "scale {scale}, number {i} on the move"),
                }
                // and where it is part of the picture
                if d.solid >= 24 {
                    wrong += !same(t.find(&b, &b, &[(20, 20), (40, 39)])) as u32;
                }
            }
            assert!(wrong <= 2 && unsure <= 5, "scale {scale}: {wrong}, {unsure}");
        }
    }

    #[test]
    fn hidden_strange_and_disturbed() {
        let t = Theme::load(&Theme::usual_places(Path::new("/nowhere")), "Adwaita", 24, 1.0);
        let g = ground(2);
        let a = Piece { w: W, h: W, px: &g };
        assert!(matches!(t.find(&a, &a, &[(60, 60)]), Found::Nothing));
        // a program's own: a green square whose middle counts
        let mut p = g.clone();
        (50..70).for_each(|y| (50..70).for_each(|x| p[y * W + x] = [0, 255, 0, 0]));
        let Found::Shape(s) = t.find(&a, &Piece { w: W, h: W, px: &p }, &[(60, 60)]) else { panic!() };
        assert_eq!((s.w, s.h, s.hot, &s.rgba[..4]), (20, 20, (10, 10), &[0, 255, 0, 255][..]));
        assert!(s.png().starts_with(b"\x89PNG"));
        // a film behind it: everything is different
        let p: Vec<_> = g.iter().map(|c| [255 - c[0], c[1], 255 - c[2], 0]).collect();
        assert!(matches!(t.find(&a, &Piece { w: W, h: W, px: &p }, &[(60, 60)]), Found::Unsure));
    }

    #[test]
    fn broken_files_do_no_harm() {
        assert!(read(b"").is_empty() && read(b"Xcur").is_empty());
        let mut d = b"Xcur".to_vec();
        d.extend([16u32, 1, 900, 0xfffd_0002, 24, 28, 36, 0xfffd_0002, 24, 1, 400, 400, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        assert!(read(&d).is_empty());
    }
}
