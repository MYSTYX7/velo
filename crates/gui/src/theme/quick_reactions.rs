//! The emoji offered first when reacting: WhatsApp's six, or the reader's own.

/// What WhatsApp offers, and what this offers until somebody chooses.
pub const USUAL: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

/// The most the row holds. It stands above the message menu, which is this
/// wide and no wider.
pub const MOST: usize = USUAL.len();

/// The row a saved list stands for. What this version cannot draw is
/// reported and left out, an emoji written twice counts once, and a list with
/// nothing usable in it is the usual six.
pub fn resolve(saved: Option<&[String]>, problems: &mut Vec<String>) -> Vec<&'static str> {
    let mut row: Vec<&'static str> = Vec::new();
    for text in saved.unwrap_or_default() {
        match crate::components::emoji_grid::known(text) {
            Some(emoji) if row.contains(&emoji) => {}
            Some(emoji) if row.len() < MOST => row.push(emoji),
            Some(_) => {}
            None => problems.push(format!("quick_reactions: {text:?} is not a known emoji")),
        }
    }
    if row.is_empty() { USUAL.to_vec() } else { row }
}

/// Put `emoji` at `slot`, or at the end where there is no such slot. One that
/// is in the row already trades places instead of standing there twice.
pub fn put(row: &mut Vec<&'static str>, slot: usize, emoji: &'static str) {
    let there = row.iter().position(|held| *held == emoji);
    match (slot < row.len(), there) {
        (true, Some(there)) => row.swap(slot, there),
        (true, None) => row[slot] = emoji,
        (false, None) if row.len() < MOST => row.push(emoji),
        (false, _) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(emoji: &[&str]) -> Vec<String> {
        emoji.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn nothing_saved_and_nothing_usable_are_the_usual_six() {
        let mut problems = Vec::new();
        assert_eq!(resolve(None, &mut problems), USUAL);
        assert_eq!(resolve(Some(&[]), &mut problems), USUAL);
        assert!(problems.is_empty());
        assert_eq!(resolve(Some(&saved(&["thumbs", ""])), &mut problems), USUAL);
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn a_saved_row_keeps_its_order_and_loses_what_is_unknown_double_or_too_much() {
        let mut problems = Vec::new();
        let row = resolve(Some(&saved(&["🔥", "nope", "🎉", "🔥"])), &mut problems);
        assert_eq!(row, ["🔥", "🎉"]);
        assert_eq!(problems.len(), 1);
        let many = saved(&["🔥", "🎉", "👍", "😂", "😮", "😢", "🙏"]);
        assert_eq!(resolve(Some(&many), &mut problems).len(), MOST);
    }

    #[test]
    fn an_emoji_is_replaced_traded_or_added_but_never_doubled() {
        let mut row = USUAL.to_vec();
        put(&mut row, 0, "🔥");
        assert_eq!(row[0], "🔥");
        put(&mut row, 0, "🙏");
        assert_eq!((row[0], row[5]), ("🙏", "🔥"));
        put(&mut row, MOST, "🎉");
        assert_eq!(row.len(), MOST, "a full row takes no more");
        row.truncate(2);
        put(&mut row, 2, "🎉");
        assert_eq!(row[2], "🎉");
        put(&mut row, 3, "🎉");
        assert_eq!(row.len(), 3);
    }
}
