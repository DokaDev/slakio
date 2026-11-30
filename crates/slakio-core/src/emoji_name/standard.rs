//! The standard emoji by Slack's names: the gemoji names of the `emojis` crate, the common names
//! Slack spells otherwise ([`SPELLED`]) and the other names Slack takes for one it keeps under
//! another ([`ALIASES`]). One emoji is kept by Slack under one name ([`slack_name`]): `thumbsup`
//! is kept as `+1`, `simple_smile` as `slightly_smiling_face`.

/// The names Slack keeps that gemoji spells otherwise (the common ones), and gemoji's.
pub const SPELLED: &[(&str, &str)] = &[
    ("thinking_face", "thinking"),
    ("facepunch", "punch"),
    ("face_with_rolling_eyes", "roll_eyes"),
    ("hugging_face", "hugs"),
    ("star-struck", "star_struck"),
    ("face_with_hand_over_mouth", "hand_over_mouth"),
    ("face_with_monocle", "monocle_face"),
    ("face_with_raised_eyebrow", "raised_eyebrow"),
    ("smiling_face_with_3_hearts", "smiling_face_with_three_hearts"),
    ("rolling_on_the_floor_laughing", "rofl"),
    ("white_frowning_face", "frowning_face"),
    ("face_with_cowboy_hat", "cowboy_hat_face"),
    ("robot_face", "robot"),
    ("face_vomiting", "vomiting_face"),
    ("face_with_symbols_on_mouth", "cursing_face"),
    ("face_palm", "facepalm"),
    ("man-shrugging", "man_shrugging"),
    ("woman-shrugging", "woman_shrugging"),
    ("man-facepalming", "man_facepalming"),
    ("woman-facepalming", "woman_facepalming"),
    ("man-raising-hand", "raising_hand_man"),
    ("woman-raising-hand", "raising_hand_woman"),
    ("man-bowing", "bowing_man"),
    ("woman-bowing", "bowing_woman"),
    ("male-technologist", "man_technologist"),
    ("female-technologist", "woman_technologist"),
    ("the_horns", "metal"),
    ("spock-hand", "vulcan_salute"),
    ("hand_with_index_and_middle_fingers_crossed", "crossed_fingers"),
    ("heavy_heart_exclamation_mark_ornament", "heavy_heart_exclamation"),
    ("sports_medal", "medal_sports"),
    ("first_place_medal", "1st_place_medal"),
    ("spiral_calendar_pad", "spiral_calendar"),
    ("spiral_note_pad", "spiral_notepad"),
    ("lower_left_ballpoint_pen", "pen"),
    ("linked_paperclips", "paperclips"),
    ("mostly_sunny", "sun_behind_small_cloud"),
    ("partly_sunny_rain", "sun_behind_rain_cloud"),
    ("rain_cloud", "cloud_with_rain"),
    ("flag-us", "us"),
    ("flag-gb", "gb"),
    ("flag-kr", "kr"),
    ("flag-jp", "jp"),
];

/// Other names Slack takes for an emoji it keeps under another name: that name.
pub const ALIASES: &[(&str, &str)] = &[
    ("simple_smile", "slightly_smiling_face"),
    ("thumbsup_all", "+1"),
    ("grinning_face_with_star_eyes", "star-struck"),
];

/// The standard emoji that Slack's name `name` (no skin tone) stands for, if it is one.
pub fn standard(name: &str) -> Option<&'static emojis::Emoji> {
    let name = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, to)| *to);
    let name = SPELLED.iter().find(|(s, _)| *s == name).map_or(name, |(_, gemoji)| *gemoji);
    emojis::get_by_shortcode(name)
}

/// The name Slack keeps standard emoji `e` under: its own spelling where it has one
/// ([`SPELLED`]), gemoji's first name otherwise.
pub(crate) fn slack_name(e: &'static emojis::Emoji) -> Option<&'static str> {
    match SPELLED.iter().find(|(_, gemoji)| e.shortcodes().any(|s| s == *gemoji)) {
        Some((slack, _)) => Some(slack),
        None => e.shortcode(),
    }
}
