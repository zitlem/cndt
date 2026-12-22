// SPDX-License-Identifier: AGPL-3.0-or-later
//! A pocket floor with material standing on it is refused: the pocket's
//! paths follow the outer wall only and would cut through it. A hole going
//! down from the floor does not stop the pocket.

#![allow(clippy::unwrap_used, clippy::panic)]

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
}

fn floor(state: &Value) -> String {
    state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .find(|name| name.starts_with("f1/end/"))
        .unwrap()
        .to_owned()
}

/// An 80 × 60 × 20 block with a 60 × 40 pocket 5 deep; `extra` adds to the
/// pocket's sketch or to the part. Gives the reply to posting its pocket.
fn pocket(extra: impl FnOnce(&mut Session), holed: bool) -> Value {
    let mut s = Session { api: Api::new() };
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 80, "y": 60}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 20}));
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 1, "from": {"x": 10, "y": 10}, "to": {"x": 70, "y": 50}}),
    );
    extra(&mut s);
    let state = s.exec(
        "feature.extrude",
        json!({"sketch": 1, "distance": 5, "operation": "cut"}),
    );
    let floor = floor(&state);
    if holed {
        s.exec("sketch.create", json!({"plane": "xy"}));
        s.exec(
            "sketch.add_circle",
            json!({"sketch": 2, "center": {"x": 27, "y": 37}, "radius": 2}),
        );
        s.exec(
            "feature.extrude",
            json!({"sketch": 2, "distance": 12, "operation": "cut"}),
        );
    }
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 2}));
    s.exec("cam.add_setup", json!({"side": "bottom"}));
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "pocket", "floor": floor}),
    );
    s.call(
        json!({"method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setup": 0}),
    )
}

#[test]
fn a_small_island_away_from_the_corners_is_refused() {
    // It sits on a side of one of the loops, between its ends.
    let reply = pocket(
        |s| {
            s.exec(
                "sketch.add_circle",
                json!({"sketch": 1, "center": {"x": 27, "y": 37}, "radius": 2}),
            );
        },
        false,
    );
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply.to_string().contains("island"), "{reply}");
}

#[test]
fn a_pocket_without_one_is_still_cut() {
    let reply = pocket(|_| {}, false);
    assert_eq!(reply["ok"], true, "{reply}");
    // A hole going down from the floor is not an island.
    let reply = pocket(|_| {}, true);
    assert_eq!(reply["ok"], true, "{reply}");
}
