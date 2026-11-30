// SPDX-License-Identifier: AGPL-3.0-or-later
//! A setup on the part's right side, turned to by the B table (decision
//! 0019): a block 60 × 40 × 30 with a hole drilled into its right face.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

struct Session {
    api: Api,
}

impl Session {
    fn call(&mut self, request: Value) -> Value {
        serde_json::from_str(&self.api.handle_json(&request.to_string())).unwrap()
    }

    fn exec(&mut self, command: &str, args: Value) -> Value {
        let reply = self.call(json!({"method": "execute", "command": command, "args": args}));
        assert_eq!(reply["ok"], true, "{command} {args}: {reply}");
        reply["result"].clone()
    }
}

fn check_golden(name: &str, output: &str) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.nc"));
    if std::env::var_os("CNDT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, output).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        output == expected,
        "{name}: output differs from {}; if intended, regenerate and review.\n--- got ---\n{output}",
        path.display()
    );
}

/// A frame vector (an array) or point (an object with x, y and z).
fn vec3(v: &Value) -> [f64; 3] {
    if v.is_object() {
        return ["x", "y", "z"].map(|k| v[k].as_f64().unwrap());
    }
    [0, 1, 2].map(|i| v[i].as_f64().unwrap())
}

#[test]
fn a_hole_in_the_right_side_on_the_b_table() {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Side block"}));
    s.exec("sketch.create", json!({"plane": "xy", "name": "Outline"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    let state = s.exec("feature.extrude", json!({"sketch": 0, "distance": 30}));

    // The right face: the side face whose sketch frame looks along +X.
    let faces: Vec<String> = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .filter(|name| name.starts_with("f0/side/"))
        .map(str::to_owned)
        .collect();
    let mut found = None;
    for face in faces {
        let state = s.exec("sketch.create", json!({"face": face}));
        let id = state["document"]["next_sketch"].as_u64().unwrap() - 1;
        let frame = &state["sketch_frames"][id.to_string()]["frame"];
        if (vec3(&frame["normal"])[0] - 1.0).abs() < 1e-9 {
            found = Some((id, frame.clone()));
            break;
        }
        s.exec("sketch.delete", json!({"sketch": id}));
    }
    let (sketch, frame) = found.expect("a face looking along +X");
    // A point at model (60, 20, 15), in the face sketch's coordinates.
    let (o, x, y) = (vec3(&frame["origin"]), vec3(&frame["x"]), vec3(&frame["y"]));
    let d = [60.0 - o[0], 20.0 - o[1], 15.0 - o[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    s.exec(
        "sketch.add_point",
        json!({"sketch": sketch, "at": {"x": dot(d, x), "y": dot(d, y)}}),
    );
    let state = s.exec(
        "feature.hole",
        json!({"sketch": sketch, "diameter": 6.6, "depth": 12, "name": "Side hole"}),
    );
    assert_eq!(state["feature_status"]["1"]["state"], "ok", "{state}");

    // A pocket from the top, 20 × 10 × 8: its left wall faces +X, towards
    // the right side, but the part covers it from there.
    let top = s.exec("sketch.create", json!({"plane": "xy", "name": "Pocket"}));
    let pocket = top["document"]["next_sketch"].as_u64().unwrap() - 1;
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": pocket, "from": {"x": 20, "y": 15}, "to": {"x": 40, "y": 25}}),
    );
    let state = s.exec(
        "feature.extrude",
        json!({"sketch": pocket, "distance": 8, "operation": "cut"}),
    );
    assert_eq!(state["feature_status"]["2"]["state"], "ok", "{state}");
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 3}));
    let state = s.exec(
        "cam.add_setup",
        json!({"side": "right", "index": 90, "work_offset": 2}),
    );
    assert_eq!(
        state["document"]["cam"]["setups"][0]["setup"]["name"],
        "Setup 1 (right)"
    );
    // Detection from the right offers the hole, but no pocket: the wall
    // of the top pocket faces this side but is covered by the part.
    let detected = s.call(json!({"method": "detect", "setup": 0}));
    let operations = detected["result"]["operations"].as_array().unwrap();
    assert!(
        operations.iter().any(|o| o["type"] == "holes"),
        "{detected}"
    );
    assert!(
        operations.iter().all(|o| o["type"] != "pocket"),
        "{detected}"
    );
    assert!(
        detected["result"]["notes"].to_string().contains("covered"),
        "{detected}"
    );
    s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));

    // Posted on the HCN-5000: the table turns to B90, then the hole is
    // drilled at program (15, 20): the part turned about Y puts model
    // (60, 20, 15) at (−15, 20, 60), and the work offset is the turned
    // part's front-left corner, (−30, 0, 60).
    let reply = s.call(
        json!({"method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setup": 0}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(gcode.contains("G0 B90."), "{gcode}");
    assert!(gcode.contains("G55"), "{gcode}");
    let drills: Vec<&str> = gcode
        .lines()
        .filter(|l| l.contains(" G81 ") || l.contains(" G83 "))
        .collect();
    assert!(!drills.is_empty(), "{gcode}");
    assert!(drills.iter().all(|l| l.contains("X15. Y20.")), "{drills:?}");
    let notes = reply["result"]["notes"].to_string();
    assert!(notes.contains("which way B turns"), "{notes}");
    assert!(notes.contains("columns along three axes"), "{notes}");
    check_golden("side-block-right-b90-mazak-smoothg", gcode);

    // Simulated on the turned part: the hole is cut, and no rapid hits.
    let sim = s.call(json!({"method": "simulate", "setup": 0, "cell": 0.5}));
    assert_eq!(sim["ok"], true, "{sim}");
    // The one finding: the spot drill's cone breaks the mouth of a hole
    // the model leaves sharp, as it would on the top side. A review item.
    for gouge in sim["result"]["gouges"].as_array().unwrap() {
        assert_eq!(gouge["operation"], "Spot drill", "{sim}");
        assert!(gouge["depth"].as_f64().unwrap() < 0.5, "{sim}");
    }
    assert_eq!(sim["result"]["collisions"], json!([]), "{sim}");
    let verify = s.call(json!({"method": "verify", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setups": [0]}));
    assert_ne!(verify["result"]["verdict"], "problems", "{verify}");
    // Verification reads the posted G-code back and simulates it too.
    let text = verify["result"]["text"].as_str().unwrap();
    assert!(
        text.contains("Posted G-code read back and simulated: it cuts what was planned"),
        "{text}"
    );

    // A post with a bug, X and Y swapped in its drilling cycle: the plan
    // and its simulation are fine, but the G-code drills somewhere else,
    // and verification says so as a problem.
    let shipped =
        s.call(json!({"method": "post_source", "post": "mazak-smoothg"}))["result"]["text"]
            .as_str()
            .unwrap()
            .to_owned();
    let buggy = shipped.replace("drill = \"G81 X{x} Y{y}", "drill = \"G81 X{y} Y{x}");
    assert_ne!(buggy, shipped);
    let verify = s.call(json!({"method": "verify", "definition": buggy, "machine": "mazak-hcn-5000", "setups": [0]}));
    assert_eq!(verify["result"]["verdict"], "problems", "{verify}");
    assert!(
        verify["result"]["problems"]
            .to_string()
            .contains("does not cut what was planned"),
        "{verify}"
    );

    // The setup sheet gives the right side's zero in model coordinates:
    // the turned part's (−30, 0, 60) is model (60, 0, 30).
    let sheet = s.call(json!({"method": "setup_sheet", "post": "mazak-smoothg", "setups": [0]}));
    let html = sheet["result"]["html"].as_str().unwrap();
    assert!(
        html.contains("<th>Zero in model coordinates</th><td>X60 Y0 Z30</td>"),
        "{html}"
    );
    assert!(
        html.contains("none entered: no fixture was checked"),
        "{html}"
    );

    // Stock carried between sides (decision 0019): a top setup facing 2 mm
    // off the top, then another right-side setup facing the right. After
    // the top one, the right facing has 2 mm less height to cut: about
    // 2 (deep) × 44 (wide) × 2 (high) mm³ less.
    s.exec("cam.add_setup", json!({"side": "top", "work_offset": 3}));
    s.exec("cam.add_operation", json!({"setup": 1, "type": "face"}));
    s.exec("cam.add_setup", json!({"side": "right", "work_offset": 4}));
    s.exec("cam.add_operation", json!({"setup": 2, "type": "face"}));
    let removed = |s: &mut Session, after: Value| {
        let sim = s.call(json!({"method": "simulate", "setup": 2, "cell": 0.5, "after": after}));
        assert_eq!(sim["ok"], true, "{sim}");
        sim["result"]["removed"].as_f64().unwrap()
    };
    let alone = removed(&mut s, json!([]));
    let carried = removed(&mut s, json!([1]));
    assert!(
        (alone - carried - 176.0).abs() < 20.0,
        "alone {alone}, after the top {carried}"
    );
    // And the other way: the top facing after the right one has the
    // corner already gone.
    let top_alone = {
        let sim = s.call(json!({"method": "simulate", "setup": 1, "cell": 0.5, "after": []}));
        sim["result"]["removed"].as_f64().unwrap()
    };
    let top_after = {
        let sim = s.call(json!({"method": "simulate", "setup": 1, "cell": 0.5, "after": [2]}));
        sim["result"]["removed"].as_f64().unwrap()
    };
    assert!(
        top_after < top_alone - 100.0,
        "alone {top_alone}, after {top_after}"
    );

    // Drawn in the model's own coordinates: the drill goes into the right
    // face at y 20, z 15, from x 60 inwards.
    let path = s.api.toolpath_preview(Some(0)).unwrap();
    let count = u32::from_le_bytes(path[8..12].try_into().unwrap()) as usize;
    // The segments are the last `count * 25` bytes (after the operation names).
    let first_segment = path.len() - count * 25;
    let mut deepest = f64::INFINITY;
    for k in 0..count {
        let at = first_segment + k * 25;
        let f = |i: usize| {
            f64::from(f32::from_le_bytes(
                path[at + 1 + 4 * i..at + 5 + 4 * i].try_into().unwrap(),
            ))
        };
        let (to_x, to_y, to_z) = (f(3), f(4), f(5));
        if path[at] == 1 && (to_y - 20.0).abs() < 1e-3 && (to_z - 15.0).abs() < 1e-3 {
            deepest = deepest.min(to_x);
        }
    }
    // The posted G-code drawn back (a backplot) goes to the same depth.
    let posted = s
        .api
        .posted_preview(Some(0), "mazak-smoothg", None)
        .unwrap();
    let count = u32::from_le_bytes(posted[8..12].try_into().unwrap()) as usize;
    let operations = u32::from_le_bytes(posted[12..16].try_into().unwrap());
    assert!(
        operations >= 2,
        "one operation per tool: spot drill and drill"
    );
    let first_segment = posted.len() - count * 25;
    let mut posted_deepest = f64::INFINITY;
    for k in 0..count {
        let at = first_segment + k * 25;
        let f = |i: usize| {
            f64::from(f32::from_le_bytes(
                posted[at + 1 + 4 * i..at + 5 + 4 * i].try_into().unwrap(),
            ))
        };
        if posted[at] == 1 && (f(4) - 20.0).abs() < 1e-3 && (f(5) - 15.0).abs() < 1e-3 {
            posted_deepest = posted_deepest.min(f(3));
        }
        // Nothing drawn from the unknown height after homing.
        assert!(f(2).abs() < 200.0 && f(5).abs() < 200.0, "segment {k}");
    }
    assert!(
        (posted_deepest - deepest).abs() < 1e-3,
        "{posted_deepest} vs {deepest}"
    );
    // GRBL asks for its tools in comments; those are read as tool changes.
    let grbl = s.api.posted_preview(Some(1), "grbl", None).unwrap();
    assert_eq!(&grbl[..8], b"CNDTTPH2");

    // 12 deep to the full diameter, plus the 118° point: 3.3 / tan 59°.
    let point = 3.3 / 59f64.to_radians().tan();
    assert!(
        (deepest - (60.0 - 12.0 - point)).abs() < 1e-3,
        "deepest cut at model x {deepest}"
    );
}

/// A block with a 45° face on its upper right edge and a hole square into
/// it; a setup turned 45° about Y (decision 0032) drills it straight in.
#[test]
fn a_hole_in_a_45_degree_face_on_a_turned_setup() {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Bevelled block"}));
    // The profile in the XZ plane, extruded along Y.
    let state = s.exec("sketch.create", json!({"plane": "xz", "name": "Profile"}));
    let frame = state["sketch_frames"]["0"]["frame"].clone();
    let (o, x, y) = (vec3(&frame["origin"]), vec3(&frame["x"]), vec3(&frame["y"]));
    let local = |p: [f64; 3]| {
        let d = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        json!({"x": dot(d, x), "y": dot(d, y)})
    };
    let corners = [
        [0.0, 0.0, 0.0],
        [60.0, 0.0, 0.0],
        [60.0, 0.0, 15.0],
        [45.0, 0.0, 30.0],
        [0.0, 0.0, 30.0],
    ];
    let mut ids = Vec::new();
    for c in corners {
        let state = s.exec("sketch.add_point", json!({"sketch": 0, "at": local(c)}));
        ids.push(
            state["document"]["sketches"]["0"]["sketch"]["next_entity"]
                .as_u64()
                .unwrap()
                - 1,
        );
    }
    for k in 0..ids.len() {
        s.exec(
            "sketch.add_line",
            json!({"sketch": 0, "start": ids[k], "end": ids[(k + 1) % ids.len()]}),
        );
    }
    // Into +Y, whichever way the XZ plane's normal points.
    let normal = vec3(&frame["normal"]);
    let state = s.exec(
        "feature.extrude",
        json!({"sketch": 0, "distance": 40.0 * normal[1].signum()}),
    );
    let bounds = &state["body"]["bounds"];
    assert!(
        (bounds["max"]["y"].as_f64().unwrap() - 40.0).abs() < 1e-6,
        "{bounds}"
    );

    // The 45° face: the one whose sketch looks along (1, 0, 1)/√2.
    let faces: Vec<String> = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mut found = None;
    for face in faces {
        let reply = s
            .call(json!({"method": "execute", "command": "sketch.create", "args": {"face": face}}));
        if reply["ok"] != true {
            continue;
        }
        let id = reply["result"]["document"]["next_sketch"].as_u64().unwrap() - 1;
        let frame = &reply["result"]["sketch_frames"][id.to_string()]["frame"];
        let n = vec3(&frame["normal"]);
        if (n[0] - h).abs() < 1e-9 && n[1].abs() < 1e-9 && (n[2] - h).abs() < 1e-9 {
            found = Some((id, frame.clone()));
            break;
        }
        s.exec("sketch.delete", json!({"sketch": id}));
    }
    let (sketch, frame) = found.expect("the 45° face");
    let (o, x, y) = (vec3(&frame["origin"]), vec3(&frame["x"]), vec3(&frame["y"]));
    // The middle of the face: model (52.5, 20, 22.5).
    let c = [52.5, 20.0, 22.5];
    let d = [c[0] - o[0], c[1] - o[1], c[2] - o[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    s.exec(
        "sketch.add_point",
        json!({"sketch": sketch, "at": {"x": dot(d, x), "y": dot(d, y)}}),
    );
    let state = s.exec(
        "feature.hole",
        json!({"sketch": sketch, "diameter": 6.6, "depth": 10, "name": "Angled hole"}),
    );
    assert_eq!(state["feature_status"]["1"]["state"], "ok", "{state}");

    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 3}));
    let state = s.exec(
        "cam.add_setup",
        json!({"side": "turned", "angle": 45, "index": 45, "work_offset": 2}),
    );
    assert_eq!(
        state["document"]["cam"]["setups"][0]["setup"]["name"],
        "Setup 1 (turned)"
    );
    // Turned 45°, the raw block's corner stands above the bevel: face it
    // first, then drill. (Without the facing, the simulation finds the
    // spot drill's rapids running into that corner.)
    s.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));

    let reply = s.call(
        json!({"method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setup": 0}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(gcode.contains("G0 B45."), "{gcode}");
    let notes = reply["result"]["notes"].to_string();
    assert!(notes.contains("turned 45° about model Y"), "{notes}");
    check_golden("bevelled-block-turned-45-mazak-smoothg", gcode);

    // Drawn in model coordinates: the drill goes in along the face's normal
    // from its middle, 10 deep plus the 118° point.
    let path = s.api.toolpath_preview(Some(0)).unwrap();
    let count = u32::from_le_bytes(path[8..12].try_into().unwrap()) as usize;
    let first = path.len() - count * 25;
    let n = [h, 0.0, h];
    let mut deepest = f64::INFINITY;
    for k in 0..count {
        let at = first + k * 25;
        let f = |i: usize| {
            f64::from(f32::from_le_bytes(
                path[at + 1 + 4 * i..at + 5 + 4 * i].try_into().unwrap(),
            ))
        };
        let p = [f(3), f(4), f(5)];
        let r = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
        let along = dot(r, n);
        let off = (dot(r, r) - along * along).max(0.0).sqrt();
        if path[at] == 1 && off < 1e-3 {
            deepest = deepest.min(along);
        }
    }
    let point = 3.3 / 59f64.to_radians().tan();
    assert!(
        (deepest + 10.0 + point).abs() < 2e-3,
        "the drill's point at {deepest} along the normal"
    );

    // Simulated from the box round the turned raw stock: no rapid hits, and
    // the posted G-code cuts what was planned.
    let verify = s.call(json!({"method": "verify", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setups": [0]}));
    assert_ne!(verify["result"]["verdict"], "problems", "{verify}");
    assert!(
        verify["result"]["text"]
            .as_str()
            .unwrap()
            .contains("it cuts what was planned"),
        "{verify}"
    );
}
