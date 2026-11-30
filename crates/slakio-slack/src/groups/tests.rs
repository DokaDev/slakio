use super::*;
use serde_json::json;

fn handles(v: &Value) -> Vec<(String, String)> {
    read(v).into_iter().map(|(id, h)| (id, h.line().into_string())).collect()
}

#[test]
fn each_group_is_kept_by_its_id_with_its_handle() {
    let v = json!({"ok": true, "usergroups": [
        {"id": "S0FAKE1", "handle": "fake-handle", "name": "Fake team", "users": ["U1"]},
        {"id": "S0FAKE2", "handle": "@other-fake"},
    ]});
    let want = [("S0FAKE1", "fake-handle"), ("S0FAKE2", "other-fake")].map(|(i, h)| (i.to_string(), h.to_string()));
    assert_eq!(handles(&v), want);
}

#[test]
fn a_group_of_another_shape_is_left_out() {
    let long = "h".repeat(HANDLE_MAX_BYTES + 1);
    let v = json!({"ok": true, "usergroups": [
        {"id": "S0FAKE1"},
        {"handle": "no-id"},
        {"id": "S0 FAKE", "handle": "blank-in-id"},
        {"id": "S0FAKE3>", "handle": "markup-in-id"},
        {"id": "S".repeat(40), "handle": "id-too-long"},
        {"id": 7, "handle": "number-id"},
        {"id": "S0FAKE4", "handle": 7},
        {"id": "S0FAKE5", "handle": ""},
        {"id": "S0FAKE7", "handle": long},
        "not a group",
    ]});
    assert!(handles(&v).is_empty(), "{:?}", handles(&v));
    assert!(read(&json!({"ok": true})).is_empty());
    assert!(read(&json!({"ok": true, "usergroups": {"id": "S0FAKE1"}})).is_empty());
}

#[test]
fn a_handle_is_drawn_without_control_or_bidi_characters() {
    let v = json!({"ok": true, "usergroups": [{"id": "S0FAKE1", "handle": "fa\u{202e}ke\u{1b}[31m-\u{7}team"}]});
    let got = handles(&v);
    assert_eq!(got.len(), 1);
    assert!(got[0].1.chars().all(|c| !c.is_control() && c != '\u{202e}'), "{:?}", got[0].1);
    assert!(got[0].1.starts_with("fake"), "{:?}", got[0].1);
}

#[test]
fn at_most_groups_max_are_kept() {
    let many: Vec<Value> = (0..GROUPS_MAX + 5).map(|i| json!({"id": format!("S{i}"), "handle": "h"})).collect();
    assert_eq!(read(&json!({"ok": true, "usergroups": many})).len(), GROUPS_MAX);
}
