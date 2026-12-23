//! The names slakio knows in rich text: each element Slack documents in detail, the keys it may
//! have and what each key holds. Anything outside this table is unknown to slakio.

/// What the value of a key is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Holds {
    Text,
    Flag,
    Number,
    /// One of these words.
    OneOf(&'static [&'static str]),
    /// An object of flags ([`STYLES`]).
    Style,
    /// A list of elements of these types.
    Elements(&'static [&'static str]),
}

/// A key and what it holds.
type Key = (&'static str, Holds);

/// The blocks a person's message is made of.
pub(crate) const BLOCKS: &[&str] = &["rich_text"];

/// The flags a `style` object may have.
pub(crate) const STYLES: &[&str] =
    &["bold", "italic", "strike", "underline", "code", "highlight", "client_highlight", "unlink"];

const CONTAINERS: &[&str] = &["rich_text_section", "rich_text_list", "rich_text_quote", "rich_text_preformatted"];

const INLINE: &[&str] =
    &["text", "link", "user", "channel", "usergroup", "broadcast", "emoji", "date", "color", "team"];

/// The keys of the block or element of type `kind` (besides `type`); `None` for an unknown one.
pub(crate) fn keys(kind: &str) -> Option<&'static [Key]> {
    use Holds::{Elements, Flag, Number, OneOf, Style, Text};
    Some(match kind {
        "rich_text" => &[("elements", Elements(CONTAINERS)), ("block_id", Text)],
        "rich_text_section" => &[("elements", Elements(INLINE))],
        "rich_text_list" => &[
            ("elements", Elements(&["rich_text_section"])),
            ("style", OneOf(&["bullet", "ordered"])),
            ("indent", Number),
            ("offset", Number),
            ("border", Number),
        ],
        "rich_text_quote" => &[("elements", Elements(INLINE)), ("border", Number)],
        "rich_text_preformatted" => {
            &[("elements", Elements(&["text", "link"])), ("border", Number), ("language", Text)]
        }
        "text" => &[("text", Text), ("style", Style)],
        "link" => &[
            ("url", Text),
            ("text", Text),
            ("unsafe", Flag),
            ("from_llm", Flag),
            ("is_slack_url", Flag),
            ("truncated", Flag),
            ("style", Style),
        ],
        "user" => &[("user_id", Text), ("style", Style), ("from_llm", Flag)],
        "channel" => &[("channel_id", Text), ("tab_id", Text), ("style", Style), ("from_llm", Flag)],
        "usergroup" => &[("usergroup_id", Text), ("style", Style)],
        "broadcast" => &[("range", OneOf(&["here", "channel", "everyone"])), ("style", Style)],
        // `skin_tone` is not documented as a key; slakio knows it all the same.
        "emoji" => &[("name", Text), ("unicode", Text), ("skin_tone", Number), ("style", Style)],
        "date" => &[
            ("timestamp", Number),
            ("format", Text),
            ("timezone", Text),
            ("url", Text),
            ("fallback", Text),
            ("style", Style),
        ],
        "color" => &[("value", Text), ("style", Style)],
        "team" => &[("team_id", Text), ("style", Style)],
        _ => return None,
    })
}
