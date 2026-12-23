// SPDX-License-Identifier: AGPL-3.0-or-later
//! Components, joints and interference (decision 0072) through the JSON API.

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

fn clashes(api: &mut Api) -> Vec<Value> {
    call(api, &json!({"method": "interference"}))["clashes"]
        .as_array()
        .unwrap()
        .clone()
}

/// A 40 mm plate with a 10 mm hole, and a 10 mm pin through it as a second
/// body.
#[test]
fn a_pin_slides_along_its_hole_and_clashes_when_moved_across_it() {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": -20, "y": -20}, "to": {"x": 20, "y": 20}}),
    );
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 0, "center": {"x": 0, "y": 0}, "radius": 5}),
    );
    x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 10}),
    );
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_circle",
        json!({"sketch": 1, "center": {"x": 0, "y": 0}, "radius": 5}),
    );
    let state = x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 1, "distance": 30, "body": "new"}),
    );
    let bodies: Vec<u64> = state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["feature"].as_u64().unwrap())
        .collect();
    let round = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|names| names[0].as_str())
        .filter(|n| n.starts_with("f0/side/"))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    x(&mut api, "assembly.add", json!({"bodies": [bodies[0]]}));
    x(&mut api, "assembly.add", json!({"bodies": [bodies[1]]}));
    assert!(clashes(&mut api).is_empty(), "the pin fits");

    x(&mut api, "assembly.place", json!({"component": 1, "x": 3}));
    let found = clashes(&mut api);
    assert_eq!(found.len(), 1);
    assert!(found[0]["volume"].as_f64().unwrap() > 100.0);
    x(&mut api, "assembly.place", json!({"component": 1}));

    // Sliding on the hole's own face stays clear.
    let clear = round.iter().any(|face| {
        x(
            &mut api,
            "assembly.joint",
            json!({"type": "slider", "parent": 0, "child": 1, "face": face, "value": 5}),
        );
        let clear = clashes(&mut api).is_empty();
        call(&mut api, &json!({"method": "undo"}));
        clear
    });
    assert!(clear, "one of {round:?} is the hole");
}
