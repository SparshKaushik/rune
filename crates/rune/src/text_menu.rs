//! Electron's `context-menu` for editable text: what a right-click, the Menu key or Shift+F10 on
//! a text field hands [`App::on_text_menu`](crate::App::on_text_menu), and the commands the
//! menu's items send back with [`Tx::edit_text`](crate::Tx::edit_text). Drawing the menu is the
//! app's: a field with its own `on_secondary_press` keeps that instead.

use std::ops::Range;

use crate::spell::Misspelling;

/// A text field's context menu, as Electron's `params` describe an editable target.
#[derive(Clone, Debug, PartialEq)]
pub struct TextMenu {
    /// The field's path, for [`Tx::edit_text`](crate::Tx::edit_text).
    pub field: String,
    /// Where the menu opens, in window points.
    pub at: (f32, f32),
    /// Electron's `editFlags`: Cut and Copy need a selection, and a secure field takes only Paste.
    pub can_cut: bool,
    pub can_copy: bool,
    pub can_paste: bool,
    pub can_select_all: bool,
    /// The misspelled word the press landed on, or the caret is in for a key, which it selected:
    /// Electron's `misspelledWord` and `dictionarySuggestions`.
    pub misspelling: Option<Misspelling>,
}

impl TextMenu {
    pub(crate) fn new(field: String, at: (f32, f32), edit: &crate::TextEdit, misspelling: Option<Misspelling>) -> Self {
        let secure = edit.is_secure();
        let selected = !secure && !edit.selected().is_empty();
        Self { field, at, can_cut: selected, can_copy: selected, can_paste: true, can_select_all: !secure, misspelling }
    }
}

/// What a text menu's item does to its field: Electron's edit roles and `replaceMisspelling`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// `word` at `range` becomes `with`, in one undo step, if the field still holds it there.
    Replace { range: Range<usize>, word: String, with: String },
}

/// [`TextCommand::Replace`] on `edit`.
pub(crate) fn replace(edit: &mut crate::TextEdit, range: &Range<usize>, word: &str, with: &str) {
    if edit.text.get(range.clone()) == Some(word) {
        edit.break_history_group();
        edit.set_selection(range.start, range.end);
        edit.insert(with);
        edit.break_history_group();
    }
}

#[cfg(test)]
mod tests;
