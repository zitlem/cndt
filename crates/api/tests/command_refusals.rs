// SPDX-License-Identifier: AGPL-3.0-or-later
//! Every registered command refuses bad input with a message and leaves the
//! document unchanged. The tests walk the registry, so a new command is
//! covered without being listed here.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cndt_api::Api;
use serde_json::{Map, Value, json};

fn call(api: &mut Api, request: &Value) -> Value {
    serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
}

fn execute(api: &mut Api, command: &str, args: Value) -> Value {
    call(
        api,
        &json!({"method": "execute", "command": command, "args": args}),
    )
}

/// The one command whose arguments all have defaults, so that an empty set
/// is a complete request: a work point at the origin.
const COMPLETE_WHEN_EMPTY: &str = "reference.add_work_point";

/// A document with something in it for a command to damage: a parameter, a
/// sketch, a solid, work geometry and a setup.
fn populated() -> Api {
    let mut api = Api::new();
    for (command, args) in [
        (
            "parameter.set",
            json!({"name": "width", "value": 40, "unit": "mm"}),
        ),
        ("sketch.create", json!({"plane": "xy"})),
        (
            "sketch.add_rectangle",
            json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 40, "y": 30}}),
        ),
        ("feature.extrude", json!({"sketch": 0, "distance": 10})),
        (
            "reference.add_work_plane",
            json!({"plane": "xy", "offset": 5}),
        ),
        ("cam.add_setup", json!({"side": "top"})),
    ] {
        let reply = execute(&mut api, command, args);
        assert_eq!(reply["ok"], true, "{command}: {reply}");
    }
    api
}

/// Everything a command could change: the document and its history, as text.
fn snapshot(api: &mut Api) -> String {
    let state = call(api, &json!({"method": "state"}));
    let result = &state["result"];
    assert!(result["document"].is_object(), "{state}");
    json!([
        result["document"],
        result["undo"],
        result["redo"],
        result["dirty"]
    ])
    .to_string()
}

fn specs(api: &mut Api) -> Vec<Value> {
    let reply = call(api, &json!({"method": "commands"}));
    let specs = reply["result"].as_array().unwrap().clone();
    assert!(!specs.is_empty());
    specs
}

/// A value of the right type for an argument, so that the builder gets past
/// the other required arguments and reaches the one under test.
fn plausible(kind: &str) -> Value {
    match kind {
        "text" => json!("x"),
        "number" => json!(1),
        "unit" => json!("mm"),
        "id" => json!(0),
        "boolean" => json!(true),
        "point" => json!({"x": 1, "y": 2}),
        "plane" => json!("xy"),
        "constraint" => json!({"type": "horizontal", "line": 4}),
        "operation" => json!("join"),
        "profiles" => json!([[4, 5, 6, 7]]),
        "ids" => json!([0]),
        "depth" => json!("through"),
        "faces" => json!(["f0/end/4-5-6-7"]),
        "edges" => json!([["f0/side/4", "f0/side/5"]]),
        "operations" => json!([{"type": "face"}]),
        "definition" => json!({"type": "holes"}),
        "curves" => json!([{"type": "line", "start": [0, 0], "end": [10, 0]}]),
        "points" => json!([{"x": 0, "y": 0}, {"x": 5, "y": 5}, {"x": 9, "y": 2}]),
        "shape" => json!({"type": "line", "start": {"x": 0, "y": 0}, "end": {"x": 1, "y": 0}}),
        other => panic!("no sample value for argument kind {other:?}; add one"),
    }
}

/// Values that no argument of this kind accepts.
fn wrong(kind: &str) -> Vec<Value> {
    let mut values = vec![Value::Null, json!({"wrong": true})];
    values.push(if kind == "boolean" {
        json!("yes")
    } else {
        json!(true)
    });
    values
}

/// Further arguments that make a command read the argument under test: some
/// are only read for one kind of operation or tool, or beside a partner.
fn context(command: &str, argument: &str) -> Value {
    match (command, argument) {
        ("cam.add_operation", "width" | "face") => {
            json!({"type": "chamfer", "face": "x", "width": 1})
        }
        (
            "cam.add_operation",
            "floor" | "finish" | "rest" | "tool" | "trochoidal" | "adaptive" | "step",
        ) => {
            json!({"type": "pocket", "floor": "x"})
        }
        ("cam.add_operation", "sketch") => json!({"type": "engrave"}),
        ("cam.add_operation", "set_offset" | "tolerance") => json!({"type": "probe", "face": "x"}),
        ("cam.add_operation", "turn" | "cut_depth" | "pitch") => {
            json!({"type": "turn", "turn": "face"})
        }
        ("feature.surface", "sketch" | "distance" | "name") => {
            json!({"type": "extrude", "sketch": 0, "distance": 1})
        }
        ("feature.surface", "angle" | "axis" | "axis_line") => {
            json!({"type": "revolve", "sketch": 0})
        }
        ("feature.surface", "sketches") => json!({"type": "loft"}),
        ("feature.surface", "surface" | "thickness") => {
            json!({"type": "thicken", "surface": 0, "thickness": 1})
        }
        ("feature.surface", "surfaces") => json!({"type": "stitch"}),
        ("feature.surface", "keep_inside") => {
            json!({"type": "trim", "surface": 0, "sketch": 0})
        }
        ("cam.add_lathe_setup", _) => json!({"stock_diameter": 30}),
        ("cam.add_operation", "hole" | "taper" | "top") => json!({"type": "wire", "face": "x"}),
        ("cam.add_wire_setup", _) => json!({"diameter": 0.25}),
        ("cam.add_wrap_setup", _) => json!({"radius": 25}),
        ("cam.add_operation", "stepover" | "pattern" | "curves" | "tilt") => {
            json!({"type": "surface"})
        }
        ("cam.add_operation", "stepdown" | "allowance") => json!({"type": "rough"}),
        ("cam.add_operation", "tab_width" | "tab_height") => {
            json!({"type": "contour", "face": "x", "tabs": 2})
        }
        (
            "cam.add_operation",
            "tabs" | "depth" | "compensation" | "lead" | "lead_size" | "entry",
        ) => {
            json!({"type": "contour", "face": "x"})
        }
        ("cam.add_operation", _) => json!({"type": "holes"}),
        ("cam.add_setup", _) => json!({"side": "top"}),
        ("cam.set_tool", "thread") => json!({"kind": "tap"}),
        (
            "cam.set_tool",
            "flute_length" | "stickout" | "shank_diameter" | "holder_diameter" | "holder_length",
        ) => json!({
            "kind": "end_mill", "flute_length": 20, "stickout": 40, "shank_diameter": 6,
            "holder_diameter": 30, "holder_length": 50
        }),
        ("cam.set_tool", _) => json!({"kind": "end_mill"}),
        ("cam.apply_material", _) => json!({"material": "brass"}),
        ("drawing.annotate", "from" | "to") => {
            json!({"type": "distance", "view": "front", "from": "a", "to": "b"})
        }
        ("drawing.annotate", "face") => json!({"type": "diameter", "view": "top", "face": "a"}),
        ("drawing.annotate", "x" | "y" | "text") => {
            json!({"type": "note", "x": 1, "y": 1, "text": "a"})
        }
        ("drawing.annotate", _) => json!({"type": "overall", "view": "front"}),
        ("drawing.set", "section_at") => json!({"section": "x"}),
        ("assembly.joint", _) => json!({"type": "rigid", "parent": 0, "child": 1}),
        ("cam.set_vise", _) => json!({"grip": 5}),
        ("feature.chamfer" | "feature.fillet", _) => json!({"faces": ["f0/end/4-5-6-7"]}),
        ("feature.hole" | "feature.edit_hole", "counterbore_diameter" | "counterbore_depth") => {
            json!({"diameter": 5, "counterbore_diameter": 9, "counterbore_depth": 3})
        }
        ("feature.hole" | "feature.edit_hole", "thread_depth") => json!({"thread": "M6x1.0"}),
        ("feature.hole" | "feature.edit_hole", _) => json!({"diameter": 5}),
        _ => json!({}),
    }
}

/// Runs a call that must be refused and returns the message.
fn refused(api: &mut Api, before: &str, command: &str, args: Value) -> String {
    let reply = execute(api, command, args.clone());
    assert_eq!(reply["ok"], false, "{command} accepted {args}");
    let kind = reply["error"]["kind"].as_str().unwrap_or_default();
    assert!(!kind.is_empty() && kind != "internal", "{command}: {reply}");
    let message = reply["error"]["message"].as_str().unwrap_or_default();
    assert!(!message.is_empty(), "{command}: {reply}");
    assert_eq!(snapshot(api), before, "{command} {args} changed something");
    message.to_owned()
}

#[test]
fn every_command_refuses_an_empty_parameter_set() {
    let mut api = populated();
    let before = snapshot(&mut api);
    for spec in specs(&mut api) {
        let command = spec["name"].as_str().unwrap();
        if command != COMPLETE_WHEN_EMPTY {
            refused(&mut api, &before, command, json!({}));
        }
    }
}

#[test]
fn a_work_point_with_no_arguments_is_added_and_undone() {
    let mut api = populated();
    let before = call(&mut api, &json!({"method": "state"}))["result"]["document"].clone();
    let reply = execute(&mut api, COMPLETE_WHEN_EMPTY, json!({}));
    assert_eq!(reply["ok"], true, "{reply}");
    let reply = call(&mut api, &json!({"method": "undo"}));
    assert_eq!(reply["result"]["document"], before);
}

#[test]
fn every_command_refuses_arguments_that_are_not_an_object() {
    let mut api = populated();
    let before = snapshot(&mut api);
    for spec in specs(&mut api) {
        let command = spec["name"].as_str().unwrap();
        for args in [json!([]), json!("x"), json!(1), json!(true)] {
            refused(&mut api, &before, command, args);
        }
    }
}

#[test]
fn every_argument_refuses_a_value_of_the_wrong_type() {
    let mut api = populated();
    // A sketch after the solid, which `sketch.project_edge` can project into.
    let reply = execute(&mut api, "sketch.create", json!({"plane": "xy"}));
    assert_eq!(reply["ok"], true, "{reply}");
    let before = snapshot(&mut api);
    for spec in specs(&mut api) {
        let command = spec["name"].as_str().unwrap();
        let args = spec["args"].as_array().unwrap();
        for target in args {
            let name = target["name"].as_str().unwrap();
            // The API computes this one itself and replaces what is sent.
            if (command, name) == ("sketch.project_edge", "shape") {
                continue;
            }
            for value in wrong(target["kind"].as_str().unwrap()) {
                let mut given: Map<String, Value> = args
                    .iter()
                    .filter(|arg| arg["required"] == true)
                    .map(|arg| {
                        (
                            arg["name"].as_str().unwrap().to_owned(),
                            plausible(arg["kind"].as_str().unwrap()),
                        )
                    })
                    .collect();
                given.extend(context(command, name).as_object().unwrap().clone());
                given.insert(name.to_owned(), value);
                let message = refused(&mut api, &before, command, Value::Object(given));
                // Naming the argument shows it was refused for its own value,
                // not for another one of the call.
                assert!(
                    message.contains(name),
                    "{command}: the refusal of {name:?} does not name it: {message}"
                );
            }
        }
    }
}
