// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sheet metal (decision 0079) through the JSON API, against hand sums.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};
use std::f64::consts::PI;

fn call(api: &mut Api, request: &Value) -> Value {
    let reply: Value = serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["result"].clone()
}

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    let state = call(
        api,
        &json!({"method": "execute", "command": command, "args": args}),
    );
    for (id, status) in state["feature_status"].as_object().unwrap() {
        assert_eq!(status["state"], "ok", "{command}: {id} {status}");
    }
    state
}

/// A 100 × 50 blank; the lines are entities 4 to 7, the right side 5.
fn blank() -> Api {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 100, "y": 50}}),
    );
    api
}

fn near(a: &Value, b: f64) -> bool {
    (a.as_f64().unwrap() - b).abs() < 1e-3
}

#[test]
fn a_flange_up_or_down_folds_and_unfolds_as_worked_by_hand() {
    for angle in [90.0, -90.0] {
        let mut api = blank();
        x(
            &mut api,
            "sheet.base",
            json!({"sketch": 0, "thickness": 1, "k_factor": 0.5}),
        );
        let state = x(
            &mut api,
            "sheet.flange",
            json!({"sheet": 0, "edge": 5, "length": 20, "angle": angle}),
        );
        // Blank, a quarter tube of radii 1 and 2, and the wall.
        let volume = 5000.0 + PI / 4.0 * 3.0 * 50.0 + 1000.0;
        assert!(near(&state["body"]["volume"], volume), "{state}");
        let bounds = &state["body"]["bounds"];
        assert!(near(&bounds["max"]["x"], 102.0), "{bounds}");
        if angle > 0.0 {
            assert!(near(&bounds["max"]["z"], 22.0), "{bounds}");
        } else {
            assert!(near(&bounds["min"]["z"], -21.0), "{bounds}");
        }
        let flat = call(&mut api, &json!({"method": "flat_pattern", "feature": 0}));
        // 100 + a bend of pi/2 * 1.5 + 20.
        let dxf = flat["dxf"].as_str().unwrap();
        assert!(dxf.contains("122.3562"), "{dxf}");
        assert!(dxf.contains("BEND"), "{dxf}");
    }
}

#[test]
fn a_bend_keeps_the_blank_and_folds_the_smaller_side() {
    let mut api = blank();
    x(
        &mut api,
        "sketch.add_line",
        json!({"sketch": 0, "start": {"x": 70, "y": 0}, "end": {"x": 70, "y": 50}}),
    );
    let state = call(&mut api, &json!({"method": "state"}));
    let line = state["document"]["sketches"]["0"].to_string();
    assert!(!line.is_empty());
    x(
        &mut api,
        "sketch.set_construction",
        json!({"sketch": 0, "entity": 10, "construction": true}),
    );
    x(
        &mut api,
        "sheet.base",
        json!({"sketch": 0, "thickness": 1, "k_factor": 0.5}),
    );
    let state = x(&mut api, "sheet.bend", json!({"sheet": 0, "line": 10}));
    let allowance = PI / 2.0 * 1.5;
    let volume = (100.0 - allowance) * 50.0 + PI / 4.0 * 3.0 * 50.0;
    assert!(near(&state["body"]["volume"], volume), "{state}");
    // The bend starts half an allowance before the line.
    let end = 70.0 - allowance / 2.0 + 2.0;
    assert!(near(&state["body"]["bounds"]["max"]["x"], end), "{state}");
    let wall = 30.0 - allowance / 2.0;
    assert!(
        near(&state["body"]["bounds"]["max"]["z"], 2.0 + wall),
        "{state}"
    );
}
