//! Finds out that a page has been scrolled, and how far. The encoder sees small movements by itself (32 pixels up or
//! down in H.264), everything beyond that it would draw anew. Knowing the distance, we can lead it there in small steps.

use super::gpu::TILE;
use super::plan::Area;

/// Rows of a strip one tile wide, each as a number: equal numbers are equal rows, 0 is a row with nothing in it.
pub struct Strip<'a> {
    pub old: &'a [u32],
    pub new: &'a [u32],
}

/// How far the page moved up (down if negative), if enough rows agree on it.
pub fn distance(strips: &[Strip]) -> Option<i32> {
    let height = strips.first()?.old.len();
    let mut votes = vec![0u32; 2 * height];
    let mut voters = 0;
    // where a row was before; rows that were there twice can't tell
    const TWICE: u32 = u32::MAX;
    let size = (4 * height).next_power_of_two();
    let mut table = vec![(0u32, 0u32); size];
    for s in strips {
        table.fill((0, 0));
        let slot = |h: u32| (h.wrapping_mul(0x9E37_79B1) >> 8) as usize & (size - 1);
        for (y, h) in s.old.iter().enumerate().filter(|(_, h)| **h != 0) {
            let mut i = slot(*h);
            while table[i].0 != 0 && table[i].0 != *h {
                i = (i + 1) & (size - 1);
            }
            table[i] = (*h, if table[i].0 == *h { TWICE } else { y as u32 });
        }
        for (y, h) in s.new.iter().enumerate().filter(|(_, h)| **h != 0) {
            if s.old[y] == *h {
                continue;                                   // it did not move
            }
            voters += 1;
            let mut i = slot(*h);
            while table[i].0 != 0 && table[i].0 != *h {
                i = (i + 1) & (size - 1);
            }
            if table[i].0 == *h && table[i].1 != TWICE {
                votes[height + table[i].1 as usize - y] += 1;
            }
        }
    }
    let (at, n) = votes.iter().enumerate().max_by_key(|(_, n)| **n)?;
    (*n >= 24 && *n * 6 >= voters).then_some(at as i32 - height as i32).filter(|d| *d != 0)
}

/// Side of the squares the encoder thinks in.
pub const BLOCK: u32 = 16;

/// The rectangle that moved, in pixels. `misses`: for every square of 16 pixels how many of its pixels are not what the
/// movement says they should be; `changed`: for every tile whether it changed at all; `by`: how far it moved up.
pub fn area(misses: &[u32], changed: impl Fn(usize, usize) -> bool, across: usize, down: usize, by: i32) -> Option<Area> {
    let per = (TILE / BLOCK) as usize;
    let moved = |x: usize, y: usize| misses[y * across + x] <= 8 && changed(x / per, y / per);
    let mut cols = vec![0u32; across];
    let mut rows = vec![0u32; down];
    for y in 0..down {
        for x in 0..across {
            if moved(x, y) {
                cols[x] += 1;
                rows[y] += 1;
            }
        }
    }
    // the edges: where clearly fewer squares went along than in the middle, something else begins
    let span = |n: &[u32]| {
        let most = *n.iter().max().unwrap_or(&0);
        let enough = (most / 5).max(1);
        Some((n.iter().position(|c| *c >= enough)?, n.iter().rposition(|c| *c >= enough)? + 1))
    };
    let (l, r) = span(&cols)?;
    let (t, b) = span(&rows)?;
    let whole: u32 = (t..b).map(|y| (l..r).filter(|x| moved(*x, y)).count() as u32).sum();
    // empty squares don't change, so only a part of the area has to have moved
    if whole < 120 || whole as usize * 12 < (r - l) * (b - t) {
        return None;
    }
    // where the page moved away from, new lines came in: they belong to it
    let more = (by.unsigned_abs() as usize).div_ceil(BLOCK as usize);
    let (t, b) = if by > 0 { (t, (b + more).min(down)) } else { (t.saturating_sub(more), b) };
    Some(Area { l: l as u32 * BLOCK, t: t as u32 * BLOCK, r: r as u32 * BLOCK, b: b as u32 * BLOCK })
}

/// The tile columns that can best tell how far something moved: those in which most changed, spread over the desktop.
pub fn witnesses(weight: &[u32], most: usize) -> Vec<u32> {
    let mut order: Vec<usize> = (0..weight.len()).filter(|i| weight[*i] > 0).collect();
    order.sort_by_key(|i| std::cmp::Reverse(weight[*i]));
    let mut out: Vec<u32> = Vec::new();
    for gap in [3, 1] {
        for i in &order {
            if out.len() < most && out.iter().all(|o| o.abs_diff(*i as u32) >= gap) {
                out.push(*i as u32);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(from: u32, n: usize) -> Vec<u32> {
        // lines of text: 40 rows each, 12 of them empty, one line in five the same as others
        (from..from + n as u32).map(|y| {
            let (line, row) = (y / 40, y % 40);
            if row >= 28 { 0 } else if line % 5 == 0 { 1 + row } else { y.wrapping_mul(2_654_435_761) | 1 }
        }).collect()
    }

    #[test]
    fn a_page_that_moved() {
        let old = page(1000, 2160);
        for d in [3, 32, 120, 700] {
            assert_eq!(distance(&[Strip { old: &old, new: &page(1000 + d, 2160) }]), Some(d as i32));
            assert_eq!(distance(&[Strip { old: &old, new: &page(1000 - d, 2160) }]), Some(-(d as i32)));
        }
    }

    #[test]
    fn a_bar_on_top_stays() {
        let old = page(1000, 2160);
        let mut new = page(1090, 2160);
        new[..200].copy_from_slice(&old[..200]);
        assert_eq!(distance(&[Strip { old: &old, new: &new }]), Some(90));
    }

    #[test]
    fn another_page_did_not_move() {
        let old = page(1000, 2160);
        let new = page(900_000, 2160);
        assert_eq!(distance(&[Strip { old: &old, new: &new }]), None);
        assert_eq!(distance(&[Strip { old: &old, new: &old }]), None);
        assert_eq!(distance(&[Strip { old: &[0; 2160], new: &[0; 2160] }]), None);
        assert_eq!(distance(&[]), None);
    }

    #[test]
    fn where_it_moved() {
        let (w, h) = (240, 135);
        let mut misses = vec![256u32; w * h];
        for y in 20..120 {
            for x in 60..200 {
                if (x + y) % 3 != 0 {
                    misses[y * w + x] = 0;
                }
            }
        }
        misses[5 * w + 5] = 0;              // one square that only looks like it
        let a = |by| area(&misses, |_, _| true, w, h, by).unwrap();
        assert_eq!(a(100), Area { l: 960, t: 320, r: 3200, b: 2032 });
        assert_eq!(a(-100), Area { l: 960, t: 208, r: 3200, b: 1920 });
        assert_eq!(area(&misses, |_, _| false, w, h, 100), None);
    }

    #[test]
    fn witnesses_are_spread() {
        let mut w = vec![0; 120];
        for (i, x) in w.iter_mut().enumerate().take(80).skip(20) {
            *x = 1000 + i as u32;
        }
        let v = witnesses(&w, 12);
        assert_eq!(v.len(), 12);
        assert!(v.iter().all(|x| (20..80).contains(x)));
        assert!(v.contains(&79) && !v.contains(&78));
        assert!(witnesses(&[0; 120], 12).is_empty());
    }
}
