use super::*;
use crate::TextEdit;

fn flags(edit: &TextEdit) -> [bool; 4] {
    let m = TextMenu::new("f".into(), (0.0, 0.0), edit, None);
    [m.can_cut, m.can_copy, m.can_paste, m.can_select_all]
}

#[test]
fn edit_flags_follow_electron() {
    let mut field = TextEdit::new("hello world");
    assert_eq!(flags(&field), [false, false, true, true], "a caret cuts and copies nothing");
    field.set_selection(0, 5);
    assert_eq!(flags(&field), [true, true, true, true]);
    let mut secret = TextEdit::new("hunter2").secure();
    secret.set_selection(0, 7);
    assert_eq!(flags(&secret), [false, false, true, false], "a password only takes Paste");
}

#[test]
fn a_replacement_is_one_undo_step_and_skips_a_changed_field() {
    let mut field = TextEdit::new("fix teh test");
    replace(&mut field, &(4..7), "teh", "the");
    assert_eq!(field.text, "fix the test");
    field.undo();
    assert_eq!(field.text, "fix teh test");
    let mut moved = TextEdit::new("fix it now");
    replace(&mut moved, &(4..7), "teh", "the");
    assert_eq!(moved.text, "fix it now");
}
