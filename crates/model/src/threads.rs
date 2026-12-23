// SPDX-License-Identifier: AGPL-3.0-or-later
//! Thread sizes, for tapped holes.
//!
//! ISO metric coarse threads (ISO 261 sizes, ISO 724 basic dimensions), and
//! Unified inch threads, coarse and fine (ASME B1.1 sizes). A metric tap drill
//! is the major diameter minus the pitch, the usual rule for about 75 % thread
//! engagement; a Unified one is the standard number, letter or fraction drill
//! for the size, since a drill is matched by its exact diameter.

/// One thread size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadSize {
    /// Its name, such as `M6x1.0`.
    pub designation: &'static str,
    /// Major (nominal) diameter in millimetres.
    pub major: f64,
    /// Pitch in millimetres.
    pub pitch: f64,
    /// The tap drill in millimetres, or 0 for the metric rule.
    pub drill: f64,
}

impl ThreadSize {
    /// The tap drill diameter in millimetres.
    #[must_use]
    pub fn tap_drill(&self) -> f64 {
        if self.drill > 0.0 {
            self.drill
        } else {
            self.major - self.pitch
        }
    }
}

/// ISO metric coarse threads, M1.6 to M24.
pub const METRIC_COARSE: &[ThreadSize] = &[
    ThreadSize {
        designation: "M1.6x0.35",
        major: 1.6,
        pitch: 0.35,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M2x0.4",
        major: 2.0,
        pitch: 0.4,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M2.5x0.45",
        major: 2.5,
        pitch: 0.45,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M3x0.5",
        major: 3.0,
        pitch: 0.5,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M4x0.7",
        major: 4.0,
        pitch: 0.7,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M5x0.8",
        major: 5.0,
        pitch: 0.8,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M6x1.0",
        major: 6.0,
        pitch: 1.0,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M8x1.25",
        major: 8.0,
        pitch: 1.25,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M10x1.5",
        major: 10.0,
        pitch: 1.5,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M12x1.75",
        major: 12.0,
        pitch: 1.75,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M14x2.0",
        major: 14.0,
        pitch: 2.0,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M16x2.0",
        major: 16.0,
        pitch: 2.0,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M20x2.5",
        major: 20.0,
        pitch: 2.5,
        drill: 0.0,
    },
    ThreadSize {
        designation: "M24x3.0",
        major: 24.0,
        pitch: 3.0,
        drill: 0.0,
    },
];

/// A Unified thread from its sizes in inches and threads per inch.
const fn unified(designation: &'static str, major: f64, per_inch: f64, drill: f64) -> ThreadSize {
    ThreadSize {
        designation,
        major: major * 25.4,
        pitch: 25.4 / per_inch,
        drill: drill * 25.4,
    }
}

/// Unified coarse and fine threads, #4-40 to 3/4-10.
pub const UNIFIED: &[ThreadSize] = &[
    unified("#4-40", 0.112, 40.0, 0.089),
    unified("#6-32", 0.138, 32.0, 0.1065),
    unified("#8-32", 0.164, 32.0, 0.136),
    unified("#10-24", 0.19, 24.0, 0.1495),
    unified("#10-32", 0.19, 32.0, 0.159),
    unified("1/4-20", 0.25, 20.0, 0.201),
    unified("1/4-28", 0.25, 28.0, 0.213),
    unified("5/16-18", 0.3125, 18.0, 0.257),
    unified("5/16-24", 0.3125, 24.0, 0.272),
    unified("3/8-16", 0.375, 16.0, 0.3125),
    unified("3/8-24", 0.375, 24.0, 0.332),
    unified("7/16-14", 0.4375, 14.0, 0.368),
    unified("1/2-13", 0.5, 13.0, 0.421875),
    unified("1/2-20", 0.5, 20.0, 0.453125),
    unified("5/8-11", 0.625, 11.0, 0.53125),
    unified("3/4-10", 0.75, 10.0, 0.65625),
];

/// Looks up a thread by name: `M6`, `m6`, `M6x1`, `M6x1.0` and `M6 x 1.0`
/// all find M6 × 1.0. A pitch that is given must match. `1/4-20` and
/// `1/4-20 UNC` find the Unified thread.
#[must_use]
pub fn thread(name: &str) -> Option<&'static ThreadSize> {
    let compact: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    let Some(rest) = compact.strip_prefix('M') else {
        // `1/4-20`, with or without `UNC` or `UNF` after it.
        let bare = compact
            .strip_suffix("UNC")
            .or_else(|| compact.strip_suffix("UNF"))
            .unwrap_or(&compact);
        return UNIFIED.iter().find(|t| t.designation == bare);
    };
    let (major, pitch) = match rest.split_once('X') {
        Some((m, p)) => (m.parse::<f64>().ok()?, Some(p.parse::<f64>().ok()?)),
        None => (rest.parse::<f64>().ok()?, None),
    };
    METRIC_COARSE.iter().find(|t| {
        (t.major - major).abs() < 1e-9 && pitch.is_none_or(|p| (t.pitch - p).abs() < 1e-9)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;

    #[test]
    fn test_block_threads() {
        for name in ["M6", "m6", "M6x1", "M6x1.0", "M6 x 1.0"] {
            let t = thread(name).unwrap();
            assert_eq!(t.designation, "M6x1.0");
            assert!((t.tap_drill() - 5.0).abs() < 1e-12);
        }
        assert!((thread("M5").unwrap().tap_drill() - 4.2).abs() < 1e-12);
        assert!(
            thread("M6x0.75").is_none(),
            "fine pitch is not in the coarse table"
        );
        assert!(thread("M7").is_none());
        assert!(thread("6").is_none());
    }

    #[test]
    fn unified_threads_take_their_standard_drills() {
        for name in ["1/4-20", "1/4-20 UNC", "1/4-20unc"] {
            let t = thread(name).unwrap();
            assert!((t.tap_drill() - 0.201 * 25.4).abs() < 1e-12);
            assert!((t.pitch - 1.27).abs() < 1e-12);
        }
        assert!(thread("#10-32").is_some());
        assert!(thread("1/4-21").is_none());
    }
}
