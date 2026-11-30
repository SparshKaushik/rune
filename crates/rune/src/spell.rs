//! Spelling, as Chromium checks an editable field: the words of its text, each read by the
//! platform's checker (NSSpellChecker on macOS, ISpellChecker on Windows, a Hunspell dictionary
//! elsewhere), and replacements for one the user right-clicks. A field opts in with
//! [`El::spellcheck`](crate::El::spellcheck), or every field does after [`set_default`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
mod hunspell;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "windows")]
mod win;

static DEFAULT: AtomicBool = AtomicBool::new(false);

/// Electron's `webPreferences.spellcheck`: text fields that don't set
/// [`El::spellcheck`](crate::El::spellcheck) check their spelling. Off by default.
pub fn set_default(on: bool) {
    DEFAULT.store(on, Ordering::Relaxed);
}

pub(crate) fn default() -> bool {
    DEFAULT.load(Ordering::Relaxed)
}

/// A platform spell checker, used on the thread that made it.
trait Backend {
    /// Whether `word` (one word) is spelled right.
    fn correct(&mut self, word: &str) -> bool;
    /// Replacements for a misspelled `word`, best first.
    fn suggest(&mut self, word: &str) -> Vec<String>;
}

#[cfg(target_os = "macos")]
fn system() -> Option<Box<dyn Backend>> {
    mac::checker()
}

#[cfg(target_os = "windows")]
fn system() -> Option<Box<dyn Backend>> {
    win::checker()
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
fn system() -> Option<Box<dyn Backend>> {
    hunspell::checker()
}

#[cfg(not(any(target_os = "macos", target_os = "windows", all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))))]
fn system() -> Option<Box<dyn Backend>> {
    None
}

thread_local! {
    /// Made on first use: a Hunspell dictionary takes a moment to load.
    static CHECKER: RefCell<Option<Option<Box<dyn Backend>>>> = const { RefCell::new(None) };
}

fn with_checker<R>(f: impl FnOnce(&mut dyn Backend) -> R) -> Option<R> {
    CHECKER.with(|c| match c.borrow_mut().get_or_insert_with(system) {
        Some(b) => Some(f(b.as_mut())),
        None => None,
    })
}

/// The misspelled words of `text`, as byte ranges, by the system's checker. None where the
/// platform has no checker.
pub fn misspelled(text: &str) -> Vec<Range<usize>> {
    with_checker(|c| words(text).filter(|w| !c.correct(&text[w.clone()])).collect()).unwrap_or_default()
}

/// The system checker's replacements for a misspelled `word`, best first.
pub fn suggestions(word: &str) -> Vec<String> {
    with_checker(|c| c.suggest(word)).unwrap_or_default()
}

/// The misspelled word a right-click on a spellchecked field selected, for the menu it opens
/// ([`Tx::misspelling`](crate::Tx::misspelling)): Electron's `misspelledWord` and
/// `dictionarySuggestions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    pub word: String,
    /// The word's bytes in the field's text.
    pub range: Range<usize>,
    /// Replacements, best first.
    pub suggestions: Vec<String>,
}

/// The words a checker reads in `text`, as byte ranges: Unicode words with a letter, leaving
/// out ones with digits or dots (versions, file names, abbreviations) and any in a token that
/// reads as code, a path or an address.
pub(crate) fn words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    use unicode_segmentation::UnicodeSegmentation;
    text.split_word_bound_indices().filter_map(move |(at, w)| {
        let range = at..at + w.len();
        let word = w.chars().any(char::is_alphabetic) && !w.chars().any(|c| c.is_ascii_digit() || c == '.');
        (word && !in_code(text, &range)).then_some(range)
    })
}

/// Whether the whitespace-separated token around `range` holds `_`, `/`, `\`, `@` or a backtick.
fn in_code(text: &str, range: &Range<usize>) -> bool {
    let start = text[..range.start].char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[range.end..].find(char::is_whitespace).map_or(text.len(), |i| range.end + i);
    text[start..end].contains(|c: char| matches!(c, '_' | '/' | '\\' | '@' | '`'))
}

/// A check waits this long after the field's last change: Chromium's idle request timeout for
/// the words around an edit.
pub(crate) const IDLE: f64 = 0.2;
/// Checking stops after this long in one frame and goes on in the next.
pub(crate) const BUDGET: std::time::Duration = std::time::Duration::from_millis(8);
const MAX_PARAGRAPHS: usize = 4096;
const MAX_BYTES: usize = 4 << 20;

/// The runtime's spelling state: each checked paragraph's misspelled words, by its text, and
/// the focused field as last seen.
#[derive(Default)]
pub(crate) struct Spelling {
    checked: HashMap<Box<str>, Box<[Range<u32>]>>,
    bytes: usize,
    focus: Option<Focus>,
}

struct Focus {
    path: String,
    text: String,
    sel: (usize, usize),
    /// When its text last changed, on the runtime clock.
    edited: f64,
    /// Its last change typed at a caret it hasn't left: Chromium leaves that word unmarked.
    typing: bool,
    /// Marks from before its last change, moved past it, for paragraphs not checked since.
    carried: Vec<Range<usize>>,
    scheduled: Option<f64>,
}

impl Spelling {
    /// Notes the focused field's text and selection.
    pub(crate) fn observe(&mut self, path: &str, text: &str, sel: (usize, usize), now: f64) {
        if !matches!(&self.focus, Some(f) if f.path == path) {
            self.focus = Some(Focus { path: path.to_owned(), text: text.to_owned(), sel, edited: f64::NEG_INFINITY, typing: false, carried: Vec::new(), scheduled: None });
            return;
        }
        let Some(f) = self.focus.as_mut() else { return };
        if f.text != text {
            let before = merged(&self.checked, &f.text, &f.carried);
            f.carried = shift(&before, &f.text, text);
            f.text = text.to_owned();
            f.edited = now;
            f.typing = sel.0 == sel.1;
        } else if f.sel != sel {
            f.typing = false;
        }
        f.sel = sel;
    }

    pub(crate) fn blur(&mut self) {
        self.focus = None;
    }

    /// When the focused field's text has rested long enough to check.
    pub(crate) fn due(&self) -> f64 {
        self.focus.as_ref().map_or(f64::NEG_INFINITY, |f| f.edited + IDLE)
    }

    /// Whether a wake at `due` is new, remembering it.
    pub(crate) fn schedule(&mut self, due: f64) -> bool {
        self.focus.as_mut().is_some_and(|f| f.scheduled.replace(due) != Some(due))
    }

    /// Whether a paragraph of `text` is unchecked.
    pub(crate) fn pending(&self, text: &str) -> bool {
        text.split('\n').any(|p| !p.is_empty() && !self.checked.contains_key(p))
    }

    /// Checks `text`'s unchecked paragraphs, at least one and then until `budget` runs out.
    /// True when one held a misspelling, so the field's marks changed.
    pub(crate) fn check(&mut self, text: &str, budget: std::time::Duration) -> bool {
        with_checker(|c| {
            let start = crate::time::Instant::now();
            let (mut checked, mut found) = (false, false);
            for p in text.split('\n') {
                if p.is_empty() || self.checked.contains_key(p) {
                    continue;
                }
                if checked && start.elapsed() > budget {
                    break;
                }
                let bad: Box<[Range<u32>]> = words(p).filter(|w| !c.correct(&p[w.clone()])).map(|w| w.start as u32..w.end as u32).collect();
                found |= !bad.is_empty();
                self.store(p, bad);
                checked = true;
            }
            found
        })
        .unwrap_or(false)
    }

    pub(crate) fn store(&mut self, paragraph: &str, bad: Box<[Range<u32>]>) {
        if self.checked.len() >= MAX_PARAGRAPHS || self.bytes + paragraph.len() > MAX_BYTES {
            self.checked.clear();
            self.bytes = 0;
        }
        self.bytes += paragraph.len();
        self.checked.insert(paragraph.into(), bad);
    }

    /// The misspelled words field `path` marks in `text` with selection `sel`.
    pub(crate) fn drawn(&self, path: &str, text: &str, sel: (usize, usize)) -> Vec<Range<usize>> {
        let focus = self.focus.as_ref().filter(|f| f.path == path && f.text == text);
        let mut marks = merged(&self.checked, text, focus.map_or(&[][..], |f| &f.carried[..]));
        if focus.is_some_and(|f| f.typing && f.sel == sel && sel.0 == sel.1) {
            marks.retain(|m| !(m.start <= sel.0 && sel.0 <= m.end));
        }
        marks
    }

    /// The marked word at byte `at` of field `path`'s `text`.
    pub(crate) fn at(&self, path: &str, text: &str, sel: (usize, usize), at: usize) -> Option<Range<usize>> {
        self.drawn(path, text, sel).into_iter().find(|m| m.start <= at && at <= m.end)
    }
}

/// `text`'s marks: each checked paragraph's own, else the `carried` ones inside it.
fn merged(checked: &HashMap<Box<str>, Box<[Range<u32>]>>, text: &str, carried: &[Range<usize>]) -> Vec<Range<usize>> {
    let (mut marks, mut at) = (Vec::new(), 0);
    for p in text.split('\n') {
        match checked.get(p) {
            Some(bad) => marks.extend(bad.iter().map(|r| at + r.start as usize..at + r.end as usize)),
            None => marks.extend(carried.iter().filter(|m| at <= m.start && m.end <= at + p.len()).cloned()),
        }
        at += p.len() + 1;
    }
    marks
}

/// `marks` of `old` moved to where they sit in `new`; a mark the edit touched goes.
fn shift(marks: &[Range<usize>], old: &str, new: &str) -> Vec<Range<usize>> {
    let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    let old_end = old.len() - suffix;
    let moved = |i: usize| i + new.len() - old.len();
    marks.iter().filter_map(|m| {
        if m.end < prefix {
            Some(m.clone())
        } else if m.start > old_end {
            Some(moved(m.start)..moved(m.end))
        } else {
            None
        }
    }).collect()
}

#[cfg(test)]
mod tests;
