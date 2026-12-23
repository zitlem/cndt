// SPDX-License-Identifier: AGPL-3.0-or-later
//! Holding tabs on a contour (decision 0060): short stretches where the tool
//! rides up and over, leaving the part joined to the stock.
//!
//! The tool goes up and down at 45° while it keeps moving along the wall, so
//! it never stops against a tab and every move stays a move in X and Y (as
//! cutter compensation needs).

use cndt_model::cam::Tabs;

use super::{CamError, Piece, piece_length, round3};

/// Where the tabs sit, as distances along the path.
#[derive(Debug, Clone, Default)]
pub(super) struct Placed {
    /// The height the tool rides over them at.
    top: f64,
    /// Start and end of each flat top, for the tool's centre.
    spans: Vec<(f64, f64)>,
}

fn bad(reason: String) -> CamError {
    CamError::Contour(reason)
}

/// Spreads the tabs evenly round `path`, each on a straight side with room
/// for it and its ramps, for a cutter of `diameter` cutting `depth` deep.
pub(super) fn place(
    tabs: Tabs,
    path: &[Piece],
    diameter: f64,
    depth: f64,
) -> Result<Placed, CamError> {
    let Tabs {
        count,
        width,
        height,
    } = tabs;
    if count == 0 || count > 64 {
        return Err(bad(format!("there can be 1 to 64 tabs, not {count}")));
    }
    if !(width.is_finite() && width > 0.0) {
        return Err(bad(format!(
            "a tab's width must be more than zero, not {width}"
        )));
    }
    if !(height.is_finite() && height > 0.0 && height < depth) {
        return Err(bad(format!(
            "a tab's height must be more than zero and less than the depth of {} mm, not {height}",
            round3(depth)
        )));
    }
    // The tool's centre stays up over the tab and a cutter's width more.
    let half = (width + diameter) / 2.0;
    let reach = half + height;
    let mut total = 0.0;
    let mut straight = Vec::new();
    for piece in path {
        let length = piece_length(piece);
        if matches!(piece, Piece::Line { .. }) && length >= 2.0 * reach {
            straight.push((total + reach, total + length - reach));
        }
        total += length;
    }
    let mut centers: Vec<f64> = Vec::new();
    for k in 0..count {
        let wanted = total * (f64::from(k) + 0.5) / f64::from(count);
        // The nearest places to where it is wanted: there, at a side's end,
        // or just beside a tab already placed.
        let mut candidates: Vec<f64> = straight
            .iter()
            .flat_map(|&(from, to)| {
                centers
                    .iter()
                    .flat_map(|&c| [c - 2.0 * reach, c + 2.0 * reach])
                    .chain([wanted])
                    .map(move |at| at.clamp(from, to))
            })
            .filter(|at| centers.iter().all(|c| (at - c).abs() >= 2.0 * reach - 1e-9))
            .collect();
        candidates.sort_by(|a, b| {
            (a - wanted)
                .abs()
                .total_cmp(&(b - wanted).abs())
                .then(a.total_cmp(b))
        });
        let Some(&center) = candidates.first() else {
            return Err(bad(format!(
                "there is no room for {count} tabs {width} mm wide on the straight sides; \
                 use fewer or narrower ones"
            )));
        };
        centers.push(center);
    }
    centers.sort_by(f64::total_cmp);
    Ok(Placed {
        top: height - depth,
        spans: centers.iter().map(|c| (c - half, c + half)).collect(),
    })
}

impl Placed {
    /// How high the tabs hold the tool at distance `s`.
    fn floor(&self, s: f64) -> f64 {
        self.spans
            .iter()
            .map(|&(a, b)| self.top - (a - s).max(s - b).max(0.0))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// `path` cut at the height `base` gives each distance along it, split
    /// where tabs need it: each part with the height it ends at.
    pub(super) fn along(&self, path: &[Piece], base: impl Fn(f64) -> f64) -> Vec<(Piece, f64)> {
        let mut out = Vec::new();
        let mut before = 0.0;
        for piece in path {
            let length = piece_length(piece);
            let after = before + length;
            // Where on this piece the height turns a corner.
            let mut cuts: Vec<f64> = self
                .spans
                .iter()
                .filter(|_| matches!(piece, Piece::Line { .. }))
                .flat_map(|&(a, b)| {
                    let ramp = (self.top - base(a)).max(0.0);
                    [a - ramp, a, b, b + ramp]
                })
                .filter(|&s| s > before + 1e-3 && s < after - 1e-3)
                .collect();
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            let mut from = before;
            for to in cuts.iter().copied().chain([after]) {
                let part = if cuts.is_empty() {
                    *piece
                } else {
                    piece.stretch((from - before) / length, (to - before) / length)
                };
                out.push((part, base(to).max(self.floor(to))));
                from = to;
            }
            before = after;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use cndt_geom::Point3;

    use super::*;

    #[test]
    fn the_tool_stays_up_over_a_tab_and_ramps_either_side() {
        let path = [Piece::Line {
            start: Point3::new(0.0, 0.0, 0.0),
            end: Point3::new(100.0, 0.0, 0.0),
        }];
        let tabs = Tabs {
            count: 1,
            width: 4.0,
            height: 2.0,
        };
        let placed = place(tabs, &path, 6.0, 10.0).unwrap();
        let cut = placed.along(&path, |_| -10.0);
        let ends: Vec<(f64, f64)> = cut
            .iter()
            .map(|(piece, z)| match *piece {
                Piece::Line { end, .. } | Piece::Arc { end, .. } => (end.x, *z),
            })
            .collect();
        // Up from 43 to 45, over to 55, down by 57.
        let expected = [
            (43.0, -10.0),
            (45.0, -8.0),
            (55.0, -8.0),
            (57.0, -10.0),
            (100.0, -10.0),
        ];
        assert_eq!(ends.len(), expected.len(), "{ends:?}");
        for ((x, z), (ex, ez)) in ends.iter().zip(expected) {
            assert!((x - ex).abs() < 1e-6 && (z - ez).abs() < 1e-6, "{ends:?}");
        }
    }
}
