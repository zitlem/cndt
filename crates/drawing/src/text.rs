// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text on a sheet, as strokes of the single-line font.

use cndt_geom::Point2;
use cndt_model::sketch::text_strokes;

use super::{Item, Style};

/// The drawing signs the single-line font has not: diameter, depth and
/// counterbore, as strokes in a box `height` tall.
fn sign(c: char) -> Option<Vec<Vec<[f64; 2]>>> {
    match c {
        '\u{d8}' => {
            let circle = (0..=16)
                .map(|k| {
                    let (s, co) = cndt_geom::trig::sin_cos_degrees(22.5 * f64::from(k));
                    [0.45 + 0.36 * co, 0.5 + 0.36 * s]
                })
                .collect();
            Some(vec![circle, vec![[0.05, 0.0], [0.85, 1.0]]])
        }
        '\u{21a7}' => Some(vec![
            vec![[0.1, 1.0], [0.8, 1.0]],
            vec![[0.45, 1.0], [0.45, 0.0]],
            vec![[0.2, 0.35], [0.45, 0.0], [0.7, 0.35]],
        ]),
        '\u{2334}' => Some(vec![vec![
            [0.05, 0.75],
            [0.05, 0.0],
            [0.85, 0.0],
            [0.85, 0.75],
        ]]),
        _ => None,
    }
}

/// The strokes of `content` along the X axis from the origin, and how far it
/// runs.
fn flat(content: &str, height: f64) -> (Vec<Vec<[f64; 2]>>, f64) {
    let mut strokes = Vec::new();
    let mut pen = 0.0;
    let mut run = String::new();
    let letters = |run: &mut String, pen: &mut f64, strokes: &mut Vec<Vec<[f64; 2]>>| {
        if run.is_empty() {
            return;
        }
        // An `|` after the run marks where the pen ends, trailing spaces
        // included.
        let origin = Point2::new(*pen, 0.0);
        let with_end = text_strokes(&format!("{run}|"), origin, height, 0.0);
        let end = with_end
            .last()
            .and_then(|s| s.first())
            .map_or(*pen, |p| p.x - height * 4.0 / 21.0);
        for stroke in text_strokes(run, origin, height, 0.0) {
            strokes.push(stroke.iter().map(|p| [p.x, p.y]).collect());
        }
        *pen = end;
        run.clear();
    };
    for c in content.chars() {
        if let Some(shape) = sign(c) {
            letters(&mut run, &mut pen, &mut strokes);
            for stroke in shape {
                strokes.push(
                    stroke
                        .iter()
                        .map(|p| [pen + p[0] * height, p[1] * height])
                        .collect(),
                );
            }
            pen += height;
        } else {
            run.push(c);
        }
    }
    letters(&mut run, &mut pen, &mut strokes);
    (strokes, pen)
}

/// How wide `content` is at a capital height of `height`.
pub(crate) fn width(content: &str, height: f64) -> f64 {
    flat(content, height).1
}

/// Writes `content` with its baseline starting at `at`, made smaller when it
/// would be wider than `room`.
pub(crate) fn put(items: &mut Vec<Item>, content: &str, at: [f64; 2], height: f64, room: f64) {
    let wide = width(content, height);
    let height = if wide > room && wide > 0.0 {
        height * room / wide
    } else {
        height
    };
    turned(items, content, at, height, 0.0);
}

/// Writes `content` turned `angle` degrees about `at`.
pub(crate) fn turned(items: &mut Vec<Item>, content: &str, at: [f64; 2], height: f64, angle: f64) {
    let (sin, cos) = cndt_geom::trig::sin_cos_degrees(angle);
    for stroke in flat(content, height).0 {
        items.push(Item {
            style: Style::Thin,
            points: stroke
                .iter()
                .map(|p| {
                    [
                        at[0] + p[0] * cos - p[1] * sin,
                        at[1] + p[0] * sin + p[1] * cos,
                    ]
                })
                .collect(),
        });
    }
}
