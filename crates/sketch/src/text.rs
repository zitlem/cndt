// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sketch text as single-line strokes (decision 0064), for drawing and for
//! engraving.

use cndt_geom::Point2;
use cndt_geom::trig::sin_cos_degrees;

use crate::hershey::ROMAN_SIMPLEX;

/// The height of a capital in the font's own units.
const CAP: f64 = 21.0;
/// The baseline in the font's units, Y down.
const BASELINE: f64 = 9.0;
/// Baseline to baseline, in capital heights.
const LINE_SPACING: f64 = 1.6;
/// The longest text one entity holds.
pub const MAX_TEXT: usize = 500;

/// The first character the font cannot draw.
#[must_use]
pub fn undrawable(text: &str) -> Option<char> {
    text.chars()
        .find(|&c| !(c == '\n' || (' '..='~').contains(&c)))
}

/// The pen strokes of `text`, each a line through its points. The first
/// line's baseline starts at `at`, capitals are `height` tall, and the whole
/// is turned `angle` degrees anticlockwise about `at`. Characters the font
/// does not have are left out.
#[must_use]
pub fn text_strokes(text: &str, at: Point2, height: f64, angle: f64) -> Vec<Vec<Point2>> {
    let scale = height / CAP;
    let (sin, cos) = sin_cos_degrees(angle);
    let place = |x: f64, y: f64| Point2::new(at.x + x * cos - y * sin, at.y + x * sin + y * cos);
    let value = |c: u8| f64::from(c) - f64::from(b'R');
    let mut strokes = Vec::new();
    for (line, content) in text.split('\n').enumerate() {
        let drop = line as f64 * height * LINE_SPACING;
        let mut pen = 0.0;
        for c in content.chars() {
            let Some(glyph) = u32::from(c)
                .checked_sub(32)
                .and_then(|i| ROMAN_SIMPLEX.get(i as usize))
            else {
                continue;
            };
            let bytes = glyph.as_bytes();
            let (Some(&left), Some(&right)) = (bytes.first(), bytes.get(1)) else {
                continue;
            };
            let mut stroke = Vec::new();
            let (pairs, _) = bytes.get(2..).unwrap_or_default().as_chunks::<2>();
            for &[x, y] in pairs {
                if x == b' ' && y == b'R' {
                    strokes.push(std::mem::take(&mut stroke));
                    continue;
                }
                stroke.push(place(
                    pen + (value(x) - value(left)) * scale,
                    (BASELINE - value(y)) * scale - drop,
                ));
            }
            strokes.push(stroke);
            pen += (value(right) - value(left)) * scale;
        }
    }
    strokes.retain(|s| s.len() > 1);
    strokes
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn bounds(strokes: &[Vec<Point2>]) -> [f64; 4] {
        strokes
            .iter()
            .flatten()
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
                [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
            })
    }

    #[test]
    fn a_capital_is_as_tall_as_asked_and_sits_on_the_baseline() {
        let strokes = text_strokes("H", Point2::new(10.0, 5.0), 7.0, 0.0);
        // Two uprights and a bar.
        assert_eq!(strokes.len(), 3);
        let [left, low, right, high] = bounds(&strokes);
        assert!((low - 5.0).abs() < 1e-9 && (high - 12.0).abs() < 1e-9);
        assert!(left > 10.0 && right < 17.0);
    }

    #[test]
    fn a_quarter_turn_runs_up_the_sheet_and_lines_stack() {
        let flat = bounds(&text_strokes("AB", Point2::new(0.0, 0.0), 10.0, 0.0));
        let turned = bounds(&text_strokes("AB", Point2::new(0.0, 0.0), 10.0, 90.0));
        assert!((turned[3] - flat[2]).abs() < 1e-9 && (turned[0] + flat[3]).abs() < 1e-9);
        let two = bounds(&text_strokes("A\nA", Point2::new(0.0, 0.0), 10.0, 0.0));
        assert!((two[1] + 16.0).abs() < 1e-9);
    }

    #[test]
    fn every_printable_character_draws_but_the_space() {
        for c in '!'..='~' {
            assert!(
                !text_strokes(&c.to_string(), Point2::new(0.0, 0.0), 10.0, 0.0).is_empty(),
                "{c:?}"
            );
        }
        assert!(text_strokes(" ", Point2::new(0.0, 0.0), 10.0, 0.0).is_empty());
        assert_eq!(undrawable("Ø5"), Some('Ø'));
        assert_eq!(undrawable("part 7\nrev B"), None);
    }
}
