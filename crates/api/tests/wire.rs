// SPDX-License-Identifier: AGPL-3.0-or-later
//! Wire EDM setups (decision 0074) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn raw(api: &mut Api, request: &Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    let request = json!({"method": "execute", "command": command, "args": args});
    let reply = raw(api, &request);
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["result"].clone()
}

#[test]
fn a_plate_with_a_hole_is_cut_and_a_long_lead_refused() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 30}}),
    );
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 0, "center": {"x": 20, "y": 15}, "radius": 6}),
    );
    let state = x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 20}),
    );
    let face = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n[0].as_str())
        .find(|n| n.starts_with("f0/start"))
        .unwrap()
        .to_owned();
    x(&mut api, "cam.add_wire_setup", json!({"diameter": 0.25}));
    for hole in [1, 0] {
        x(
            &mut api,
            "cam.add_operation",
            json!({"setup": 0, "type": "wire", "face": face, "hole": hole, "lead_size": 3}),
        );
    }
    let posted = raw(
        &mut api,
        &json!({"method": "post", "post": "generic-wire", "setup": 0}),
    );
    let gcode = posted["result"]["gcode"].as_str().unwrap();
    assert_eq!(gcode.matches("M60").count(), 2, "{gcode}");
    assert_eq!(gcode.matches("M0\n").count(), 2, "{gcode}");
    // The hole's wire runs 0.145 mm inside its 6 mm radius.
    assert!(gcode.contains("X25.855"), "{gcode}");

    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "wire", "face": face, "hole": 1, "lead_size": 20}),
    );
    let refused = raw(
        &mut api,
        &json!({"method": "post", "post": "generic-wire", "setup": 0}),
    );
    assert_eq!(refused["ok"], false);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("lead-in"),
        "{refused}"
    );
}
