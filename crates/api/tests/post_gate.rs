// SPDX-License-Identifier: AGPL-3.0-or-later
//! The post gates of docs/safety.md, through the JSON API: gate 4 (a program
//! with verification problems is refused unless overridden, and the override
//! is listed in the header), gate 2 (an unverified post and machine are
//! flagged) and the naming of an edited or custom post in the header.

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

    fn exec(&mut self, command: &str, args: Value) {
        let reply = self.call(json!({"method": "execute", "command": command, "args": args}));
        assert_eq!(reply["ok"], true, "{command} {args}: {reply}");
    }

    fn shipped(&mut self, post: &str) -> String {
        self.call(json!({"method": "post_source", "post": post}))["result"]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

/// A 60 × 40 × 20 block, faced on top in one setup.
fn block() -> Session {
    let mut s = Session { api: Api::new() };
    s.exec("sketch.create", json!({"plane": "xy", "name": "Block"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 60, "y": 40}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 20}));
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 3}));
    s.exec("cam.add_setup", json!({"side": "top"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    s
}

/// The shipped Mazak post with every cutting move written as a rapid: a
/// problem the read-back finds (it cuts what was planned, but as G0).
fn rapid_cuts(s: &mut Session) -> String {
    let shipped = s.shipped("mazak-smoothg");
    let edited = shipped.replacen("linear = \"G1\"", "linear = \"G0\"", 1);
    assert_ne!(edited, shipped, "the post has no linear = \"G1\"");
    edited
}

#[test]
fn a_problem_refuses_the_post_without_the_override() {
    let mut s = block();
    let definition = rapid_cuts(&mut s);
    let reply = s.call(json!({
        "method": "post", "definition": definition, "machine": "mazak-hcn-5000", "setup": 0
    }));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(reply["error"]["kind"], "verification", "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains("or post with override"), "{message}");
    assert!(message.contains("a cutting move"), "{message}");
}

#[test]
fn the_override_posts_and_is_listed_in_the_header() {
    let mut s = block();
    let definition = rapid_cuts(&mut s);
    let reply = s.call(json!({
        "method": "post", "definition": definition, "machine": "mazak-hcn-5000",
        "setup": 0, "override": true
    }));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    // Header comments come before the first numbered block.
    let head = gcode.split("\nN10 ").next().unwrap();
    assert!(
        head.contains("VERIFICATION OVERRIDDEN BY THE USER"),
        "{gcode}"
    );
    // The problem itself is listed under it.
    assert!(head.to_uppercase().contains("A CUTTING MOVE"), "{gcode}");
}

#[test]
fn a_clean_program_has_no_override_line() {
    let mut s = block();
    let reply = s.call(json!({"method": "post", "post": "mazak-smoothg", "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(!gcode.contains("OVERRIDDEN"), "{gcode}");
}

#[test]
fn a_definition_the_post_cannot_load_is_refused_even_with_the_override() {
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let broken = shipped.replacen("linear = \"G1\"", "linear = \"G1\"\nbogus_key = 1", 1);
    let reply = s.call(json!({
        "method": "post", "definition": broken, "setup": 0, "override": true
    }));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_ne!(reply["error"]["kind"], "verification", "{reply}");
}

#[test]
fn an_unverified_post_and_machine_are_flagged() {
    let mut s = block();
    let reply = s.call(json!({
        "method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setup": 0
    }));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(
        gcode.contains("POST MAZAK-SMOOTHG 0.1.0 UNVERIFIED"),
        "{gcode}"
    );
    assert!(gcode.contains("UNVERIFIED POST"), "{gcode}");
    let notes = reply["result"]["notes"].to_string();
    assert!(notes.contains("definition is unverified"), "{notes}");

    // The verification report lists them for review, without blocking.
    let verify = s.call(json!({
        "method": "verify", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setups": [0]
    }));
    assert_ne!(verify["result"]["verdict"], "problems", "{verify}");
    let review = verify["result"]["review"].to_string();
    assert!(review.contains("unverified"), "{review}");
}

#[test]
fn an_edited_post_is_named_in_the_header() {
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    // Unchanged text is the shipped post: no note.
    let reply = s.call(json!({"method": "post", "definition": shipped, "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(!gcode.contains("EDITED POST"), "{gcode}");
    assert!(!gcode.contains("CUSTOM POST"), "{gcode}");

    // Any change is named, with the post it came from.
    let edited = shipped.replacen("linear = \"G1\"", "linear = \"G01\"", 1);
    assert_ne!(edited, shipped);
    let reply = s.call(json!({"method": "post", "definition": edited, "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(
        gcode.contains("EDITED POST: CHANGED FROM THE SHIPPED MAZAK-SMOOTHG"),
        "{gcode}"
    );
}

#[test]
fn a_custom_post_is_named_in_the_header() {
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let custom = shipped.replacen("id = \"mazak-smoothg\"", "id = \"my-shop-post\"", 1);
    assert_ne!(custom, shipped, "the post has no id = \"mazak-smoothg\"");
    let reply = s.call(json!({"method": "post", "definition": custom, "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(
        gcode.contains("CUSTOM POST MY-SHOP-POST: NOT SHIPPED WITH CNDT"),
        "{gcode}"
    );
}

/// Posting with an edited Mazak post: refused as a verification problem
/// that says `words`.
fn refused(s: &mut Session, definition: &str, words: &str) {
    let reply = s.call(json!({
        "method": "post", "definition": definition, "machine": "mazak-hcn-5000", "setup": 0
    }));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(reply["error"]["kind"], "verification", "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains(words), "{message}");
}

#[test]
fn a_spindle_left_running_at_the_end_refuses_the_post() {
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let edited = shipped.replacen("    \"M5\",\n    # Spindle back", "    # Spindle back", 1);
    assert_ne!(edited, shipped, "the post's end has no M5");
    refused(&mut s, &edited, "spindle running at the end");
}

#[test]
fn a_spindle_stopped_only_after_the_program_end_refuses_the_post() {
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let edited = shipped
        .replacen("    \"M5\",\n    # Spindle back", "    # Spindle back", 1)
        .replacen("    \"M30\",\n", "    \"M30\",\n    \"M5\",\n", 1);
    refused(&mut s, &edited, "spindle running at the end");
}

#[test]
fn a_rapid_posted_to_the_wrong_place_refuses_the_post() {
    // An extra rapid to a harmless place: it cuts nothing differently.
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let edited = shipped.replacen(
        "end = [\n    \"M9\",",
        "end = [\n    \"G0 X0. Y0. Z200.\",\n    \"M9\",",
        1,
    );
    assert_ne!(edited, shipped, "the post's end does not start with M9");
    refused(&mut s, &edited, "goes somewhere else");
}

#[test]
fn a_return_home_in_absolute_mode_refuses_the_post() {
    // Without G91, "G30 Z0." first goes to the part's Z0.
    let mut s = block();
    let shipped = s.shipped("mazak-smoothg");
    let edited = shipped.replace("\"G91 G30 Z0.\",", "\"G30 Z0.\",");
    assert_ne!(edited, shipped, "the post has no G91 G30 Z0.");
    refused(&mut s, &edited, "absolute mode");
}

#[test]
fn a_table_turned_without_going_home_refuses_the_post() {
    let mut s = block();
    s.exec("cam.add_setup", json!({"side": "right", "index": 90}));
    s.exec("cam.add_operation", json!({"setup": 1, "type": "face"}));
    let shipped = s.shipped("mazak-smoothg");
    // The table also turns back to the part's height first.
    let edited = shipped.replacen(
        "index = \"G0 {axis}{angle}\"",
        "index = \"G0 Z5.\\nG0 {axis}{angle}\"",
        1,
    );
    assert_ne!(edited, shipped, "the post has no index line");
    let reply = s.call(json!({
        "method": "verify", "definition": edited, "machine": "mazak-hcn-5000",
        "setups": [0, 1]
    }));
    assert_eq!(reply["result"]["verdict"], "problems", "{reply}");
    let problems = reply["result"]["problems"].to_string();
    assert!(problems.contains("turns the table"), "{problems}");
}

#[test]
fn every_shipped_post_leaves_nothing_running_and_goes_where_planned() {
    for post in ["fanuc-mill", "haas-mill", "linuxcnc-mill", "mazak-smoothg"] {
        let mut s = block();
        s.exec("cam.add_setup", json!({"side": "bottom", "work_offset": 2}));
        s.exec("cam.add_operation", json!({"setup": 1, "type": "face"}));
        let verify = s.call(json!({"method": "verify", "post": post, "setups": [0, 1]}));
        assert_eq!(verify["ok"], true, "{post}: {verify}");
        assert_ne!(verify["result"]["verdict"], "problems", "{post}: {verify}");
        let review = verify["result"]["review"].to_string();
        assert!(!review.contains("not read back"), "{post}: {review}");
    }
}

/// The test block with a drilled hole, so a post without canned cycles
/// writes it as plain moves.
fn drilled() -> Session {
    let mut s = block();
    let probe =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"plane": "xy"}}));
    let top = probe["result"]["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap())
        .filter_map(Value::as_str)
        .find(|n| n.starts_with("f0/end/"))
        .unwrap()
        .to_owned();
    let state =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"face": top}}));
    let sketch = state["result"]["document"]["next_sketch"].as_u64().unwrap() - 1;
    // The face's sketch has its own origin: any point near it is on the top.
    s.exec(
        "sketch.add_point",
        json!({"sketch": sketch, "at": {"x": 5, "y": 5}}),
    );
    s.exec(
        "feature.hole",
        json!({"sketch": sketch, "diameter": 5, "depth": "through"}),
    );
    s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));
    s
}

#[test]
fn grbl_is_read_back_and_verifies_clean() {
    let mut s = drilled();
    let verify = s.call(json!({"method": "verify", "post": "grbl", "setups": [0]}));
    assert_eq!(verify["ok"], true, "{verify}");
    assert_ne!(verify["result"]["verdict"], "problems", "{verify}");
    let review = verify["result"]["review"].to_string();
    assert!(!review.contains("not read back"), "{review}");
    let text = verify["result"]["text"].as_str().unwrap();
    assert!(text.contains("it cuts what was planned"), "{text}");
}

#[test]
fn a_wrong_grbl_spindle_speed_refuses_the_post() {
    let mut s = drilled();
    let shipped = s.shipped("grbl");
    let edited = shipped.replacen("spindle_cw = \"M3 S{rpm}\"", "spindle_cw = \"M3 S100\"", 1);
    assert_ne!(edited, shipped, "the post has no spindle line");
    let reply = s.call(json!({"method": "post", "definition": edited, "setup": 0}));
    assert_eq!(reply["error"]["kind"], "verification", "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains("S100"), "{message}");
}

/// A request for a tool that cannot be read for certain leaves the program
/// "not read back", never passed.
#[test]
fn a_doubtful_grbl_tool_request_is_not_passed() {
    let shipped = drilled().shipped("grbl");
    for (from, to) in [
        // A digit against the tool number: the operator reads another tool.
        ("tool {tool}, then", "tool 9{tool}, then"),
        // Nothing waits for the operator.
        ("then resume)\",\n    \"M0\",", "then resume)\","),
    ] {
        let mut s = drilled();
        let edited = shipped.replacen(from, to, 1);
        assert_ne!(edited, shipped, "the post has no {from}");
        let verify = s.call(json!({"method": "verify", "definition": edited, "setups": [0]}));
        let review = verify["result"]["review"].to_string();
        assert!(review.contains("not read back"), "{verify}");
        let text = verify["result"]["text"].as_str().unwrap();
        assert!(!text.contains("it cuts what was planned"), "{text}");
    }
}

/// A 800 × 40 × 20 block: wider than the HCN-5000's 730 mm of X travel.
fn too_wide() -> Session {
    let mut s = Session { api: Api::new() };
    s.exec("sketch.create", json!({"plane": "xy", "name": "Block"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 800, "y": 40}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 20}));
    s.exec("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 3}));
    s.exec("cam.add_setup", json!({"side": "top"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    s
}

#[test]
fn a_broken_machine_limit_refuses_the_post_and_the_override_does_not_lift_it() {
    // The same part posts without a machine, so the refusal is the limit.
    let mut s = too_wide();
    let reply = s.call(json!({"method": "post", "post": "mazak-smoothg", "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");

    for override_problems in [false, true] {
        let reply = s.call(json!({
            "method": "post", "post": "mazak-smoothg", "machine": "mazak-hcn-5000",
            "setup": 0, "override": override_problems
        }));
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(reply["error"]["kind"], "machine", "{reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains("travel"), "{message}");
        assert!(reply["result"].is_null(), "{reply}");
    }

    // Verification reports it as a problem too.
    let verify = s.call(json!({
        "method": "verify", "post": "mazak-smoothg", "machine": "mazak-hcn-5000", "setups": [0]
    }));
    assert_eq!(verify["result"]["verdict"], "problems", "{verify}");
}

#[test]
fn the_siemens_post_passes_verification_and_has_no_canned_cycles() {
    let mut s = block();
    s.exec(
        "cam.add_operation",
        json!({"setup": 0, "type": "contour", "face": "f0/start/4-5-6-7"}),
    );
    let reply = s.call(json!({"method": "post", "post": "siemens-mill", "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(gcode.contains("G71 ") && !gcode.contains("G8"), "{gcode}");
}

/// The drilled block with a 24 mm hole, which the end mill bores in circles,
/// in an inch project.
fn inch_part() -> Session {
    let mut s = drilled();
    let probe =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"plane": "xy"}}));
    let top = probe["result"]["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap())
        .filter_map(Value::as_str)
        .find(|n| n.starts_with("f0/end/"))
        .unwrap()
        .to_owned();
    let state =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"face": top}}));
    let sketch = state["result"]["document"]["next_sketch"].as_u64().unwrap() - 1;
    s.exec(
        "sketch.add_point",
        json!({"sketch": sketch, "at": {"x": 35, "y": 20}}),
    );
    s.exec(
        "feature.hole",
        json!({"sketch": sketch, "diameter": 24, "depth": "through"}),
    );
    s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));
    s.exec("document.set_units", json!({"units": "inch"}));
    s
}

/// Every shipped post writes inches under its inch word, and what it writes
/// is read back and cuts what was planned (decision 0055).
#[test]
fn every_shipped_post_writes_inches_that_read_back() {
    for (post, word) in [
        ("fanuc-mill", "G20"),
        ("grbl", "G20"),
        ("haas-mill", "G20"),
        ("linuxcnc-mill", "G20"),
        ("mazak-smoothg", "G20"),
        ("siemens-mill", "G700"),
    ] {
        let mut s = inch_part();
        let reply = s.call(json!({"method": "post", "post": post, "setup": 0}));
        assert_eq!(reply["ok"], true, "{post}: {reply}");
        let gcode = reply["result"]["gcode"].as_str().unwrap();
        let words: Vec<&str> = gcode.split_whitespace().collect();
        assert!(words.contains(&word), "{post}: {gcode}");
        for metric in ["G21", "G71"] {
            assert!(!words.contains(&metric), "{post}: {gcode}");
        }
        assert!(gcode.contains("INCH PROGRAM"), "{post}: {gcode}");
        // Through the 20 mm part by 1 mm: 21 / 25.4.
        assert!(gcode.contains("Z-0.8268"), "{post}: {gcode}");
        if post == "linuxcnc-mill" {
            assert!(gcode.contains("G64 P0.00039"), "{gcode}");
        }
        let verify = s.call(json!({"method": "verify", "post": post, "setups": [0]}));
        assert_eq!(verify["ok"], true, "{post}: {verify}");
        assert_ne!(verify["result"]["verdict"], "problems", "{post}: {verify}");
        let review = verify["result"]["review"].to_string();
        assert!(!review.contains("not read back"), "{post}: {review}");
    }
}

#[test]
fn a_post_that_cannot_select_inches_is_refused() {
    let mut s = inch_part();
    let shipped = s.shipped("mazak-smoothg");
    // A metric length, and a metric unit word, written into the post.
    for (from, to, why) in [
        ("\"G53 Z0.\",", "\"G53 Z-100.\",", "Z-100."),
        ("{units} G17", "G21 G17", "{units}"),
    ] {
        let edited = shipped.replacen(from, to, 1);
        assert_ne!(edited, shipped, "the post has no {from}");
        let reply = s.call(json!({
            "method": "post", "definition": edited, "setup": 0, "override": true
        }));
        assert_eq!(reply["ok"], false, "{reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{message}");
    }
}

#[test]
fn inch_tapping_reads_back_on_every_post_that_taps() {
    for post in ["fanuc-mill", "haas-mill", "linuxcnc-mill", "mazak-smoothg"] {
        let mut s = block();
        let probe = s.call(
            json!({"method": "execute", "command": "sketch.create", "args": {"plane": "xy"}}),
        );
        let top = probe["result"]["body"]["faces"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|names| names.as_array().unwrap())
            .filter_map(Value::as_str)
            .find(|n| n.starts_with("f0/end/"))
            .unwrap()
            .to_owned();
        let state =
            s.call(json!({"method": "execute", "command": "sketch.create", "args": {"face": top}}));
        let sketch = state["result"]["document"]["next_sketch"].as_u64().unwrap() - 1;
        s.exec(
            "sketch.add_point",
            json!({"sketch": sketch, "at": {"x": 5, "y": 5}}),
        );
        s.exec(
            "feature.hole",
            json!({"sketch": sketch, "thread": "M6", "thread_depth": 10, "depth": 15}),
        );
        s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));
        s.exec("document.set_units", json!({"units": "inch"}));
        let reply = s.call(json!({"method": "post", "post": post, "setup": 0}));
        assert_eq!(reply["ok"], true, "{post}: {reply}");
        let verify = s.call(json!({"method": "verify", "post": post, "setups": [0]}));
        assert_eq!(verify["ok"], true, "{post}: {verify}");
        assert_ne!(verify["result"]["verdict"], "problems", "{post}: {verify}");
        let review = verify["result"]["review"].to_string();
        assert!(!review.contains("not read back"), "{post}: {review}");
    }
}

/// A new inch project's own library drills and taps a 1/4-20 hole
/// (decision 0057).
#[test]
fn an_inch_project_taps_a_quarter_twenty_with_its_own_tools() {
    let mut s = Session { api: Api::new() };
    s.exec("document.set_units", json!({"units": "inch"}));
    s.exec("sketch.create", json!({"plane": "xy", "name": "Block"}));
    s.exec(
        "sketch.add_rectangle",
        json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 50.8, "y": 38.1}}),
    );
    s.exec("feature.extrude", json!({"sketch": 0, "distance": 19.05}));
    let probe =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"plane": "xy"}}));
    let top = probe["result"]["body"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|names| names.as_array().unwrap())
        .filter_map(Value::as_str)
        .find(|n| n.starts_with("f0/end/"))
        .unwrap()
        .to_owned();
    let state =
        s.call(json!({"method": "execute", "command": "sketch.create", "args": {"face": top}}));
    let sketch = state["result"]["document"]["next_sketch"].as_u64().unwrap() - 1;
    s.exec(
        "sketch.add_point",
        json!({"sketch": sketch, "at": {"x": 6, "y": 6}}),
    );
    s.exec(
        "feature.hole",
        json!({"sketch": sketch, "thread": "1/4-20", "thread_depth": 12.7, "depth": 16}),
    );
    s.exec(
        "cam.set_stock",
        json!({"side": 2.54, "top": 2.54, "bottom": 3.175}),
    );
    s.exec("cam.add_setup", json!({"side": "top"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "face"}));
    s.exec("cam.add_operation", json!({"setup": 0, "type": "holes"}));
    let reply = s.call(json!({"method": "post", "post": "mazak-smoothg", "setup": 0}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gcode = reply["result"]["gcode"].as_str().unwrap();
    assert!(gcode.contains("NO. 7 DRILL"), "{gcode}");
    assert!(gcode.contains("1/4-20 UNC TAP"), "{gcode}");
    // 20 threads per inch at 500 rpm is 25 in/min.
    assert!(gcode.contains("G84.2") && gcode.contains("F25."), "{gcode}");
    let verify = s.call(json!({"method": "verify", "post": "mazak-smoothg", "setups": [0]}));
    assert_ne!(verify["result"]["verdict"], "problems", "{verify}");
}
