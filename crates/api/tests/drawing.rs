// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drawing sheets (decisions 0068 and 0069) through the JSON API.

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

fn block() -> Api {
    let mut api = Api::new();
    x(&mut api, "sketch.create", json!({"plane": "xy"}));
    x(
        &mut api,
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 80, "y": 60}}),
    );
    x(
        &mut api,
        "feature.extrude",
        json!({"sketch": 0, "distance": 20}),
    );
    api
}

#[test]
fn a_block_has_its_views_and_dimensions_follow_the_part() {
    let mut api = block();
    let plain = call(&mut api, &json!({"method": "drawing"}));
    assert_eq!(plain["width"], 297.0);
    assert!(plain["notes"].as_array().unwrap().is_empty());
    let count = |sheet: &Value, style: &str| {
        sheet["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["style"] == style)
            .count()
    };
    // Four edges in each of front, top and right; nine in the isometric.
    assert_eq!(count(&plain, "visible"), 4 + 4 + 4 + 9);
    x(
        &mut api,
        "drawing.annotate",
        json!({"type": "overall", "view": "front"}),
    );
    x(
        &mut api,
        "drawing.annotate",
        json!({"type": "diameter", "view": "top", "face": "f9/nothing"}),
    );
    x(
        &mut api,
        "drawing.set",
        json!({"section": "x", "section_at": 40}),
    );
    let sheet = call(&mut api, &json!({"method": "drawing"}));
    assert!(count(&sheet, "thin") > count(&plain, "thin"));
    let notes = sheet["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].as_str().unwrap().contains("no longer exists"));
}

#[test]
fn the_same_part_writes_the_same_files() {
    let folder = std::env::temp_dir().join(format!("cndt-drawing-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut api = block();
    for ending in ["pdf", "svg", "dxf"] {
        let path = folder.join(format!("a.{ending}"));
        let export = json!({"method": "export_drawing", "path": path});
        call(&mut api, &export);
        let first = std::fs::read(&path).unwrap();
        call(&mut api, &export);
        assert_eq!(first, std::fs::read(&path).unwrap(), "{ending}");
        assert!(first.len() > 500, "{ending}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
