use super::*;
use crate::{Key, KeyEvent, Mods};

#[test]
fn the_menu_key_opens_nothing_for_a_focused_link_whose_subtree_is_inert() {
    #[derive(Default)]
    struct State { menus: Vec<String> }
    fn view(_: &State, _: &mut Cx<State>) -> El {
        col().key("row").size(300.0, 100.0)
            .on_secondary_press(|s: &mut State, _, _| s.menus.push("row".into()))
            .child(crate::rich("see the docs", Vec::new()).key("para").w(200.0)
                .link(crate::Link::new(8..12, "docs"))
                .on_link_secondary(|s: &mut State, id, _, _| s.menus.push(id.into())))
    }
    let mut rt = Runtime::new(State::default(), view, (300.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.focused_key().as_deref(), Some("docs"));
    // Focus normally drops at the commit that makes it inert; the key must not depend on that.
    for n in &mut rt.nodes { n.inert = true; }
    for (key, shift) in [(Key::ContextMenu, false), (Key::Function(10), true)] {
        rt.key(KeyEvent { key, mods: Mods { shift, ..Mods::default() } });
        rt.frame(0.0);
    }
    assert!(rt.state.menus.is_empty(), "{:?}", rt.state.menus);
}

struct Notes { edit: crate::TextEdit, menus: Vec<crate::text_menu::TextMenu> }
fn notes(s: &Notes, _: &mut Cx<Notes>) -> El {
    crate::text_input(&s.edit, crate::TextStyle::new(14.0, 400.0)).key("field").size(200.0, 30.0).spellcheck(true)
        .on_edit(|s: &mut Notes| &mut s.edit)
}
fn notes_runtime(text: &str) -> Runtime<Notes> {
    let mut rt = Runtime::new(Notes { edit: crate::TextEdit::new(text), menus: Vec::new() }, notes, (200.0, 30.0), Env::new(true, 1.0));
    rt.on_text_menu = Some(|s, menu, _| s.menus.push(menu.clone()));
    rt.frame(0.0);
    rt
}

#[test]
fn a_bare_field_asks_the_app_for_its_text_menu_with_the_misspelling_under_the_click_or_caret() {
    let mut rt = notes_runtime("teh word");
    rt.spelling.store("teh word", Box::new([0..3]));
    rt.secondary_down(4.0, 15.0);
    rt.secondary_up(4.0, 15.0);
    rt.frame(0.1);
    assert_eq!(rt.focused_key().as_deref(), Some("field"));
    let [menu] = &std::mem::take(&mut rt.state.menus)[..] else { panic!("{:?}", rt.state.menus) };
    let m = menu.misspelling.as_ref().expect("the click landed on teh");
    assert_eq!((m.word.as_str(), m.range.clone()), ("teh", 0..3));
    assert_eq!(rt.state.edit.range(), (0, 3), "the word is selected, as Chromium does");
    assert!(menu.can_cut && menu.can_copy && menu.can_paste && menu.can_select_all);

    // The Menu key on the selected word offers it again; Shift+F10 at the end of the text doesn't.
    rt.key(KeyEvent { key: Key::ContextMenu, mods: Mods::default() });
    rt.frame(0.2);
    rt.key(KeyEvent { key: Key::End, mods: Mods::default() });
    rt.frame(0.3);
    rt.key(KeyEvent { key: Key::Function(10), mods: Mods { shift: true, ..Mods::default() } });
    rt.frame(0.4);
    let words: Vec<_> = rt.state.menus.iter().map(|m| m.misspelling.as_ref().map(|m| m.word.clone())).collect();
    assert_eq!(words, [Some("teh".to_owned()), None]);
    assert!(!rt.state.menus[1].can_cut && !rt.state.menus[1].can_copy, "nothing is selected at the caret");
}

#[test]
fn edit_text_runs_on_the_field_after_the_menu_that_asked_closes() {
    let mut rt = notes_runtime("teh word");
    let replace = crate::text_menu::TextCommand::Replace { range: 0..3, word: "teh".into(), with: "the".into() };
    rt.update(|_, tx| tx.edit_text("field", replace));
    assert_eq!(rt.state.edit.text, "teh word", "not inside the handler that asked");
    rt.frame(0.1);
    assert_eq!(rt.state.edit.text, "the word");
    assert_eq!(rt.focused_key().as_deref(), Some("field"));
    rt.update(|_, tx| {
        tx.edit_text("field", crate::text_menu::TextCommand::SelectAll);
        tx.edit_text("field", crate::text_menu::TextCommand::Cut);
    });
    rt.frame(0.2);
    assert_eq!(rt.state.edit.text, "");
    assert_eq!(rt.copy_request.as_deref(), Some("the word"));
}
