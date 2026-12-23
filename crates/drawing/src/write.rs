// SPDX-License-Identifier: AGPL-3.0-or-later
//! Writing a sheet as SVG, PDF 1.4 or DXF R12. The same sheet gives the same
//! bytes: no dates, no identifiers.

use std::fmt::Write as _;

use super::{Sheet, Style};

const STYLES: [Style; 5] = [
    Style::Hidden,
    Style::Thin,
    Style::Center,
    Style::Visible,
    Style::Border,
];

/// Line width in millimetres, and the dash pattern.
const fn pen(style: Style) -> (f64, &'static [f64]) {
    match style {
        Style::Visible => (0.35, &[]),
        Style::Hidden => (0.18, &[2.0, 1.0]),
        Style::Thin => (0.18, &[]),
        Style::Center => (0.18, &[6.0, 1.0, 1.0, 1.0]),
        Style::Border => (0.5, &[]),
    }
}

const fn layer(style: Style) -> &'static str {
    match style {
        Style::Visible => "VISIBLE",
        Style::Hidden => "HIDDEN",
        Style::Thin => "THIN",
        Style::Center => "CENTER",
        Style::Border => "BORDER",
    }
}

fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    if text == "-0.000" {
        String::from("0.000")
    } else {
        text
    }
}

/// The sheet as an SVG picture, black on white.
#[must_use]
pub fn to_svg(sheet: &Sheet) -> String {
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}mm\" height=\"{h}mm\">\n\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#fff\"/>\n",
        w = number(sheet.width),
        h = number(sheet.height)
    );
    for style in STYLES {
        let (width, dash) = pen(style);
        let dashes = if dash.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = dash.iter().map(|d| number(*d)).collect();
            format!(" stroke-dasharray=\"{}\"", list.join(" "))
        };
        let _ = writeln!(
            out,
            "<g fill=\"none\" stroke=\"#000\" stroke-width=\"{width}\" stroke-linecap=\"round\"{dashes}>"
        );
        for item in sheet.items.iter().filter(|i| i.style == style) {
            let points: Vec<String> = item
                .points
                .iter()
                .map(|p| format!("{},{}", number(p[0]), number(sheet.height - p[1])))
                .collect();
            let _ = writeln!(out, "<polyline points=\"{}\"/>", points.join(" "));
        }
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    out
}

/// The sheet as a one-page PDF.
#[must_use]
pub fn to_pdf(sheet: &Sheet) -> Vec<u8> {
    // PDF measures in points.
    let pt = |mm: f64| number(mm * 72.0 / 25.4);
    let mut content = String::from("1 J 1 j\n");
    for style in STYLES {
        let (width, dash) = pen(style);
        let list: Vec<String> = dash.iter().map(|d| pt(*d)).collect();
        let _ = writeln!(content, "{} w [{}] 0 d", pt(width), list.join(" "));
        for item in sheet.items.iter().filter(|i| i.style == style) {
            for (i, p) in item.points.iter().enumerate() {
                let op = if i == 0 { "m" } else { "l" };
                let _ = writeln!(content, "{} {} {op}", pt(p[0]), pt(p[1]));
            }
            content.push_str("S\n");
        }
    }
    let objects = [
        String::from("<< /Type /Catalog /Pages 2 0 R >>"),
        String::from("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << >> /Contents 4 0 R >>",
            pt(sheet.width),
            pt(sheet.height)
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n{body}\nendobj\n", i + 1);
    }
    let table = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    );
    out.into_bytes()
}

/// The sheet as a DXF drawing in sheet millimetres, a layer for each line
/// style.
#[must_use]
pub fn to_dxf(sheet: &Sheet) -> String {
    let mut out = String::new();
    let mut pair = |code: u32, value: &str| {
        let _ = writeln!(out, "{code:>3}\n{value}");
    };
    pair(0, "SECTION");
    pair(2, "HEADER");
    pair(9, "$ACADVER");
    pair(1, "AC1009");
    pair(9, "$INSUNITS");
    pair(70, "4");
    pair(0, "ENDSEC");
    pair(0, "SECTION");
    pair(2, "TABLES");
    pair(0, "TABLE");
    pair(2, "LTYPE");
    pair(70, "3");
    let kinds: [(&str, &[f64]); 3] = [
        ("CONTINUOUS", &[]),
        ("DASHED", &[2.0, -1.0]),
        ("DASHDOT", &[6.0, -1.0, 1.0, -1.0]),
    ];
    for (name, pattern) in kinds {
        pair(0, "LTYPE");
        pair(2, name);
        pair(70, "0");
        pair(3, name);
        pair(72, "65");
        pair(73, &pattern.len().to_string());
        pair(40, &number(pattern.iter().map(|d| d.abs()).sum()));
        for d in pattern {
            pair(49, &number(*d));
        }
    }
    pair(0, "ENDTAB");
    pair(0, "TABLE");
    pair(2, "LAYER");
    pair(70, "5");
    for style in STYLES {
        pair(0, "LAYER");
        pair(2, layer(style));
        pair(70, "0");
        pair(62, "7");
        pair(
            6,
            match style {
                Style::Hidden => "DASHED",
                Style::Center => "DASHDOT",
                _ => "CONTINUOUS",
            },
        );
    }
    pair(0, "ENDTAB");
    pair(0, "ENDSEC");
    pair(0, "SECTION");
    pair(2, "ENTITIES");
    for item in &sheet.items {
        for w in item.points.windows(2) {
            pair(0, "LINE");
            pair(8, layer(item.style));
            for (code, value) in [(10, w[0][0]), (20, w[0][1]), (11, w[1][0]), (21, w[1][1])] {
                pair(code, &number(value));
            }
        }
    }
    pair(0, "ENDSEC");
    pair(0, "EOF");
    out
}
