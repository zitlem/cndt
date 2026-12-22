// SPDX-License-Identifier: AGPL-3.0-or-later
//! Direct edits (decision 0051): push or pull a face, and delete faces.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Value, json};

struct Session {
    api: Api,
}

impl Session {
    fn new() -> Self {
        Self { api: Api::new() }
    }

    fn call(&mut self, request: Value) -> Value {
        serde_json::from_str(&self.api.handle_json(&request.to_string())).unwrap()
    }

    fn exec(&mut self, command: &str, args: Value) -> Value {
        let reply = self.call(json!({"method": "execute", "command": command, "args": args}));
        assert_eq!(reply["ok"], true, "{command} {args}: {reply}");
        reply["result"].clone()
    }

    fn refused(&mut self, command: &str, args: Value) -> String {
        let reply = self.call(json!({"method": "execute", "command": command, "args": args}));
        assert_eq!(reply["ok"], false, "{command} {args}: {reply}");
        reply["error"]["message"].as_str().unwrap().to_owned()
    }

    fn undo(&mut self) -> Value {
        let reply = self.call(json!({"method": "undo"}));
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    }

    fn state_now(&mut self) -> Value {
        self.call(json!({"method": "state"}))["result"].clone()
    }

    /// A 100 × 100 × 10 plate with its base on z = 0: feature 0.
    /// A 40 × 30 × 10 block.
    fn block(&mut self) {
        self.exec("sketch.create", json!({"plane": "xy"}));
        self.exec(
            "sketch.add_rectangle",
            json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 30}}),
        );
        self.exec("feature.extrude", json!({"sketch": 0, "distance": 10}));
    }
}

fn volume(state: &Value) -> f64 {
    state["body"]["volume"].as_f64().unwrap()
}

fn face_names(state: &Value) -> Vec<String> {
    state["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap().iter())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn status(state: &Value, feature: u64) -> Value {
    state["feature_status"][feature.to_string()].clone()
}

fn named(state: &Value, prefix: &str) -> Vec<String> {
    face_names(state)
        .into_iter()
        .filter(|n| n.starts_with(prefix))
        .collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn pulling_and_pushing_the_top_changes_the_volume_and_keeps_its_name() {
    let mut s = Session::new();
    s.block();
    let top = named(&s.state_now(), "f0/end/")[0].clone();
    let state = s.exec("feature.press_pull", json!({"face": top, "distance": 5}));
    assert!(
        close(volume(&state), 40.0 * 30.0 * 15.0),
        "{}",
        volume(&state)
    );
    // Still a box, and its top still answers to the same name.
    assert_eq!(face_names(&state).iter().filter(|n| **n == top).count(), 1);
    let state = s.exec(
        "feature.edit_press_pull",
        json!({"feature": 1, "distance": -4}),
    );
    assert!(
        close(volume(&state), 40.0 * 30.0 * 6.0),
        "{}",
        volume(&state)
    );
    assert_eq!(face_names(&state).iter().filter(|n| **n == top).count(), 1);
    // A second edit finds the moved face by that name.
    let state = s.exec("feature.press_pull", json!({"face": top, "distance": 1}));
    assert!(
        close(volume(&state), 40.0 * 30.0 * 7.0),
        "{}",
        volume(&state)
    );
    let state = s.undo();
    assert!(
        close(volume(&state), 40.0 * 30.0 * 6.0),
        "{}",
        volume(&state)
    );
}

#[test]
fn deleting_a_holes_wall_fills_the_hole() {
    let mut s = Session::new();
    s.block();
    s.exec("sketch.create", json!({"plane": "xy"}));
    s.exec(
        "sketch.add_circle",
        json!({"sketch": 1, "center": {"x": 20, "y": 15}, "radius": 4}),
    );
    let state = s.exec(
        "feature.extrude",
        json!({"sketch": 1, "distance": 10, "operation": "cut"}),
    );
    let wall = named(&state, "f1/side/");
    assert!(!wall.is_empty(), "{:?}", face_names(&state));
    let state = s.exec("feature.delete_faces", json!({"faces": wall}));
    assert!(
        close(volume(&state), 40.0 * 30.0 * 10.0),
        "{}",
        volume(&state)
    );
    assert_eq!(face_names(&state).len(), 6, "{:?}", face_names(&state));
}

#[test]
fn deleting_a_fillet_gives_the_sharp_edge_back() {
    let mut s = Session::new();
    s.block();
    let top = named(&s.state_now(), "f0/end/")[0].clone();
    let state = s.exec("feature.fillet", json!({"faces": [top], "radius": 2}));
    let blends = named(&state, "f1/blend/");
    assert!(!blends.is_empty(), "{:?}", face_names(&state));
    let state = s.exec("feature.delete_faces", json!({"faces": blends}));
    assert!(
        close(volume(&state), 40.0 * 30.0 * 10.0),
        "{}",
        volume(&state)
    );
}

#[test]
fn a_direct_edit_that_cannot_be_made_says_so() {
    let mut s = Session::new();
    s.block();
    let top = named(&s.state_now(), "f0/end/")[0].clone();
    // A box cannot close over its missing top.
    let state = s.exec("feature.delete_faces", json!({"faces": [top]}));
    assert!(
        status(&state, 1)
            .to_string()
            .contains("could not be removed"),
        "{}",
        status(&state, 1)
    );
    assert!(close(volume(&state), 40.0 * 30.0 * 10.0));
    let state = s.undo();
    assert!(close(volume(&state), 40.0 * 30.0 * 10.0));
    // Pushing the top through the bottom leaves nothing.
    let state = s.exec("feature.press_pull", json!({"face": top, "distance": -12}));
    // Ids are never reused: the undone deletion was 1, this is 2.
    assert!(
        status(&state, 2)
            .to_string()
            .contains("removes the whole body"),
        "{}",
        status(&state, 2)
    );
    let message = s.refused("feature.press_pull", json!({"face": top, "distance": 0}));
    assert!(message.contains("0.001"), "{message}");
}
