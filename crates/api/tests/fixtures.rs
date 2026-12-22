// SPDX-License-Identifier: AGPL-3.0-or-later
//! Fixtures in a setup (decision 0038), through the JSON API.

#![allow(clippy::unwrap_used)]

use cndt_api::Api;
use serde_json::{Value, json};

fn call(api: &mut Api, request: Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

fn exec(api: &mut Api, command: &str, args: Value) {
    let reply = call(
        api,
        json!({"method": "execute", "command": command, "args": args}),
    );
    assert_eq!(reply["ok"], true, "{command} {args}: {reply}");
}

/// A 60 x 40 x 20 block, faced on top.
fn block() -> Api {
    let mut api = Api::new();
    exec(&mut api, "sketch.create", json!({"plane": "xy"}));
    exec(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    exec(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 20}),
    );
    exec(
        &mut api,
        "cam.set_stock",
        json!({"side": 2, "top": 2, "bottom": 3}),
    );
    exec(&mut api, "cam.add_setup", json!({"side": "top"}));
    exec(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "face"}),
    );
    api
}

fn post(api: &mut Api) -> Value {
    call(
        api,
        json!({"method": "post", "post": "mazak-smoothg", "setup": 0}),
    )
}

#[test]
fn a_tool_entering_a_box_or_a_cylinder_blocks_the_post() {
    // Both stand over the middle of the face being machined.
    for shape in [
        json!({"shape": "box", "width": 10, "length": 10}),
        json!({"shape": "cylinder", "diameter": 10}),
    ] {
        let mut api = block();
        assert_eq!(post(&mut api)["ok"], true);
        let mut args = json!({"setup": 0, "name": "Strap", "x": 30, "y": 20, "top": 5});
        for (key, value) in shape.as_object().unwrap() {
            args[key] = value.clone();
        }
        exec(&mut api, "cam.add_fixture", args);
        let reply = post(&mut api);
        assert_eq!(reply["error"]["kind"], "verification", "{reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains("a fixture \"Strap\""), "{message}");

        exec(
            &mut api,
            "cam.remove_fixture",
            json!({"setup": 0, "name": "Strap"}),
        );
        assert_eq!(post(&mut api)["ok"], true);
    }
}

#[test]
fn the_setup_sheet_lists_fixtures_and_is_silent_without_them() {
    let mut api = block();
    let sheet = |api: &mut Api| {
        call(
            api,
            json!({"method": "setup_sheet", "post": "mazak-smoothg"}),
        )["result"]
            .to_string()
    };
    assert!(!sheet(&mut api).contains("every tool was checked against it"));
    // Well clear of the part.
    exec(
        &mut api,
        "cam.add_fixture",
        json!({"setup": 0, "name": "Stop", "shape": "cylinder", "x": 300, "y": 0, "top": 5, "diameter": 12}),
    );
    let text = sheet(&mut api);
    assert!(text.contains("Stop: cylinder 12 mm across"), "{text}");
    assert!(text.contains("every tool was checked against it"), "{text}");
}
