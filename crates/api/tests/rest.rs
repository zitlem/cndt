// SPDX-License-Identifier: AGPL-3.0-or-later
//! Rest machining (decision 0048): a smaller end mill cuts only what the
//! pocket before it left.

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

/// A 60 × 40 × 20 block with a 30 × 20 pocket 5 deep in its top, from
/// (15, 10), with sharp corners; one setup, faced. Gives the floor's name.
fn pocketed() -> (Session, String) {
    let mut s = Session { api: Api::new() };
    s.exec("document.rename", json!({"name": "Rest block"}));
    s.exec("sketch.create", json!({"plane": "xy", "name": "Block"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 20}));
    s.exec("sketch.create", json!({"plane": "xy", "name": "Hollow"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 1, "from": {"x": 15, "y": 10}, "to": {"x": 45, "y": 30}}),
    );
    // The cut goes up from the XY plane, so the pocket opens on the bottom.
    let state = s.exec(
        "feature.extrude",
        json!({"sketch": 1, "distance": 5, "operation": "cut", "name": "Pocket"}),
    );
    let floor = state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .find(|name| name.starts_with("f1/end/"))
        .unwrap()
        .to_owned();
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "bottom"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    (s, floor)
}

#[test]
fn the_small_cutter_visits_only_the_four_corners() {
    let (mut s, floor) = pocketed();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "tool": 11}),
    );
    let without = s.problems();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "rest": true}),
    );
    // Verification finds nothing that the roughing alone did not.
    assert_eq!(s.problems(), without);
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("rest-pocket-mazak-smoothg", gcode);
    // The largest end mill smaller than 10 mm is the 6 mm, tool 12.
    let rest = gcode.rsplit("(REST POCKET").next().expect(gcode);
    assert!(gcode.contains("T12"), "{gcode}");
    // Its cutting stays by the corners: never along the middle of a side.
    let mut x = f64::NAN;
    let mut y = f64::NAN;
    let mut cuts = 0;
    for line in rest
        .split("M30")
        .next()
        .unwrap()
        .lines()
        .skip_while(|l| !l.contains("M8"))
    {
        for word in line.split_whitespace() {
            if let Some(v) = word.strip_prefix('X') {
                x = v.parse().unwrap();
            }
            if let Some(v) = word.strip_prefix('Y') {
                y = v.parse().unwrap();
            }
        }
        if line.starts_with("N") && line.contains("G30") {
            break;
        }
        // Tool centre limits are x 18..42, y 13..27 with Y as machined.
        if x.is_finite() && y.is_finite() {
            cuts += 1;
            assert!(!(23.0..=37.0).contains(&x), "{line}");
        }
    }
    assert!(cuts > 8, "{rest}");
}

#[test]
fn rest_machining_says_why_it_cannot() {
    let (mut s, floor) = pocketed();
    let rest = json!({"setup": 0, "type": "pocket", "floor": floor, "rest": true});
    // Nothing pocketed the floor yet.
    s.exec("cam.add_operation", rest.clone());
    let reply = s.post();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply.to_string().contains("before it"), "{reply}");

    let (mut s, floor) = pocketed();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "tool": 13}),
    );
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "rest": true, "tool": 12}),
    );
    let reply = s.post();
    assert!(reply.to_string().contains("smaller than"), "{reply}");
}

#[test]
fn adaptive_clearing_posts_and_verifies_as_cleanly_as_a_plain_pocket() {
    let (mut s, floor) = pocketed();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor, "adaptive": true}),
    );
    let reply = s.post();
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    check_golden("adaptive-pocket-mazak-smoothg", gcode);
    assert!(gcode.contains("ADAPTIVE POCKET 5 MM DEEP"), "{gcode}");
    // Nothing runs into stock or cuts into the part.
    let problems = s.problems();
    assert!(problems.is_empty(), "{problems:?}");
    let verify = s.call(json!({"method": "verify", "post": "mazak-smoothg", "setups": [0]}));
    let review = verify["result"]["review"].to_string();
    assert!(!review.contains("below the model"), "{review}");
}
