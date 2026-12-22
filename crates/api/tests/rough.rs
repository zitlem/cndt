// SPDX-License-Identifier: AGPL-3.0-or-later
//! 3D roughing, waterline and pencil passes (decisions 0053, 0054).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

struct Session {
    api: Api,
}

impl Session {
    fn call(&mut self, request: Value) -> Value {
        serde_json::from_str(&self.api.handle_json(&request.to_string())).unwrap()
    }

    fn exec(&mut self, command: &str, args: Value) -> Value {
        let reply = self.call(json!({"method": "execute", "command": command, "args": args}));
        assert_eq!(reply["ok"], true, "{command} {args}: {reply}");
        reply["result"].clone()
    }

    fn post(&mut self) -> Value {
        self.call(json!({"method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setup": 0}))
    }

    fn problems(&mut self) -> Vec<String> {
        let verify = self.call(json!({"method": "verify", "post": "mazak-smoothg", "setups": [0]}));
        assert_eq!(verify["ok"], true, "{verify}");
        verify["result"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_owned())
            .collect()
    }
}

fn check_golden(name: &str, output: &str) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.nc"));
    if std::env::var_os("CNDT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, output).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        output == expected,
        "{name}: output differs from {}; if intended, regenerate and review.\n--- got ---\n{output}",
        path.display()
    );
}

/// A 40 × 30 × 10 block with its top edges filleted 4 mm; one top setup.
fn rounded() -> Session {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Rounded block"}));
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 30}}),
    );
    let state = s.exec("feature.extrude", json!({"sketch": 0, "distance": 10}));
    let top = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .find(|name| name.starts_with("f0/end/"))
        .unwrap()
        .to_owned();
    s.exec("feature.fillet", json!({"faces": [top], "radius": 4}));
    s.exec("cam.set_stock", json!({"side": 1, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "top"}));
    s
}

#[test]
fn a_rounded_block_is_roughed_leaving_material() {
    let mut s = rounded();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "rough", "stepdown": 1.0}),
    );
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("rough-rounded-block-mazak-smoothg", gcode);
    assert!(gcode.contains("ROUGH 1 MM LEVELS, 0.5 MM LEFT"), "{gcode}");
    assert!(s.problems().is_empty(), "{:?}", s.problems());
}

#[test]
fn roughing_refuses_a_level_deeper_than_the_cutter() {
    let mut s = rounded();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "rough", "stepdown": 50}),
    );
    let reply = s.post();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply.to_string().contains("depth of a level"), "{reply}");
}

fn ball(s: &mut Session, diameter: u32) {
    s.exec(
        "cam.set_tool",
        json!({"number": 20, "kind": "ball_mill", "diameter": diameter, "rpm": 10000, "feed": 1500, "description": "ball end mill"}),
    );
}

#[test]
fn waterline_follows_a_rounded_block_after_roughing() {
    let mut s = rounded();
    ball(&mut s, 6);
    s.exec("cam.add_operation", json!({"setup": 0, "type": "rough"}));
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "waterline", "stepdown": 1.0}),
    );
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("waterline-rounded-block-mazak-smoothg", gcode);
    assert!(gcode.contains("WATERLINE 1 MM LEVELS"), "{gcode}");
    assert!(s.problems().is_empty(), "{:?}", s.problems());
}

/// A 40 × 30 × 20 block with a 30 × 20 pocket 5 deep, roughed.
fn pocketed() -> Session {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Pocket block"}));
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 30}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 20}));
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 1, "from": {"x": 5, "y": 5}, "to": {"x": 35, "y": 25}}),
    );
    s.exec(
        "feature.extrude",
        json!({"sketch": 1, "distance": 5, "operation": "cut"}),
    );
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "bottom"}));
    ball(&mut s, 6);
    s.exec("cam.add_operation", json!({"setup": 0, "type": "rough"}));
    s
}

#[test]
fn pencil_passes_run_along_a_pocket_floors_corners() {
    let mut s = pocketed();
    s.exec("cam.add_operation", json!({"setup": 0, "type": "pencil"}));
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("pencil-pocket-block-mazak-smoothg", gcode);
    assert!(gcode.contains("PENCIL PASSES"), "{gcode}");
    assert!(s.problems().is_empty(), "{:?}", s.problems());
}

#[test]
fn waterline_and_pencil_need_the_stock_cleared_first() {
    for kind in ["waterline", "pencil"] {
        let mut s = rounded();
        ball(&mut s, 6);
        s.exec("cam.add_operation", json!({"setup": 0, "type": kind}));
        let reply = s.post();
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(reply.to_string().contains("cleared first"), "{reply}");
    }
}
