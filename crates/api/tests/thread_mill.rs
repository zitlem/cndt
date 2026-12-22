// SPDX-License-Identifier: AGPL-3.0-or-later
//! Thread milling (decision 0045), through the JSON API.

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

/// A 40 x 40 x 20 block with one M6 hole, `drilled` mm deep and threaded
/// 10 mm, and no M6 tap in the library.
fn plate(drilled: f64) -> Api {
    let mut api = Api::new();
    exec(&mut api, "sketch.create", json!({"plane": "xy"}));
    exec(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 40}}),
    );
    exec(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 20}),
    );
    exec(&mut api, "sketch.create", json!({"face": "f0/end/4-5-6-7"}));
    api.handle_json(&json!({"method": "state"}).to_string());
    exec(
        &mut api,
        "sketch.add_point",
        json!({"sketch": 1, "at": {"x": 20, "y": 20}}),
    );
    exec(
        &mut api,
        "feature.hole",
        json!({"sketch": 1, "thread": "M6", "depth": drilled, "thread_depth": 10}),
    );
    exec(
        &mut api,
        "cam.set_stock",
        json!({"side": 2, "top": 1, "bottom": 2}),
    );
    exec(&mut api, "cam.add_setup", json!({"side": "top"}));
    exec(
        &mut api,
        "cam.add_operation",
        json!({"setup": 0, "type": "holes"}),
    );
    let tap = call(&mut api, json!({"method": "state"}))["result"]["document"]["cam"]["tools"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, t)| t["kind"]["thread"] == "M6x1.0")
        .map(|(n, _)| n.parse::<u32>().unwrap())
        .unwrap();
    exec(&mut api, "cam.remove_tool", json!({"number": tap}));
    api
}

fn post(api: &mut Api) -> Value {
    call(
        api,
        json!({"method": "post", "post": "fanuc-mill", "setup": 0}),
    )
}

#[test]
fn without_a_tap_the_thread_is_milled_one_pitch_a_turn() {
    let mut api = plate(15.0);
    assert_eq!(post(&mut api)["ok"], false, "no tap and no thread mill");
    exec(
        &mut api,
        "cam.set_tool",
        json!({"number": 30, "kind": "thread_mill", "pitch": 1.0, "diameter": 4.5,
               "rpm": 8000, "feed": 400, "description": "M6 thread mill"}),
    );
    let reply = post(&mut api);
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    let start = gcode.find("(THREAD MILL M6X1.0)").unwrap();
    let block: Vec<&str> = gcode[start..].lines().collect();
    // Full turns at radius (6 - 4.5) / 2 = 0.75, anticlockwise, from 10 mm
    // down up to the face.
    let turns: Vec<&&str> = block
        .iter()
        .filter(|l| l.contains("G3 ") && l.contains("I-0.75 "))
        .collect();
    assert_eq!(turns.len(), 10, "{gcode}");
    assert!(turns[0].contains("Z-9."), "{}", turns[0]);
    assert!(turns[9].contains("Z0."), "{}", turns[9]);
    assert!(!gcode.contains("G84"), "{gcode}");
    assert!(!gcode.contains("G2 "), "{gcode}");

    // The whole program, reviewed line by line.
    let golden = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/thread-mill-m6-fanuc-mill.nc"
    );
    if std::env::var_os("CNDT_UPDATE_GOLDEN").is_some() {
        std::fs::write(golden, gcode).unwrap();
    }
    let expected = std::fs::read_to_string(golden)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(gcode, expected);
}

#[test]
fn a_hole_drilled_too_shallow_for_the_lead_in_is_refused() {
    let mut api = plate(10.1);
    exec(
        &mut api,
        "cam.set_tool",
        json!({"number": 30, "kind": "thread_mill", "pitch": 1.0, "diameter": 4.5,
               "rpm": 8000, "feed": 400}),
    );
    let reply = post(&mut api);
    assert_eq!(reply["ok"], false, "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains("10.25 mm deep"), "{message}");
}
