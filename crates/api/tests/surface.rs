// SPDX-License-Identifier: AGPL-3.0-or-later
//! 3D surfacing with a ball end mill (decision 0052).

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
    block(40, 30, 10, 4)
}

/// A block with its top edges filleted; one top setup.
fn block(x: u32, y: u32, z: u32, radius: u32) -> Session {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Rounded block"}));
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": x, "y": y}}),
    );
    let state = s.exec("feature.extrude", json!({"sketch": 0, "distance": z}));
    let top = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .find(|name| name.starts_with("f0/end/"))
        .unwrap()
        .to_owned();
    s.exec("feature.fillet", json!({"faces": [top], "radius": radius}));
    s.exec("cam.set_stock", json!({"side": 1, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "top"}));
    s
}

#[test]
fn surfacing_needs_a_ball_end_mill() {
    let mut s = rounded();
    s.exec("cam.add_operation", json!({"setup": 0, "type": "surface"}));
    let reply = s.post();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply.to_string().contains("ball end mill"), "{reply}");
}

#[test]
fn a_rounded_block_is_surfaced_without_cutting_into_it() {
    let mut s = rounded();
    s.exec(
        "cam.set_tool",
        json!({"number": 20, "kind": "ball_mill", "diameter": 6, "rpm": 10000, "feed": 1500, "description": "6 mm ball end mill"}),
    );
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "surface", "stepover": 1.5}),
    );
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("surface-rounded-block-mazak-smoothg", gcode);
    assert!(gcode.contains("SURFACE 1.5 MM STEPOVER"), "{gcode}");
    assert!(s.problems().is_empty(), "{:?}", s.problems());
    let verify = s.call(json!({"method": "verify", "post": "mazak-smoothg", "setups": [0]}));
    let review = verify["result"]["review"].to_string();
    assert!(!review.contains("below the model"), "{review}");
}

/// The app draws a part before it plans anything; `cndt post` does not.
/// Both must give the same program.
#[test]
fn drawing_the_part_first_does_not_change_the_program() {
    let program = |draw: bool| {
        let mut s = block(80, 60, 25, 10);
        s.exec(
            "cam.set_tool",
            json!({"number": 20, "kind": "ball_mill", "diameter": 6, "rpm": 10000, "feed": 1500, "description": "6 mm ball end mill"}),
        );
        s.exec("cam.add_operation", json!({"setup": 0, "type": "surface"}));
        if draw {
            s.api.body_mesh().unwrap();
        }
        let reply = s.post();
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"]["gcode"].as_str().unwrap().to_owned()
    };
    let (plain, drawn) = (program(false), program(true));
    // Not assert_eq: the programs are too long to print.
    assert!(
        plain == drawn,
        "{} bytes undrawn, {} drawn",
        plain.len(),
        drawn.len()
    );
}
