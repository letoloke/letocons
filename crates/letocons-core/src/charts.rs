//! Unicode braille chart rendering, compatible with the way btop draws its graphs.
//!
//! Each terminal cell holds 2×4 dots, so a grid of `width` × `height` cells has
//! `2*width` × `4*height` addressable pixels.

pub const DOT_BITS: [(usize, usize, u8); 8] = [
    (0, 0, 0x01),
    (0, 1, 0x02),
    (0, 2, 0x04),
    (1, 0, 0x08),
    (1, 1, 0x10),
    (1, 2, 0x20),
    (0, 3, 0x40),
    (1, 3, 0x80),
];

#[derive(Debug, Clone, PartialEq)]
pub struct BrailleGrid {
    pub width: usize,
    pub height: usize,
    masks: Vec<Vec<u8>>,
    colors: Vec<Vec<Option<usize>>>,
}

impl BrailleGrid {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            masks: vec![vec![0u8; width]; height],
            colors: vec![vec![None; width]; height],
        }
    }

    pub fn dot_width(&self) -> usize {
        self.width * 2
    }
    pub fn dot_height(&self) -> usize {
        self.height * 4
    }

    /// Set a dot at braille pixel coordinates (0,0 is the top-left dot).
    pub fn set_dot(&mut self, x: usize, y: usize, series: usize) {
        if x >= self.width * 2 || y >= self.height * 4 {
            return;
        }
        let cx = x / 2;
        let cy = y / 4;
        let (dx, dy) = (x % 2, y % 4);
        let bit = DOT_BITS
            .iter()
            .find(|(bx, by, _)| *bx == dx && *by == dy)
            .map(|(_, _, b)| *b)
            .unwrap_or(0);
        self.masks[cy][cx] |= bit;
        self.colors[cy][cx] = Some(series);
    }

    /// Draw a line between two braille pixels (Bresenham).
    pub fn line(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, series: usize) {
        let (mut x0, mut y0, x1, y1) = (x0, y0, x1, y1);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            if x0 >= 0 && y0 >= 0 {
                self.set_dot(x0 as usize, y0 as usize, series);
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
            if (x0 - x1).abs() > (self.dot_width() as i64 + 4)
                || (y0 - y1).abs() > (self.dot_height() as i64 + 4)
            {
                break;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.masks.iter().all(|row| row.iter().all(|m| *m == 0))
    }

    pub fn cells(&self) -> Vec<Vec<char>> {
        self.masks
            .iter()
            .map(|row| {
                row.iter()
                    .map(|m| {
                        if *m == 0 {
                            ' '
                        } else {
                            char::from_u32(0x2800 + *m as u32).unwrap_or(' ')
                        }
                    })
                    .collect()
            })
            .collect()
    }

    pub fn to_lines(&self) -> Vec<String> {
        self.cells()
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect()
    }

    pub fn colors(&self) -> &[Vec<Option<usize>>] {
        &self.colors
    }
}

fn map_y(v: f64, min: f64, max: f64, dots_h: usize) -> i64 {
    let span = (max - min).max(f64::EPSILON);
    let t = ((v - min) / span).clamp(0.0, 1.0);
    // Top dot is y=0, so invert.
    ((1.0 - t) * (dots_h.saturating_sub(1)) as f64).round() as i64
}

fn map_x(i: usize, n: usize, dots_w: usize) -> i64 {
    if n <= 1 {
        0
    } else {
        (i as f64 * (dots_w.saturating_sub(1)) as f64 / (n - 1) as f64).round() as i64
    }
}

/// Render one or more line series on shared axes. Every series must have the same length.
/// Missing values (`None`) break the line; gaps are not bridged.
pub fn line_chart(
    series: &[Vec<Option<f64>>],
    width: usize,
    height: usize,
    min: f64,
    max: f64,
) -> BrailleGrid {
    let mut grid = BrailleGrid::new(width, height);
    if series.is_empty() || width == 0 || height == 0 {
        return grid;
    }
    let n = series[0].len();
    if n == 0 {
        return grid;
    }
    let dw = grid.dot_width();
    let dh = grid.dot_height();
    for (si, s) in series.iter().enumerate() {
        let mut prev: Option<(i64, i64)> = None;
        for (i, v) in s.iter().enumerate() {
            if i >= n {
                break;
            }
            match v {
                Some(v) => {
                    let x = map_x(i, n, dw);
                    let y = map_y(*v, min, max, dh);
                    if let Some((px, py)) = prev {
                        grid.line(px, py, x, y, si);
                    } else {
                        grid.set_dot(x.clamp(0, dw as i64 - 1) as usize, y.clamp(0, dh as i64 - 1) as usize, si);
                    }
                    prev = Some((x, y));
                }
                None => prev = None,
            }
        }
    }
    grid
}

/// Render vertical bars, one per value. `None` leaves an empty slot.
pub fn bar_chart(
    values: &[Option<f64>],
    width: usize,
    height: usize,
    min: f64,
    max: f64,
) -> BrailleGrid {
    let mut grid = BrailleGrid::new(width, height);
    if values.is_empty() || width == 0 || height == 0 {
        return grid;
    }
    let dw = grid.dot_width();
    let dh = grid.dot_height();
    let n = values.len();
    let slot = (dw / n).max(1);
    let bar_w = if slot >= 3 { (slot - 1).max(1) } else { slot };
    for (i, v) in values.iter().enumerate() {
        let Some(v) = v else { continue };
        let x_start = i * slot;
        let x_end = (x_start + bar_w).min(dw);
        let y_top = map_y(*v, min, max, dh).clamp(0, dh as i64 - 1) as usize;
        for x in x_start..x_end {
            // Draw from the top of the bar down to the baseline. Even a zero value gets one dot.
            let y_bottom = dh - 1;
            for y in y_top..=y_bottom {
                grid.set_dot(x, y, 0);
            }
        }
    }
    grid
}

/// A "nice" upper bound for consumption axes (1, 2, 2.5, 5, 10 × 10^n).
pub fn nice_max(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 1.0;
    }
    let exp = v.log10().floor();
    let base = 10f64.powf(exp);
    let frac = v / base;
    let nice = if frac <= 1.0 {
        1.0
    } else if frac <= 2.0 {
        2.0
    } else if frac <= 2.5 {
        2.5
    } else if frac <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

/// Heat level 0..=4 for a calendar heatmap cell. Zero/negative consumption is level 0.
pub fn heat_level(value: f64, max: f64) -> usize {
    if value <= 0.0 || max <= 0.0 {
        return 0;
    }
    let t = (value / max).clamp(0.0, 1.0);
    ((t * 4.0).ceil() as usize).clamp(1, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braille_marks_line_and_bar() {
        let s = vec![vec![Some(1.0), Some(2.0), Some(3.0), Some(2.0), Some(1.0)]];
        let g = line_chart(&s, 20, 6, 0.0, 3.0);
        assert_eq!(g.to_lines().len(), 6);
        assert!(g.to_lines().iter().all(|l| l.chars().count() == 20));
        assert!(!g.is_empty());
        let b = bar_chart(&[Some(1.0), Some(0.5), None, Some(2.0)], 20, 5, 0.0, 2.0);
        assert!(!b.is_empty());
        assert_eq!(b.to_lines()[0].chars().count(), 20);
    }

    #[test]
    fn gap_is_not_bridged() {
        let s = vec![vec![Some(1.0), None, Some(1.0)]];
        let g = line_chart(&s, 6, 2, 0.0, 1.0);
        // Only two isolated dots at the bottom corners-ish, not a continuous line.
        let dots: usize = g
            .to_lines()
            .iter()
            .map(|l| l.chars().map(|c| (c as u32).saturating_sub(0x2800).count_ones() as usize).sum::<usize>())
            .sum();
        assert!(dots <= 4, "expected isolated dots, got {dots}");
    }

    #[test]
    fn nice_bounds() {
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(7.0), 10.0);
        assert_eq!(nice_max(12.0), 20.0);
        assert_eq!(nice_max(26.0), 50.0);
        assert_eq!(nice_max(120.0), 200.0);
    }
}
