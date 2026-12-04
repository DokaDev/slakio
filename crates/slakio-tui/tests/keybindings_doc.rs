//! `docs/keybindings.md` is generated from the key map; this fails when the committed file is
//! out of date. `SLAKIO_BLESS=1` writes it instead.

#[test]
fn keybindings_doc_is_up_to_date() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/keybindings.md");
    let want = slakio_tui::keymap::doc::render();
    if std::env::var_os("SLAKIO_BLESS").is_some_and(|v| v == "1") {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "docs/keybindings.md is out of date; run `SLAKIO_BLESS=1 cargo test -p slakio-tui --test keybindings_doc`"
    );
}

/// `Shift+Enter` reaches slakio as itself only with the kitty keyboard protocol (else as `Enter`,
/// which sends): the doc lists it with the keys that need the protocol, bound only then, and
/// never names it as the key that works everywhere for a new line.
#[test]
fn the_doc_marks_shift_enter_as_kitty_only() {
    let doc = slakio_tui::keymap::doc::render();
    let (_, kitty) = doc.split_once("\n## Keys that need the kitty keyboard protocol").expect("the section");
    assert!(kitty.contains("`Shift+Enter` as `Enter`"), "what the terminal sends without it:\n{kitty}");
    let row = "| `Shift+Enter` (bound only with the kitty keyboard protocol) | New line | `Ctrl+J` |";
    assert!(kitty.contains(row), "{kitty}");
    assert!(kitty.contains("| `Alt+Enter` | New line | `Ctrl+J` |"), "{kitty}");
}
