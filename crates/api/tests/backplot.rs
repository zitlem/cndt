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
}
