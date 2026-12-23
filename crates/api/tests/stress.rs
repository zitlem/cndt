// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stress analysis (decision 0081) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn raw(api: &mut Api, request: &Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

#[test]
fn a_cantilever_drawn_and_loaded_matches_beam_theory() {
    let mut api = Api::new();
    for (command, args) in [
        ("sketch.create", json!({"plane": "xy"})),
        (
            "sketch.add_rectangle",
            json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 100, "y": 10}}),
        ),
        ("feature.extrude", json!({"sketch": 0, "distance": 10})),
    ] {
        let reply = raw(
            &mut api,
            &json!({"method": "execute", "command": command, "args": args}),
        );
        assert_eq!(reply["ok"], true, "{reply}");
    }
    let state = raw(&mut api, &json!({"method": "state"}));
    let faces: Vec<String> = state["result"]["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n[0].as_str().map(str::to_owned))
        .collect();
    // The sides are named after the lines: 4 bottom, 5 right, 6 top, 7 left.
    let face = |end: &str| faces.iter().find(|n| n.ends_with(end)).unwrap().clone();
    let reply = raw(
        &mut api,
        &json!({
            "method": "stress",
            "fixed": [face("side/e7")],
            "loads": [{"face": face("side/e5"), "force": [0, 0, -100]}],
            "material": "mild_steel",
            "cell": 5,
        }),
    );
    let result = &reply["result"];
    // PL³/3EI with E = 200 GPa: 0.2 mm.
    let moved = result["displacement"].as_f64().unwrap();
    assert!((moved - 0.2016).abs() < 0.006, "{reply}");
    assert!(result["factor"].as_f64().unwrap() > 2.0, "{reply}");
    let unheld = raw(
        &mut api,
        &json!({"method": "stress", "fixed": [], "loads": []}),
    );
    assert_eq!(unheld["ok"], false);
}
