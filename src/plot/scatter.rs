//! A scatter of two number columns in Braille dots: each text cell holds two by four
//! dots, so a pane of 90 by 18 cells has 180 by 72 places for a point. A cell's colour
//! says how many points fell in it, so a crowd reads as a crowd. The crosshair moves
//! from point to point, at least one cell at a time.

use super::data::Points;
use super::scale::{self, Axis, Scale};

/// The points laid over a plot of `w` by `h` cells.
#[derive(Debug, Clone)]
pub struct Raster {
    pub w: u16,
    pub h: u16,
    pub log_x: bool,
    pub log_y: bool,
    pub x_axis: Axis,
    pub y_axis: Axis,
    pub x_range: (f64, f64),
    /// Each point's dot: column from the left, row from the top.
    pub dots: Vec<(u32, u32)>,
    /// Each cell's dots and how many points fell in it, row by row.
    pub cells: Vec<(u8, u32)>,
    /// Points in the fullest cell.
    pub max: u32,
}

fn range(values: &[f64]) -> (f64, f64) {
    values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
}

pub fn raster(p: &Points, w: u16, h: u16, log_x: bool, log_y: bool) -> Raster {
    let (w, h) = (w.max(1), h.max(1));
    let x_range = range(&p.x);
    let y_range = range(&p.y);
    let sx = Scale {
        log: log_x,
        c: scale::log_constant(&p.x, p.x_integer),
    };
    let sy = Scale {
        log: log_y,
        c: scale::log_constant(&p.y, p.y_integer),
    };
    let x_axis = Axis::new(sx, x_range.0, x_range.1);
    let y_axis = Axis::new(sy, y_range.0, y_range.1);
    let (dw, dh) = (2 * w as u32, 4 * h as u32);
    let mut cells = vec![(0u8, 0u32); w as usize * h as usize];
    let dots: Vec<(u32, u32)> =
        p.x.iter()
            .zip(&p.y)
            .map(|(x, y)| {
                let dx = (x_axis.frac(*x) * (dw - 1) as f64).round() as u32;
                let dy = ((1.0 - y_axis.frac(*y)) * (dh - 1) as f64).round() as u32;
                (dx.min(dw - 1), dy.min(dh - 1))
            })
            .collect();
    for &(dx, dy) in &dots {
        let cell = &mut cells[(dy / 4) as usize * w as usize + (dx / 2) as usize];
        cell.0 |= super::draw::dot_bit(dx % 2, dy % 4);
        cell.1 += 1;
    }
    let max = cells.iter().map(|c| c.1).max().unwrap_or(0);
    Raster {
        w,
        h,
        log_x,
        log_y,
        x_axis,
        y_axis,
        x_range,
        dots,
        cells,
        max,
    }
}

impl Raster {
    /// The cell of a dot.
    pub fn cell_of(dot: (u32, u32)) -> (u16, u16) {
        ((dot.0 / 2) as u16, (dot.1 / 4) as u16)
    }

    /// The dot column of `x` and the dot row of `y`, as the points are placed.
    pub fn dot_x(&self, x: f64) -> u32 {
        (self.x_axis.frac(x) * (2 * self.w as u32 - 1) as f64).round() as u32
    }

    pub fn dot_y(&self, y: f64) -> u32 {
        ((1.0 - self.y_axis.frac(y)) * (4 * self.h as u32 - 1) as f64).round() as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// The point whose dot is nearest to `at`; the first one on a tie.
pub fn nearest(dots: &[(u32, u32)], at: (u32, u32)) -> Option<usize> {
    let d2 = |d: &(u32, u32)| {
        let dx = d.0 as i64 - at.0 as i64;
        let dy = d.1 as i64 - at.1 as i64;
        dx * dx + dy * dy
    };
    (0..dots.len()).min_by_key(|&i| (d2(&dots[i]), i))
}

/// The next point from point `from` towards `dir`: one in another cell that way, the
/// nearest by the distance along `dir` plus twice the distance across it. A Braille
/// dot is about as wide as it is tall, so distances in dots look like distances.
pub fn step(dots: &[(u32, u32)], from: usize, dir: Dir) -> Option<usize> {
    let at = *dots.get(from)?;
    let here = Raster::cell_of(at);
    let mut best: Option<(i64, usize)> = None;
    for (i, d) in dots.iter().enumerate() {
        let cell = Raster::cell_of(*d);
        let (along, across, ahead) = match dir {
            Dir::Right => (
                d.0 as i64 - at.0 as i64,
                d.1 as i64 - at.1 as i64,
                cell.0 > here.0,
            ),
            Dir::Left => (
                at.0 as i64 - d.0 as i64,
                d.1 as i64 - at.1 as i64,
                cell.0 < here.0,
            ),
            Dir::Down => (
                d.1 as i64 - at.1 as i64,
                d.0 as i64 - at.0 as i64,
                cell.1 > here.1,
            ),
            Dir::Up => (
                at.1 as i64 - d.1 as i64,
                d.0 as i64 - at.0 as i64,
                cell.1 < here.1,
            ),
        };
        if !ahead {
            continue;
        }
        let cost = along + 2 * across.abs();
        if !matches!(best, Some((c, _)) if c <= cost) {
            best = Some((cost, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(xy: &[(f64, f64)]) -> Points {
        Points {
            x: xy.iter().map(|p| p.0).collect(),
            y: xy.iter().map(|p| p.1).collect(),
            row: (0..xy.len()).collect(),
            ..Points::default()
        }
    }

    #[test]
    fn corners_land_in_the_corner_dots() {
        let p = points(&[(0.0, 0.0), (10.0, 100.0), (5.0, 50.0)]);
        let r = raster(&p, 10, 5, false, false);
        assert_eq!(r.dots[0], (0, 19), "lowest left: bottom row");
        assert_eq!(r.dots[1], (19, 0), "highest right: top row");
        assert_eq!(r.cells.iter().map(|c| c.1).sum::<u32>(), 3);
        assert_eq!(r.max, 1);
        assert_eq!(Raster::cell_of(r.dots[1]), (9, 0));
    }

    #[test]
    fn points_in_one_cell_are_counted_together() {
        let p = points(&[(0.0, 0.0), (0.0, 0.0), (0.01, 0.0), (10.0, 10.0)]);
        let r = raster(&p, 10, 5, false, false);
        assert_eq!(r.max, 3);
    }

    #[test]
    fn nearest_point_wins_and_ties_go_to_the_first() {
        let dots = [(0, 0), (10, 10), (4, 4), (4, 4)];
        assert_eq!(nearest(&dots, (5, 5)), Some(2));
        assert_eq!(nearest(&dots, (9, 9)), Some(1));
        assert_eq!(nearest(&[], (0, 0)), None);
    }

    #[test]
    fn a_step_moves_at_least_one_cell_towards_the_key() {
        // Dots 0 and 1 share a cell; 2 is to the right; 3 is far right but level.
        let dots = [(0, 8), (1, 9), (6, 0), (12, 8)];
        assert_eq!(
            step(&dots, 0, Dir::Right),
            Some(3),
            "level beats near but high"
        );
        assert_eq!(step(&dots, 3, Dir::Left), Some(0));
        assert_eq!(step(&dots, 0, Dir::Up), Some(2));
        assert_eq!(step(&dots, 2, Dir::Down), Some(1));
        assert_eq!(step(&dots, 0, Dir::Left), None, "nothing further left");
    }
}
