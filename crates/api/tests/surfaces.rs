// SPDX-License-Identifier: AGPL-3.0-or-later
//! Surface bodies (decision 0078) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    let request = json!({"method": "execute", "command": command, "args": args});
    let reply: Value = serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["result"].clone()
}

fn surface(api: &mut Api, args: Value) -> Value {
    let state = x(api, "feature.surface", args.clone());
    for (id, status) in state["feature_status"].as_object().unwrap() {
        assert_eq!(status["state"], "ok", "{args}: {id} {status}");
    }
    state
}

fn rectangle(api: &mut Api, sketch: u32, plane: Value, w: f64, h: f64) {
    x(api, "sketch.create", json!({"plane": plane}));
    x(
        api,
        "sketch.add_rectangle",
        json!({"sketch": sketch, "from": {"x": 0, "y": 0}, "to": {"x": w, "y": h}}),
    );
}

fn volume(state: &Value) -> f64 {
    state["body"]["volume"].as_f64().unwrap_or(0.0)
}

#[test]
fn a_patch_thickens_into_a_solid_plate() {
    let mut api = Api::new();
    rectangle(&mut api, 0, json!("xy"), 20.0, 10.0);
    let state = surface(&mut api, json!({"type": "patch", "sketch": 0}));
    // A surface is shown but is not the part.
    assert!(state["body"].is_null(), "{state}");
    assert_eq!(state["references"]["0"]["size"], json!([20.0, 10.0, 0.0]));
    let state = surface(
        &mut api,
        json!({"type": "thicken", "surface": 0, "thickness": 3}),
    );
    assert!((volume(&state) - 600.0).abs() < 1e-6, "{state}");
    assert_eq!(state["references"], json!({}));
}

#[test]
fn extruded_and_patched_faces_stitch_into_a_closed_box() {
    let mut api = Api::new();
    // Four walls up from a square, and a lid at each end.
    rectangle(&mut api, 0, json!("xy"), 10.0, 10.0);
    surface(
        &mut api,
        json!({"type": "extrude", "sketch": 0, "distance": 10}),
    );
    surface(&mut api, json!({"type": "patch", "sketch": 0}));
    x(
        &mut api,
        "reference.add_work_plane",
        json!({"plane": "xy", "offset": 10}),
    );
    let state = x(&mut api, "sketch.create", json!({"work_plane": 0}));
    assert!(state["references"].is_object(), "{state}");
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 1, "from": {"x": 0, "y": 0}, "to": {"x": 10, "y": 10}}),
    );
    surface(&mut api, json!({"type": "patch", "sketch": 1}));
    let state = surface(&mut api, json!({"type": "stitch", "surfaces": [0, 1, 2]}));
    assert!((volume(&state) - 1000.0).abs() < 1e-6, "{state}");
}

#[test]
fn revolve_loft_and_trim_make_surfaces() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xz"}));
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 0, "start": {"x": 5, "y": 0}, "end": {"x": 5, "y": 12}}),
    );
    let state = surface(
        &mut api,
        json!({"type": "revolve", "sketch": 0, "axis": "y"}),
    );
    let size = &state["references"]["0"]["size"];
    assert!((size[0].as_f64().unwrap() - 10.0).abs() < 0.1, "{state}");
    rectangle(&mut api, 1, json!("xy"), 30.0, 20.0);
    surface(&mut api, json!({"type": "patch", "sketch": 1}));
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 2, "center": {"x": 10, "y": 10}, "radius": 4}),
    );
    let state = surface(
        &mut api,
        json!({"type": "trim", "surface": 1, "sketch": 2, "keep_inside": true}),
    );
    let trimmed = &state["references"]["2"]["size"];
    assert!((trimmed[0].as_f64().unwrap() - 8.0).abs() < 0.1, "{state}");
    // A skin between two lines at different heights.
    x(
        &mut api,
        "reference.add_work_plane",
        json!({"plane": "xy", "offset": 7}),
    );
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 3, "start": {"x": 0, "y": 0}, "end": {"x": 9, "y": 0}}),
    );
    x(&mut api, "sketch.create", json!({"work_plane": 0}));
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 4, "start": {"x": 0, "y": 5}, "end": {"x": 9, "y": 5}}),
    );
    let state = surface(&mut api, json!({"type": "loft", "sketches": [3, 4]}));
    let skin = &state["references"]["3"]["size"];
    assert!((skin[2].as_f64().unwrap() - 7.0).abs() < 1e-6, "{state}");
}
