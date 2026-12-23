// SPDX-License-Identifier: AGPL-3.0-or-later
//! Wrapped fourth-axis setups (decision 0076) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn raw(api: &mut Api, request: &Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

fn x(api: &mut Api, command: &str, args: Value) {
    let request = json!({"method": "execute", "command": command, "args": args});
    let reply = raw(api, &request);
    assert_eq!(reply["ok"], true, "{request}: {reply}");
}

#[test]
fn text_and_a_circle_wrap_round_the_a_axis() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_text",
        json!({"sketch": 0, "at": {"x": 5, "y": 0}, "text": "WRAP", "height": 6}),
    );
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 0, "center": {"x": 50, "y": 20}, "radius": 5}),
    );
    x(&mut api, "cam.add_wrap_setup", json!({"radius": 25}));
    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "engrave", "sketch": 0}),
    );
    let report = raw(
        &mut api,
        &json!({"method": "verify", "post": "haas-5axis", "setups": [0]}),
    );
    assert_eq!(report["result"]["problems"], json!([]), "{report}");
    let posted = raw(
        &mut api,
        &json!({"method": "post", "post": "haas-5axis", "setup": 0}),
    );
    let gcode = posted["result"]["gcode"].as_str().unwrap();
    assert!(gcode.contains("G93") && gcode.contains("G94"), "{gcode}");
    // The circle's top, 25 mm round a 25 mm radius, is one radian of A.
    assert!(gcode.contains("A57.296"), "{gcode}");
    // A three-axis post cannot do it.
    let refused = raw(
        &mut api,
        &json!({"method": "post", "post": "haas-mill", "setup": 0}),
    );
    assert_eq!(refused["ok"], false);
}
