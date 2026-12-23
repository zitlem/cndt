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
    /// Times `job` on the project `part` holds, `runs` times, each in a
    /// session of its own, opened from the saved file: no run sees what an
    /// earlier one left behind. `meshed` draws the part first, as the app
    /// does before anything else (that changes some toolpaths). Prints the
    /// median and spread, keeps what was made and fails if two runs differ.
    fn time(
        &self,
        name: &str,
        part: &mut Session,
        meshed: bool,
        job: impl Fn(&mut Session) -> Vec<u8>,
    ) {
        if self.only.as_ref().is_some_and(|only| !name.contains(only)) {
            return;
        }
        let file =
            std::env::temp_dir().join(format!("cndt-timings-{}-{name}.cndt", std::process::id()));
        part.call(json!({"method": "save_as", "path": file}));
        let mut seconds = Vec::new();
        let mut made: Option<Vec<u8>> = None;
        for _ in 0..self.runs {
            let mut s = Session::new();
            s.call(json!({"method": "open", "path": file}));
            if meshed {
                s.api.body_mesh().unwrap();
            }
            let start = Instant::now();
            let output = job(&mut s);
            seconds.push(start.elapsed().as_secs_f64());
            if let Some(first) = &made {
                assert!(*first == output, "{name}: two runs made different output");
            }
            made = Some(output);
        }
        std::fs::remove_file(&file).unwrap();
        self.report(name, seconds, made.unwrap());
    }

    /// Times opening the saved project, which rebuilds the whole timeline.
    fn time_open(&self, name: &str, part: &mut Session) {
        if self.only.as_ref().is_some_and(|only| !name.contains(only)) {
            return;
        }
        let file =
            std::env::temp_dir().join(format!("cndt-timings-{}-{name}.cndt", std::process::id()));
        part.call(json!({"method": "save_as", "path": file}));
        let mut seconds = Vec::new();
        let mut made: Option<Vec<u8>> = None;
        for _ in 0..self.runs {
            let mut s = Session::new();
            let start = Instant::now();
            s.call(json!({"method": "open", "path": file}));
            seconds.push(start.elapsed().as_secs_f64());
            let mesh = s.api.body_mesh().unwrap();
            if let Some(first) = &made {
                assert!(*first == mesh, "{name}: two runs made different output");
            }
            made = Some(mesh);
        }
        std::fs::remove_file(&file).unwrap();
        self.report(name, seconds, made.unwrap());
    }

    fn report(&self, name: &str, mut seconds: Vec<f64>, made: Vec<u8>) {
        seconds.sort_by(f64::total_cmp);
        println!(
            "timing {name:<28} median {:>8.3} s  min {:>8.3}  max {:>8.3}  {} bytes",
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

fn toolpath(s: &mut Session) -> Vec<u8> {
    s.api.toolpath_preview(Some(0)).unwrap()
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

    let (mut large, floors) = large_part();
    bench.time_open("rebuild-large-part", &mut large);

    // Simulation: face the large plate and clear ten of its pockets.
    large.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    large.exec("cam.add_setup", json!({"side": "bottom"}));
    large.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    large.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "contour", "face": "f0/end/0"}),
    );
    for floor in floors.iter().take(10) {
        large.exec(
            "cam.add_operation",
            json!({"setup": 0, "type": "pocket", "floor": floor}),
        );
    }
    bench.time("simulate-large-part", &mut large, false, |s| {
        s.call(json!({"method": "simulate", "setup": 0}))
            .to_string()
            .into_bytes()
    });
    bench.time("post-large-part", &mut large, false, post);

    let mut adaptive = adaptive_part();
    bench.time("adaptive-toolpath", &mut adaptive, false, toolpath);
    bench.time("adaptive-post", &mut adaptive, false, post);

    let mut surface = rounded_part();
    surface.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "surface", "stepover": 0.5}),
    );
    bench.time("3d-surface-toolpath", &mut surface, false, toolpath);
    bench.time("3d-surface-meshed-toolpath", &mut surface, true, toolpath);
    bench.time("3d-surface-post", &mut surface, false, post);

    let mut rough = rounded_part();
    rough.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "rough", "stepdown": 1.0}),
    );
    bench.time("3d-rough-toolpath", &mut rough, false, toolpath);
    bench.time("3d-rough-post", &mut rough, false, post);

    let mut waterline = rounded_part();
    waterline.exec("cam.add_operation", json!({"setup": 0, "type": "rough"}));
    waterline.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "waterline", "stepdown": 0.5}),
    );
    bench.time("3d-waterline-toolpath", &mut waterline, false, toolpath);
    let mut pencil = pencil_part();
    bench.time("3d-pencil-toolpath", &mut pencil, false, toolpath);
}
