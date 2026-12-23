// SPDX-License-Identifier: AGPL-3.0-or-later
//! Draft (decision 0066) and rib (decision 0067) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    let request = json!({"method": "execute", "command": command, "args": args});
    let reply: Value = serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

fn volume(state: &Value) -> f64 {
    state["body"]["volume"].as_f64().unwrap()
}

fn block(side: f64, height: f64) -> Api {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": side, "y": side}}),
    );
    x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": height}),
    );
    api
}

fn faces(state: &Value, prefix: &str) -> Vec<String> {
    state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|names| names[0].as_str())
        .filter(|name| name.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

#[test]
fn drafted_walls_make_a_frustum_narrowing_away_from_the_neutral_face() {
    let mut api = block(40.0, 20.0);
    let state = x(
        &mut api,
        "parameter.set",
        json!({"name": "a", "value": 1, "unit": "mm"}),
    );
    let sides = faces(&state, "f0/side");
    let neutral = faces(&state, "f0/start")[0].clone();
    let state = x(
        &mut api,
        "feature.draft",
        json!({"faces": sides, "neutral": neutral, "angle": 5}),
    );
    let top = 40.0 - 2.0 * 20.0 * 5.0_f64.to_radians().tan();
    let expected = 20.0 / 3.0 * (40.0 * 40.0 + top * top + 40.0 * top);
    assert!(
        (volume(&state) - expected).abs() < 0.01,
        "{}",
        volume(&state)
    );
}

/// A rib from a line in an upright sketch, standing on a flat plate with a
/// post on it.
#[test]
fn a_rib_fills_to_the_part_and_an_open_one_is_refused() {
    let mut api = block(40.0, 5.0);
    let state = x(
        &mut api,
        "parameter.set",
        json!({"name": "a", "value": 1, "unit": "mm"}),
    );
    let top = faces(&state, "f0/end")[0].clone();
    let state = x(&mut api, "sketch.create", json!({"face": top}));
    let origin = &state["sketch_frames"]["1"]["frame"]["origin"];
    let (ox, oy) = (origin["x"].as_f64().unwrap(), origin["y"].as_f64().unwrap());
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 1, "from": {"x": -ox, "y": -oy}, "to": {"x": 5.0 - ox, "y": 40.0 - oy}}),
    );
    let state = x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 1, "distance": 35}),
    );
    let before = volume(&state);
    x(
        &mut api,
        "reference.add_work_plane",
        json!({"plane": "xz", "offset": -20}),
    );
    let state = x(&mut api, "sketch.create", json!({"work_plane": 0}));
    let frame = state["sketch_frames"]["2"]["frame"].clone();
    let point = |x: f64, z: f64| {
        let at = |v: &Value, k: &str| v[k].as_f64().unwrap();
        let axis = |v: &Value, i: usize| v[i].as_f64().unwrap();
        let (dx, dz) = (x - at(&frame["origin"], "x"), z - at(&frame["origin"], "z"));
        json!({
            "x": dx * axis(&frame["x"], 0) + dz * axis(&frame["x"], 2),
            "y": dx * axis(&frame["y"], 0) + dz * axis(&frame["y"], 2),
        })
    };
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 2, "start": point(5.0, 30.0), "end": point(30.0, 5.0)}),
    );
    let state = x(
        &mut api,
        "feature.rib",
        json!({"sketch": 2, "thickness": 4}),
    );
    let expected = before + 25.0 * 25.0 / 2.0 * 4.0;
    assert!((volume(&state) - expected).abs() < 0.01, "{state}");

    // A line high above the plate and running past its edge meets nothing on
    // one side.
    x(&mut api, "sketch.create", json!({"work_plane": 0}));
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 3, "start": point(20.0, 60.0), "end": point(90.0, 60.0)}),
    );
    let state = x(
        &mut api,
        "feature.rib",
        json!({"sketch": 3, "thickness": 4}),
    );
    let failed = state["feature_status"]
        .as_object()
        .unwrap()
        .values()
        .any(|s| {
            s["reason"]
                .as_str()
                .is_some_and(|r| r.contains("meets nothing"))
        });
    assert!(failed, "{}", state["feature_status"]);
}
