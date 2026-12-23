// SPDX-License-Identifier: AGPL-3.0-or-later
//! Timings of the slow jobs, through the public API. Ignored by default:
//!
//! ```text
//! cargo test --release -p cndt-api --test timings -- --ignored --nocapture
//! ```
//!
//! `CNDT_TIMINGS_RUNS` sets how often each job runs (5 if unset).
//! `CNDT_TIMINGS_OUT` names a directory that gets everything the jobs made
//! (G-code, toolpaths, meshes, simulation results), so two versions can be
//! compared byte for byte with `diff -r`. `CNDT_TIMINGS_ONLY` runs only the
//! jobs whose name contains it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::time::Instant;

use cndt_api::Api;
use serde_json::{Value, json};

struct Session {
    api: Api,
}

impl Session {
    fn new() -> Self {
        Self { api: Api::new() }
    }

    fn call(&mut self, request: Value) -> Value {
        let reply: Value =
            serde_json::from_str(&self.api.handle_json(&request.to_string())).unwrap();
        assert_eq!(reply["ok"], true, "{request}: {reply}");
        reply["result"].clone()
    }

    fn exec(&mut self, command: &str, args: Value) -> Value {
        self.call(json!({"method": "execute", "command": command, "args": args}))
    }

    /// A rectangle sketched on XY and extruded, as sketch and feature `n`.
    fn block(&mut self, sketch: u32, from: [f64; 2], to: [f64; 2], extrude: Value) -> Value {
        self.exec("sketch.create", json!({"plane": "xy"}));
        self.exec(
            "sketch.add_rectangle",
            json!({"sketch": sketch, "from": {"x": from[0], "y": from[1]}, "to": {"x": to[0], "y": to[1]}}),
        );
        let mut args = extrude;
        args["sketch"] = json!(sketch);
        self.exec("feature.extrude", args)
    }
}

/// The name of the first face whose name starts with `prefix`.
fn face(state: &Value, prefix: &str) -> String {
    state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .find(|name| name.starts_with(prefix))
        .unwrap()
        .to_owned()
}

/// A 300 × 200 × 20 plate with rounded top edges, 30 blind pockets, each a
/// feature of its own, and 96 through holes. Also gives the pocket floors.
fn large_part() -> (Session, Vec<String>) {
    let mut s = Session::new();
    s.exec("document.rename", json!({"name": "Large plate"}));
    let state = s.block(0, [0.0, 0.0], [300.0, 200.0], json!({"distance": 20}));
    let top = face(&state, "f0/end/");
    s.exec("feature.fillet", json!({"faces": [top], "radius": 2}));
    let mut sketch = 1;
    let mut floors = Vec::new();
    for row in 0..5 {
        for column in 0..6 {
            let x = 12.0 + 48.0 * f64::from(column);
            let y = 12.0 + 38.0 * f64::from(row);
            let state = s.block(
                sketch,
                [x, y],
                [x + 26.0, y + 20.0],
                json!({"distance": 8, "operation": "cut"}),
            );
            // The fillet is feature 1, so the pockets start at 2.
            floors.push(face(&state, &format!("f{}/end/", sketch + 1)));
            sketch += 1;
        }
    }
    s.exec("sketch.create", json!({"plane": "xy"}));
    for row in 0..8 {
        for column in 0..12 {
            let x = 44.0 + 48.0 * f64::from(column / 2) + 8.0 * f64::from(column % 2);
            let y = 14.0 + 24.0 * f64::from(row);
            s.exec(
                "sketch.add_circle",
                json!({"sketch": sketch, "center": {"x": x, "y": y}, "radius": 3}),
            );
        }
    }
    s.exec(
        "feature.extrude",
        json!({"sketch": sketch, "distance": 25, "operation": "cut"}),
    );
    (s, floors)
}

/// A plate with a 120 × 70 pocket, cleared by one adaptive pocket.
fn adaptive_part() -> Session {
    let mut s = Session::new();
    s.block(0, [0.0, 0.0], [150.0, 100.0], json!({"distance": 20}));
    let state = s.block(
        1,
        [15.0, 15.0],
        [135.0, 85.0],
        json!({"distance": 8, "operation": "cut"}),
    );
    let floor = face(&state, "f1/end/");
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "bottom"}));
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "adaptive": true}),
    );
    s
}

fn ball(s: &mut Session) {
    s.exec(
        "cam.set_tool",
        json!({"number": 20, "kind": "ball_mill", "diameter": 6, "rpm": 10000, "feed": 1500, "description": "6 mm ball end mill"}),
    );
}

/// An 80 × 60 × 25 block with its top edges filleted 10 mm, one top setup.
fn rounded_part() -> Session {
    let mut s = Session::new();
    let state = s.block(0, [0.0, 0.0], [80.0, 60.0], json!({"distance": 25}));
    let top = face(&state, "f0/end/");
    s.exec("feature.fillet", json!({"faces": [top], "radius": 10}));
    s.exec("cam.set_stock", json!({"side": 1, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "top"}));
    ball(&mut s);
    s
}

/// A block with a pocket, roughed, then pencil passes along its corners.
fn pencil_part() -> Session {
    let mut s = Session::new();
    s.block(0, [0.0, 0.0], [80.0, 60.0], json!({"distance": 20}));
    s.block(
        1,
        [10.0, 10.0],
        [70.0, 50.0],
        json!({"distance": 8, "operation": "cut"}),
    );
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "bottom"}));
    ball(&mut s);
    s.exec("cam.add_operation", json!({"setup": 0, "type": "rough"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "pencil"}));
    s
}

struct Bench {
    runs: usize,
    out: Option<PathBuf>,
    only: Option<String>,
}

impl Bench {
    /// Runs `job` `runs` times, prints the median and spread, keeps what it
    /// made and fails if two runs made different bytes.
    fn time(&self, name: &str, mut job: impl FnMut() -> Vec<u8>) {
        if self.only.as_ref().is_some_and(|only| !name.contains(only)) {
            return;
        }
        let mut seconds = Vec::new();
        let mut made: Option<Vec<u8>> = None;
        for _ in 0..self.runs {
            let start = Instant::now();
            let output = job();
            seconds.push(start.elapsed().as_secs_f64());
            if let Some(first) = &made {
                assert!(*first == output, "{name}: two runs made different output");
            }
            made = Some(output);
        }
        seconds.sort_by(f64::total_cmp);
        let made = made.unwrap();
        println!(
            "timing {name:<24} median {:>8.3} s  min {:>8.3}  max {:>8.3}  {} bytes",
            seconds[seconds.len() / 2],
            seconds[0],
            seconds[seconds.len() - 1],
            made.len()
        );
        if let Some(out) = &self.out {
            std::fs::create_dir_all(out).unwrap();
            std::fs::write(out.join(name), made).unwrap();
        }
    }
}

fn post(s: &mut Session) -> Vec<u8> {
    let reply =
        s.call(json!({"method": "post", "post": "mazak-smoothg", "setup": 0, "override": true}));
    reply["gcode"].as_str().unwrap().as_bytes().to_vec()
}

#[test]
#[ignore = "timings; run by hand in release"]
fn timings() {
    let bench = Bench {
        runs: std::env::var("CNDT_TIMINGS_RUNS")
            .ok()
            .and_then(|n| n.parse().ok())
            .filter(|n| *n > 0)
            .unwrap_or(5),
        out: std::env::var_os("CNDT_TIMINGS_OUT").map(PathBuf::from),
        only: std::env::var("CNDT_TIMINGS_ONLY").ok(),
    };

    // Rebuild: opening the saved file rebuilds the whole timeline.
    let (mut large, floors) = large_part();
    let file = std::env::temp_dir().join(format!("cndt-timings-{}.cndt", std::process::id()));
    large.call(json!({"method": "save_as", "path": file}));
    bench.time("rebuild-large-part", || {
        let mut s = Session::new();
        s.call(json!({"method": "open", "path": file}));
        s.api.body_mesh().unwrap()
    });
    std::fs::remove_file(&file).unwrap();

    // Simulation: face the large plate and clear ten of its pockets.
    large.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    large.exec("cam.add_setup", json!({"side": "bottom"}));
    large.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    for floor in floors.iter().take(10) {
        large.exec(
            "cam.add_operation",
            json!({"setup": 0, "type": "pocket", "floor": floor}),
        );
    }
    bench.time("simulate-large-part", || {
        large
            .call(json!({"method": "simulate", "setup": 0}))
            .to_string()
            .into_bytes()
    });
    bench.time("post-large-part", || post(&mut large));

    let mut adaptive = adaptive_part();
    bench.time("adaptive-toolpath", || {
        adaptive.api.toolpath_preview(Some(0)).unwrap()
    });
    bench.time("adaptive-post", || post(&mut adaptive));

    let kinds = [
        (
            "surface",
            json!({"setup": 0, "type": "surface", "stepover": 0.5}),
        ),
        (
            "rough",
            json!({"setup": 0, "type": "rough", "stepdown": 1.0}),
        ),
    ];
    for (kind, operation) in kinds {
        let mut s = rounded_part();
        s.exec("cam.add_operation", operation);
        bench.time(&format!("3d-{kind}-toolpath"), || {
            s.api.toolpath_preview(Some(0)).unwrap()
        });
        bench.time(&format!("3d-{kind}-post"), || post(&mut s));
    }
    let mut s = rounded_part();
    s.exec("cam.add_operation", json!({"setup": 0, "type": "rough"}));
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "waterline", "stepdown": 0.5}),
    );
    bench.time("3d-waterline-toolpath", || {
        s.api.toolpath_preview(Some(0)).unwrap()
    });
    let s = pencil_part();
    bench.time("3d-pencil-toolpath", || {
        s.api.toolpath_preview(Some(0)).unwrap()
    });
}
