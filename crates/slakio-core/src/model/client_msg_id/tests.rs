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

#[test]
fn client_msg_id_is_a_lowercase_uuid_v4_and_parse_is_strict() {
    let id = ClientMsgId::from_bytes([0xff; 16]);
    assert_eq!(id.as_str(), "ffffffff-ffff-4fff-bfff-ffffffffffff");
    let id = ClientMsgId::from_bytes([0; 16]);
    assert_eq!(id.as_str(), "00000000-0000-4000-8000-000000000000");
    let id = ClientMsgId::from_bytes([
        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0,
    ]);
    assert_eq!(id.as_str(), "12345678-9abc-4ef0-9234-56789abcdef0");
    let a = ClientMsgId::random();
    let b = ClientMsgId::random();
    assert_ne!(a, b, "a new one each time");
    for id in [a, b] {
        assert_eq!(ClientMsgId::parse(id.as_str()), Some(id), "parses back");
        assert_eq!(&id.as_str()[14..15], "4");
        assert!("89ab".contains(&id.as_str()[19..20]), "{}", id.as_str());
    }
}
