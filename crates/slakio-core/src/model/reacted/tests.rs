use super::*;
use crate::model::REACTIONS_MAX;
use crate::sanitize::Remote;

fn reaction(name: &str) -> Reaction {
    Reaction { name: Remote::new(name), count: 1, mine: false, users: vec![UserId::new("UONE")] }
}

fn add(list: &mut Vec<Reaction>, name: &str) -> bool {
    let new = |count, mine, users| Reaction { name: Remote::new(name), count, mine, users };
    react(list, &EmojiName::parse(name).unwrap(), (&UserId::new("UTWO"), false), true, new)
}

#[test]
fn a_frame_adding_a_name_past_the_most_reactions_is_ignored() {
    let mut list: Vec<Reaction> = (0..REACTIONS_MAX - 1).map(|i| reaction(&format!("r{i}"))).collect();
    assert!(add(&mut list, "last"), "the sixty-fourth name is added");
    assert_eq!(list.len(), REACTIONS_MAX);
    assert!(!add(&mut list, "one_more"), "a sixty-fifth is not");
    assert_eq!(list.len(), REACTIONS_MAX);
    assert!(list.iter().all(|r| r.name.unsanitized() != "one_more"));
    // A name already there still counts.
    assert!(add(&mut list, "r0"));
    assert_eq!(list[0].count, 2);
}
