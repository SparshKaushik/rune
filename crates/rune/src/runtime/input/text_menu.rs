//! `App::on_text_menu`: a right-click, the Menu key or Shift+F10 on a text field without its own
//! `on_secondary_press` asks the app for the field's context menu, and `Tx::edit_text` runs the
//! menu's commands on the field.
use super::*;
use crate::spell::Misspelling;
use crate::text_menu::{TextCommand, TextMenu};

impl<S: 'static> Runtime<S> {
    /// Whether node `i` is a field the app's text menu answers for: an editable text field with
    /// no context menu of its own, while the app hears text menus.
    pub(super) fn text_menu_field(&self, i: usize) -> bool {
        let n = &self.nodes[i];
        self.on_text_menu.is_some() && n.handlers.on_secondary_press.is_none() && n.input.as_ref().is_some_and(|input| input.access.is_some())
    }

    /// Focuses field `i` and asks the app for its menu at window point `at`.
    pub(super) fn open_text_menu(&mut self, i: usize, at: (f32, f32), misspelling: Option<Misspelling>, tx: &mut Tx) -> bool {
        let (Some(f), Some(access)) = (self.on_text_menu, self.nodes[i].input.as_ref().and_then(|input| input.access.clone())) else { return false };
        let path = self.nodes[i].path.clone();
        if self.focused.as_deref() != Some(path.as_str()) {
            self.set_focus(Some(path.clone()), false);
        }
        log_event!(self, "text menu {path}");
        let menu = TextMenu::new(path, at, access(states!(self)), misspelling);
        app_call!(f, &mut self.state, &menu, tx);
        true
    }

    /// `Tx::edit_text`: focuses `field` (a path or key) and runs `command` on it.
    pub(super) fn run_text_command(&mut self, field: &str, command: TextCommand, tx: &mut Tx) -> bool {
        let found = self.nodes.iter().enumerate().position(|(i, n)| {
            (n.path == field || n.key.as_deref() == Some(field)) && n.input.as_ref().is_some_and(|input| input.access.is_some()) && !self.subtree_exiting(i)
        });
        let Some(i) = found.filter(|&i| self.allowed(i)) else { return false };
        let path = self.nodes[i].path.clone();
        if self.focused.as_deref() != Some(path.as_str()) {
            self.set_focus(Some(path), false);
        }
        let chord = |c| KeyEvent { key: crate::Key::Command(c), mods: crate::Mods { cmd: true, ..crate::Mods::default() } };
        match command {
            TextCommand::Cut => self.route_key(&chord('x'), false, tx),
            TextCommand::Copy => self.route_key(&chord('c'), false, tx),
            TextCommand::SelectAll => self.route_key(&chord('a'), false, tx),
            TextCommand::Paste => {
                tx.request_paste();
                true
            }
            TextCommand::Replace { range, word, with } => self.with_focused(|edit| {
                crate::text_menu::replace(edit, &range, &word, &with);
                EditOutcome::default()
            }, tx),
        }
    }
}
