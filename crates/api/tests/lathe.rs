// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lathe setups (decision 0073) through the JSON API.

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

/// A 30 mm round bar end, 20 mm long, with a lathe setup on it.
fn pin() -> Api {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 0, "center": {"x": 0, "y": 0}, "radius": 15}),
    );
    x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 20}),
    );
    x(
        &mut api,
        "cam.add_lathe_setup",
        json!({"stock_diameter": 36}),
    );
    for turn in ["face", "rough", "finish", "part"] {
        x(
            &mut api,
            "cam.add_operation",
            json!({"setup": 0, "type": "turn", "turn": turn}),
        );
    }
    api
}

#[test]
fn a_pin_verifies_and_posts_through_both_lathe_posts() {
    let mut api = pin();
    for post in ["fanuc-lathe", "haas-lathe"] {
        let report = call(
            &mut api,
            &json!({"method": "verify", "post": post, "setups": [0], "machine": "generic-lathe"}),
        );
        assert_eq!(report["problems"], json!([]), "{post}");
        let posted = call(
            &mut api,
            &json!({"method": "post", "post": post, "setup": 0}),
        );
        let gcode = posted["gcode"].as_str().unwrap();
        // Finished to 30 mm across, one nose radius allowed for.
        assert!(gcode.contains("X30."), "{gcode}");
        assert!(gcode.contains("UNVERIFIED"));
    }
    let sim = call(&mut api, &json!({"method": "simulate", "setup": 0}));
    assert_eq!(sim["gouges"], json!([]));
    assert_eq!(sim["collisions"], json!([]));
}

#[test]
fn a_mill_post_and_a_drill_into_solid_are_refused() {
    let mut api = pin();
    let reply = raw(
        &mut api,
        &json!({"method": "post", "post": "haas-mill", "setup": 0}),
    );
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not a lathe post")
    );
    x(
        &mut api,
        "cam.set_tool",
        json!({"number": 5, "kind": "drill", "diameter": 5, "rpm": 2000, "feed": 100}),
    );
    x(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "turn", "turn": "drill", "cut_depth": 5}),
    );
    let reply = raw(
        &mut api,
        &json!({"method": "post", "post": "fanuc-lathe", "setup": 0}),
    );
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("solid"),
        "{reply}"
    );
}
