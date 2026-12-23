// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3: drawing sheets (decision 0068). A part is drawn as front, top,
//! right and isometric views with hidden lines and a title block, then
//! written as SVG, PDF or DXF. A sheet is nothing but lines: text is drawn
//! with the single-line font, so all three outputs show the same thing.

mod annotate;
mod section;
mod text;
mod write;

use cndt_kernel::{Body, HiddenLines, Kernel};
use cndt_model::Document;
use cndt_model::drawing::Drawing;
use serde::Serialize;

pub use write::{to_dxf, to_pdf, to_svg};

/// How a line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// An edge in view: thick.
    Visible,
    /// An edge behind the part: thin, dashed.
    Hidden,
    /// Text, dimensions and hatching: thin.
    Thin,
    /// A centre or section line: thin, dash and dot.
    Center,
    /// The sheet's frame and title block.
    Border,
}

/// One line on the sheet, millimetres from its bottom left corner.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// How it is drawn.
    pub style: Style,
    /// The points it runs through.
    pub points: Vec<[f64; 2]>,
}

/// A finished sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sheet {
    /// Millimetres.
    pub width: f64,
    /// Millimetres.
    pub height: f64,
    /// Sheet millimetres per part millimetre.
    pub scale: f64,
    /// Every line, in drawing order.
    pub items: Vec<Item>,
    /// What could not be shown, for the user.
    pub notes: Vec<String>,
}

/// A direction of view.
#[derive(Debug, Clone, Copy)]
pub(crate) struct View {
    name: &'static str,
    /// From the part to the viewer.
    toward: [f64; 3],
    /// To the right on the sheet.
    right: [f64; 3],
}

const HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;
const THIRD: f64 = 0.577_350_269_189_625_8;

/// Third-angle: the top view above the front, the right side to its right.
const VIEWS: [View; 4] = [
    View {
        name: "front",
        toward: [0.0, -1.0, 0.0],
        right: [1.0, 0.0, 0.0],
    },
    View {
        name: "top",
        toward: [0.0, 0.0, 1.0],
        right: [1.0, 0.0, 0.0],
    },
    View {
        name: "right",
        toward: [1.0, 0.0, 0.0],
        right: [0.0, 1.0, 0.0],
    },
    View {
        name: "iso",
        toward: [THIRD, -THIRD, THIRD],
        right: [HALF, HALF, 0.0],
    },
];

/// The frame's distance from the paper's edge.
const MARGIN: f64 = 10.0;
/// Room between views, and round them for dimensions.
const GAP: f64 = 22.0;
/// The title block's size.
const TITLE: (f64, f64) = (130.0, 36.0);
/// Scales tried, largest first, when none is set.
const SCALES: [f64; 13] = [
    20.0, 10.0, 5.0, 2.0, 1.0, 0.5, 0.25, 0.2, 0.1, 0.05, 0.02, 0.01, 0.005,
];

/// A computed view and where it goes.
struct Placed {
    view: View,
    lines: HiddenLines,
    /// Its extent in part millimetres: low and high corners.
    low: [f64; 2],
    high: [f64; 2],
    /// Where its low corner goes on the sheet.
    at: [f64; 2],
}

impl Placed {
    fn size(&self) -> [f64; 2] {
        [self.high[0] - self.low[0], self.high[1] - self.low[1]]
    }

    fn to_sheet(&self, p: [f64; 2], scale: f64) -> [f64; 2] {
        [
            self.at[0] + (p[0] - self.low[0]) * scale,
            self.at[1] + (p[1] - self.low[1]) * scale,
        ]
    }
}

fn extent(lines: &HiddenLines) -> Option<([f64; 2], [f64; 2])> {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for p in lines.visible.iter().chain(&lines.hidden).flatten() {
        for a in 0..2 {
            low[a] = low[a].min(p[a]);
            high[a] = high[a].max(p[a]);
        }
    }
    (low[0] <= high[0] && low[1] <= high[1]).then_some((low, high))
}

/// `1:2`, `2:1`, or the number itself.
fn scale_text(scale: f64) -> String {
    let whole = |v: f64| (v - v.round()).abs() < 1e-9;
    if scale >= 1.0 && whole(scale) {
        format!("{}:1", scale.round())
    } else if scale < 1.0 && whole(1.0 / scale) {
        format!("1:{}", (1.0 / scale).round())
    } else {
        format!("{scale}:1")
    }
}

/// Draws `body` as the document's drawing settings ask.
///
/// # Errors
///
/// A reason when a view cannot be computed or the part has no edges.
pub fn draw(
    document: &Document,
    kernel: &dyn Kernel,
    body: &Body,
    faces: &[Vec<String>],
) -> Result<Sheet, String> {
    let settings: &Drawing = document.drawing();
    let (width, height) = settings.sheet.size();
    let mut notes = Vec::new();
    let mut placed = Vec::new();
    for view in VIEWS {
        let lines = kernel
            .hidden_lines(body, view.toward, view.right)
            .map_err(|e| format!("the {} view could not be drawn: {e}", view.name))?;
        let (low, high) = extent(&lines).ok_or("the part has no edges to draw")?;
        placed.push(Placed {
            view,
            lines,
            low,
            high,
            at: [0.0, 0.0],
        });
    }
    let mut hatched = None;
    if let Some(cut) = settings.section {
        match section::cut(kernel, body, cut) {
            Ok(found) => {
                let view = VIEWS[section::view_of(cut.axis)];
                let lines = kernel
                    .hidden_lines(&found.body, view.toward, view.right)
                    .map_err(|e| format!("the section view could not be drawn: {e}"))?;
                let (low, high) = extent(&lines).ok_or("the section has no edges")?;
                placed.push(Placed {
                    view: View {
                        name: "section",
                        ..view
                    },
                    lines,
                    low,
                    high,
                    at: [0.0, 0.0],
                });
                hatched = Some(found);
            }
            Err(reason) => notes.push(format!("No section view: {reason}.")),
        }
    }
    let (four, extra) = placed.split_at_mut(4);
    let [front, top, right, iso] = four else {
        return Err(String::from("a view is missing"));
    };
    let section_view = extra.first_mut();
    let third = section_view.as_ref().map_or([0.0, 0.0], |v| v.size());
    // The room for the views: above the title block, inside the frame.
    let base = MARGIN + TITLE.1 + 10.0;
    let across = width - 2.0 * MARGIN - 2.0 * GAP;
    let up = height - base - MARGIN - GAP;
    let wide = front.size()[0] + right.size()[0].max(iso.size()[0]) + third[0];
    let tall = front.size()[1].max(right.size()[1]) + top.size()[1].max(iso.size()[1]);
    // The room between the columns.
    let gaps = if section_view.is_some() {
        2.0 * GAP
    } else {
        GAP
    };
    let scale = settings.scale.unwrap_or_else(|| {
        SCALES
            .into_iter()
            .find(|s| wide * s + gaps <= across && tall * s + GAP <= up)
            .unwrap_or(0.001)
    });
    if wide * scale + gaps > across + 1e-6 || tall * scale + GAP > up + 1e-6 {
        notes.push(format!(
            "At {} the views do not fit the sheet; use a smaller scale or larger paper.",
            scale_text(scale)
        ));
    }
    let column = MARGIN + GAP + front.size()[0] * scale + GAP;
    front.at = [MARGIN + GAP, base];
    right.at = [column, base];
    let row = base + front.size()[1].max(right.size()[1]) * scale + GAP;
    top.at = [MARGIN + GAP, row];
    iso.at = [column, row];
    if let Some(view) = section_view {
        let past = column + right.size()[0].max(iso.size()[0]) * scale + GAP;
        view.at = [past, row];
    }

    let mut items = Vec::new();
    for view in &placed {
        let show: &[(Style, &Vec<Vec<[f64; 2]>>)] = &[
            (Style::Hidden, &view.lines.hidden),
            (Style::Visible, &view.lines.visible),
        ];
        for (style, lines) in show {
            // The isometric view reads better without its hidden edges.
            if *style == Style::Hidden
                && (settings.no_hidden || matches!(view.view.name, "iso" | "section"))
            {
                continue;
            }
            for line in *lines {
                items.push(Item {
                    style: *style,
                    points: line.iter().map(|&p| view.to_sheet(p, scale)).collect(),
                });
            }
        }
    }
    if let (Some(found), Some(view)) = (hatched, placed.get(4)) {
        section::hatch(&mut items, &found, view, scale);
        let label = [view.at[0], view.at[1] - 8.0];
        text::put(&mut items, "SECTION", label, 3.0, 60.0);
    }
    if !settings.annotations.is_empty() {
        let mesh = kernel
            .mesh(body, 0.05)
            .map_err(|e| format!("the part could not be measured: {e}"))?;
        let from = annotate::Sources {
            document,
            kernel,
            body,
            faces,
            mesh: &mesh,
            scale,
        };
        let mut stacked = annotate::Stacked::default();
        for entry in &settings.annotations {
            if let Err(reason) =
                annotate::draw(&mut items, &mut stacked, &placed, &from, &entry.annotation)
            {
                notes.push(format!("Annotation {} is left off: {reason}.", entry.id));
            }
        }
    }
    frame(&mut items, document, settings, scale, (width, height));
    Ok(Sheet {
        width,
        height,
        scale,
        items,
        notes,
    })
}

fn line(items: &mut Vec<Item>, style: Style, points: &[[f64; 2]]) {
    items.push(Item {
        style,
        points: points.to_vec(),
    });
}

/// The border and the title block.
fn frame(
    items: &mut Vec<Item>,
    document: &Document,
    settings: &Drawing,
    scale: f64,
    (width, height): (f64, f64),
) {
    let rectangle = |items: &mut Vec<Item>, a: [f64; 2], b: [f64; 2]| {
        line(items, Style::Border, &[a, [b[0], a[1]], b, [a[0], b[1]], a]);
    };
    rectangle(items, [MARGIN, MARGIN], [width - MARGIN, height - MARGIN]);
    let (x0, y0) = (width - MARGIN - TITLE.0, MARGIN);
    let x1 = width - MARGIN;
    rectangle(items, [x0, y0], [x1, y0 + TITLE.1]);
    for y in [9.0, 18.0, 27.0] {
        line(items, Style::Thin, &[[x0, y0 + y], [x1, y0 + y]]);
    }
    let middle = x0 + 70.0;
    line(items, Style::Thin, &[[middle, y0], [middle, y0 + 27.0]]);
    let title = if settings.title.is_empty() {
        document.name()
    } else {
        &settings.title
    };
    text::put(items, title, [x0 + 3.0, y0 + 29.5], 4.0, TITLE.0 - 6.0);
    let units = match document.length_units() {
        cndt_model::LengthUnits::Millimetre => "mm",
        cndt_model::LengthUnits::Inch => "inch",
    };
    let cells = [
        ([x0, 18.0], format!("No. {}", settings.number)),
        ([middle, 18.0], format!("Rev. {}", settings.revision)),
        (
            [x0, 9.0],
            format!("Drawn {} {}", settings.drawn_by, settings.date),
        ),
        ([middle, 9.0], format!("Scale {}", scale_text(scale))),
        ([x0, 0.0], format!("Material {}", settings.material)),
        (
            [middle, 0.0],
            format!("{units}  {}  3rd angle", settings.sheet.name()),
        ),
    ];
    for ([x, y], content) in cells {
        let room = if x < middle { 70.0 } else { TITLE.0 - 70.0 };
        text::put(
            items,
            content.trim_end(),
            [x + 2.0, y0 + y + 3.0],
            3.0,
            room - 4.0,
        );
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_read_as_ratios() {
        assert_eq!(scale_text(2.0), "2:1");
        assert_eq!(scale_text(0.25), "1:4");
        assert_eq!(scale_text(1.0), "1:1");
    }
}
