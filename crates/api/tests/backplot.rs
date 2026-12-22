// SPDX-License-Identifier: AGPL-3.0-or-later
//! Backplot of an outside program through the one API (decision 0042).
#![allow(clippy::unwrap_used)]

use cndt_api::Api;

#[test]
fn an_outside_program_is_read_and_drawn() {
    let path = std::env::temp_dir().join(format!("cndt-backplot-{}.nc", std::process::id()));
    std::fs::write(&path, "G21 G90\nT1 M6\nG0 X0 Y0 Z5.\nG1 Z-1. F100\nM30\n").unwrap();
    let mut api = Api::new();
    assert!(api.backplot_toolpath().is_err());
    let request = serde_json::json!({"method": "backplot", "path": path});
    let reply: serde_json::Value =
        serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["moves"], 1);
    assert_eq!(reply["result"]["incomplete"], false);
    assert!(api.backplot_toolpath().unwrap().starts_with(b"CNDTTPH2"));
    // The only drawn piece is the feed move on line 4.
    let mut line = |segment: u32| -> serde_json::Value {
        let request = serde_json::json!({"method": "backplot_line", "segment": segment});
        serde_json::from_str(&api.handle_json(&request.to_string())).unwrap()
    };
    let shown = line(0);
    assert_eq!(shown["result"]["line"], 4, "{shown}");
    assert_eq!(shown["result"]["from"], 1);
    assert_eq!(shown["result"]["text"][3], "G1 Z-1. F100");
    assert_eq!(line(1)["ok"], false);
}

#[test]
fn a_macro_is_found_in_the_shared_folder_and_the_one_beside_the_file_wins() {
    let root = std::env::temp_dir().join(format!("cndt-macros-{}", std::process::id()));
    let (jobs, shared) = (root.join("jobs"), root.join("shared"));
    std::fs::create_dir_all(&jobs).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    let path = jobs.join("part.nc");
    std::fs::write(&path, "G21 G90\nG0 X0 Y0 Z5.\nM98 P100\nM30\n").unwrap();
    std::fs::write(shared.join("100.nc"), "G1 X1. F100\nX2.\nM99\n").unwrap();
    let mut api = Api::new();
    let mut moves = |macros: Option<&std::path::Path>| {
        let request = serde_json::json!({"method": "backplot", "path": path, "macros": macros});
        let reply: serde_json::Value =
            serde_json::from_str(&api.handle_json(&request.to_string())).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        (
            reply["result"]["moves"].as_u64().unwrap(),
            reply["result"]["incomplete"].as_bool().unwrap(),
        )
    };
    let (alone, incomplete) = moves(None);
    assert!(incomplete && alone == 0, "{alone}");
    assert_eq!(moves(Some(&shared)), (2, false));
    std::fs::write(jobs.join("100.nc"), "G1 X1. F100\nM99\n").unwrap();
    assert_eq!(moves(Some(&shared)), (1, false));
    std::fs::remove_dir_all(&root).unwrap();
}
