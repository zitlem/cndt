// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tilted (3+2) setups (decision 0075) and the outward normal of a
//! chamfer's face.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn call(api: &mut Api, request: &Value) -> Value {
    let reply: Value = serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["result"].clone()
}

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    call(
        api,
        &json!({"method": "execute", "command": command, "args": args}),
    )
}

fn names(state: &Value) -> Vec<String> {
    state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n[0].as_str())
        .map(str::to_owned)
        .collect()
}

/// A block with one top edge chamfered: the chamfer's plane is one whose
/// axis OpenCascade keeps pointing into the part.
#[test]
fn a_chamfer_face_looks_outward_and_can_be_turned_to_the_spindle() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    let state = x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 30}),
    );
    let faces = names(&state);
    let top = faces.iter().find(|n| n.starts_with("f0/end")).unwrap();
    for side in faces.iter().filter(|n| n.starts_with("f0/side")) {
        let state = x(
            &mut api,
            "feature.chamfer",
            json!({"edges": [[top, side]], "distance": 8}),
        );
        let chamfer = names(&state)
            .into_iter()
            // Undone features keep their numbers, so look for the blend.
            .find(|n| n.contains("/blend/"))
            .unwrap();
        let angles = call(&mut api, &json!({"method": "face_angles", "face": chamfer}));
        // Outward and upward: tilted 45 degrees, never more than a quarter.
        let a = angles["a"].as_f64().unwrap();
        assert!((a + 45.0).abs() < 1e-6, "{side}: {angles}");
        call(&mut api, &json!({"method": "undo"}));
    }
}

#[test]
fn a_tilted_setup_turns_the_table_and_verifies() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 30}),
    );
    x(
        &mut api,
        "cam.set_stock",
        json!({"side": 2, "top": 1, "bottom": 3}),
    );
    x(&mut api, "cam.add_setup", json!({"side": "top"}));
    x(
        &mut api,
        "cam.set_tilt",
        json!({"setup": 0, "a": -30, "c": 90, "table": true}),
    );
    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "face"}),
    );
    let posted = call(
        &mut api,
        &json!({"method": "post", "post": "haas-5axis", "setup": 0, "machine": "generic-trunnion"}),
    );
    let gcode = posted["gcode"].as_str().unwrap();
    assert!(
        gcode.contains("G0 A-30.") && gcode.contains("G0 C90."),
        "{gcode}"
    );
}
