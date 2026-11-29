use super::*;

fn spans<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
    ranges.iter().map(|r| &text[r.clone()]).collect()
}

#[test]
fn words_skip_numbers_dots_and_code() {
    let text = "Teh cat's v2 e.g. foo.rs my_var src/lib.rs @someone `code` naïve well-known";
    assert_eq!(spans(text, &words(text).collect::<Vec<_>>()), ["Teh", "cat's", "naïve", "well", "known"]);
}

#[test]
fn carried_marks_follow_an_edit_and_the_touched_one_goes() {
    let old = "helo wrld and teh end";
    let marks = [0..4, 5..9, 14..17];
    assert_eq!(shift(&marks, old, "helo wrld, and teh end"), [0..4, 15..18], "a comma after wrld touches it");
    assert_eq!(shift(&marks, old, "Oh helo wrld and teh end"), [8..12, 17..20]);
    assert_eq!(shift(&marks, old, "helo and teh end"), [0..4, 9..12], "wrld deleted");
}

fn checked(spelling: &mut Spelling, paragraph: &str, bad: &[Range<u32>]) {
    spelling.store(paragraph, bad.into());
}

#[test]
fn marks_come_from_checked_paragraphs_else_carried_ones() {
    let mut s = Spelling::default();
    checked(&mut s, "teh cat", &[0..3]);
    checked(&mut s, "a dgo", &[2..5]);
    assert_eq!(s.drawn("f", "teh cat\na dgo", (0, 0)), [0..3, 10..13]);
    assert!(!s.pending("teh cat\na dgo\n"), "an empty paragraph needs no check");
    // Typing in the second paragraph keeps the first one's marks and carries the second's.
    s.observe("f", "teh cat\na dgo", (13, 13), 0.0);
    s.observe("f", "teh cat\nso a dgo", (11, 11), 1.0);
    assert!(s.pending("teh cat\nso a dgo"));
    assert_eq!(s.drawn("f", "teh cat\nso a dgo", (11, 11)), [0..3, 13..16]);
    assert_eq!(s.due(), 1.0 + IDLE);
}

#[test]
fn the_word_being_typed_stays_unmarked_until_the_caret_leaves_it() {
    let mut s = Spelling::default();
    checked(&mut s, "a wrd", &[2..5]);
    checked(&mut s, "a wrd ", &[2..5]);
    s.observe("f", "a wr", (4, 4), 0.0);
    s.observe("f", "a wrd", (5, 5), 0.1);
    assert_eq!(s.drawn("f", "a wrd", (5, 5)), Vec::<Range<usize>>::new(), "the caret ends the typed word");
    assert_eq!(s.at("f", "a wrd", (5, 5), 3), None);
    assert_eq!(s.drawn("other", "a wrd", (5, 5)), [2..5], "another field");
    s.observe("f", "a wrd ", (6, 6), 0.2);
    assert_eq!(s.drawn("f", "a wrd ", (6, 6)), [2..5], "a space ends the word");
    s.observe("f", "a wrd", (5, 5), 0.3);
    s.observe("f", "a wrd", (1, 1), 0.4);
    assert_eq!(s.drawn("f", "a wrd", (1, 1)), [2..5], "the caret left");
    assert_eq!(s.at("f", "a wrd", (1, 1), 5), Some(2..5));
}

#[test]
fn a_rest_is_scheduled_once() {
    let mut s = Spelling::default();
    s.observe("f", "a", (1, 1), 0.0);
    s.observe("f", "ab", (2, 2), 1.0);
    assert!(s.schedule(s.due()));
    assert!(!s.schedule(s.due()));
}

/// The platform's own checker, where CI has one: Hunspell on Linux, NSSpellChecker on macOS,
/// ISpellChecker on Windows.
#[test]
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn the_system_checker_finds_and_fixes_a_misspelling() {
    let text = "I saw teh cat yesterday";
    assert_eq!(spans(text, &misspelled(text)), ["teh"]);
    let fixes = suggestions("teh");
    assert!(fixes.iter().any(|s| s == "the"), "{fixes:?}");
    let mut s = Spelling::default();
    assert!(s.check("one paragrph\nanother fine one", BUDGET));
    assert_eq!(s.drawn("f", "one paragrph\nanother fine one", (0, 0)), [4..12]);
}
