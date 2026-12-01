use super::*;

#[test]
fn only_a_lowercase_uuid_text_is_an_id_and_debug_never_prints_it() {
    let good = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";
    assert_eq!(ClientMsgId::parse(good).map(|id| id.as_str().to_string()), Some(good.to_string()));
    for bad in [
        "",
        "0F8E2C1A-5B3D-4E6F-9A7B-1C2D3E4F5A6B",
        "0f8e2c1a5b3d4e6f9a7b1c2d3e4f5a6b",
        "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6",
        "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b0",
        "0f8e2c1a-5b3d-4e6f-9a7b_1c2d3e4f5a6b",
        "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6g",
        "0f8e2c1a-5b3d-4e6f-9a7-b1c2d3e4f5a6b",
        "123abc456-...",
        "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6\u{e9}",
    ] {
        assert_eq!(ClientMsgId::parse(bad), None, "{bad:?}");
    }
    let shown = format!("{:?}", ClientMsgId::parse(good));
    assert!(!shown.contains("0f8e") && !shown.contains("5a6b"), "{shown}");
}
