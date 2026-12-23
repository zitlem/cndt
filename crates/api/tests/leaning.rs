// SPDX-License-Identifier: AGPL-3.0-or-later
//! Five-axis operations (decision 0077) through the JSON API.

#![allow(clippy::unwrap_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

fn raw(api: &mut Api, request: &Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

fn call(api: &mut Api, request: &Value) -> Value {
    let reply = raw(api, request);
    assert_eq!(reply["ok"], true, "{request}: {reply}");
    reply["result"].clone()
}

fn x(api: &mut Api, command: &str, args: Value) -> Value {
    call(
        api,
        &json!({"method": "execute", "command": command, "args": args}),
    )
}

/// A small block, one top edge chamfered at 45 degrees.
fn chamfered() -> (Api, String) {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 30, "y": 24}}),
    );
    let state = x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 12}),
    );
    let names = |state: &Value| -> Vec<String> {
        state["body"]["faces"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n[0].as_str())
            .map(str::to_owned)
            .collect()
    };
    let faces = names(&state);
    let top = faces.iter().find(|n| n.starts_with("f0/end")).unwrap();
    let side = faces.iter().find(|n| n.starts_with("f0/side")).unwrap();
    let state = x(
        &mut api,
        "feature.chamfer",
        json!({"edges": [[top, side]], "distance": 6}),
    );
    let chamfer = names(&state)
        .into_iter()
        .find(|n| n.contains("/blend/"))
        .unwrap();
    x(
        &mut api,
        "cam.set_stock",
        json!({"side": 0, "top": 0, "bottom": 0}),
    );
    x(&mut api, "cam.add_setup", json!({"side": "top"}));
    x(
        &mut api,
        "cam.set_tool",
        json!({"number": 30, "kind": "ball_mill", "diameter": 6, "rpm": 8000, "feed": 600}),
    );
    (api, chamfer)
}

fn verify_and_post(api: &mut Api) -> String {
    let report = call(
        api,
        &json!({"method": "verify", "post": "haas-5axis", "setups": [0]}),
    );
    assert_eq!(report["problems"], json!([]), "{report}");
    let posted = call(
        api,
        &json!({"method": "post", "post": "haas-5axis", "setup": 0}),
    );
    let refused = raw(
        api,
        &json!({"method": "post", "post": "haas-mill", "setup": 0}),
    );
    assert_eq!(refused["ok"], false);
    posted["gcode"].as_str().unwrap().to_owned()
}

#[test]
fn swarf_mills_a_chamfer_with_the_side_of_the_tool() {
    let (mut api, chamfer) = chamfered();
    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "swarf", "face": chamfer}),
    );
    let gcode = verify_and_post(&mut api);
    assert!(gcode.contains("G234 H") && gcode.contains("G49"), "{gcode}");
    assert!(gcode.contains("A-45."), "{gcode}");
}

#[test]
fn a_ball_mill_leaned_over_a_top_face_verifies() {
    let (mut api, _) = chamfered();
    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "surface", "stepover": 1.5, "tilt": 15}),
    );
    let gcode = verify_and_post(&mut api);
    assert!(gcode.contains("A-15. C"), "{gcode}");
}
