// SPDX-License-Identifier: AGPL-3.0-or-later
//! Golden file and read-back for the wire post (decision 0074).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};

use cndt_cam_core::{ArcDirection, Event, Move, Operation, Program, Step};
use cndt_geom::Point3;
use cndt_post::WirePost;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn post() -> WirePost {
    let text = std::fs::read_to_string(root().join("posts/generic-wire.toml")).unwrap();
    WirePost::from_toml(&text).unwrap()
}

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

/// A lead in, a tapered side and corner, a stop, and out.
fn program() -> Program {
    let upper = |x: f64, y: f64, center: Option<Point3>| {
        Step::Event(Event::WireUpper {
            to: p(x, y),
            center,
        })
    };
    let line = |x: f64, y: f64| {
        Step::Move(Move::Linear {
            to: p(x, y),
            feed: 1.0,
        })
    };
    Program {
        name: String::from("Punch"),
        number: 3001,
        work_offset: 2,
        operations: vec![Operation {
            name: String::from("Cut"),
            steps: vec![
                Step::Move(Move::Rapid { to: p(0.0, 15.0) }),
                Step::Event(Event::WireThread),
                upper(0.0, 10.8, None),
                line(0.0, 10.1),
                upper(10.0, 10.8, None),
                line(10.0, 10.1),
                upper(10.8, 10.0, Some(p(10.0, 10.0))),
                Step::Move(Move::Arc {
                    to: p(10.1, 10.0),
                    center: p(10.0, 10.0),
                    direction: ArcDirection::Clockwise,
                    feed: 1.0,
                }),
                Step::Event(Event::ProgramStop { optional: false }),
                upper(0.0, 15.0, None),
                line(0.0, 15.0),
                Step::Event(Event::WireCut),
            ],
        }],
    }
}

#[test]
fn a_tapered_cut_matches_golden_and_reads_back() {
    let program = program();
    let output = post().run(&program, "0.0.0-golden", &[]).unwrap();
    let path = root().join("crates/post/tests/golden/generic-wire.nc");
    if std::env::var_os("CNDT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &output).unwrap();
    } else {
        assert_eq!(output, std::fs::read_to_string(&path).unwrap());
    }
    assert_eq!(post().differs(&program, &output), None);
    for (from, to) in [("U10.8", "U11.8"), ("M60", "M50"), ("G2 ", "G3 ")] {
        let tampered = output.replacen(from, to, 1);
        assert_ne!(tampered, output, "{from}");
        assert!(post().differs(&program, &tampered).is_some(), "{from}");
    }
}
