// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text on a sheet, as strokes of the single-line font.

use cndt_geom::Point2;
use cndt_model::sketch::text_strokes;

use super::{Item, Style};

/// How wide `content` is at a capital height of `height`.
pub(crate) fn width(content: &str, height: f64) -> f64 {
    text_strokes(content, Point2::new(0.0, 0.0), height, 0.0)
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(0.0, f64::max)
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
    for stroke in text_strokes(content, Point2::new(at[0], at[1]), height, angle) {
        items.push(Item {
            style: Style::Thin,
            points: stroke.iter().map(|p| [p.x, p.y]).collect(),
        });
    }
}
