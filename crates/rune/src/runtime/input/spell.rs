//! Spelling in text fields (`El::spellcheck`): the focused field's paragraphs are checked once
//! its text rests (`spell::IDLE`), misspelled words draw the platform's marker under them, and
//! a right-click on one selects it and hands it, with its suggestions, to the menu the press
//! opens (`Tx::misspelling`). Single-line fields mark only while focused, as Chromium's
//! `<input>` does.
use super::*;
use crate::spell::Misspelling;

/// Whether `input` checks its spelling: its own `El::spellcheck`, else `spell::set_default`.
/// Never a secure field.
pub(super) fn on(input: &InputSpec) -> bool {
    !input.edit.is_secure() && input.spellcheck.unwrap_or_else(crate::spell::default)
}

impl<S: 'static> Runtime<S> {
    /// Checks the focused field's unchecked paragraphs once its text has rested.
    pub(super) fn spell_tick(&mut self) {
        let Some(i) = self.focused_index().filter(|&i| self.nodes[i].input.as_deref().is_some_and(on)) else {
            self.spelling.blur();
            return;
        };
        let Some(input) = self.nodes[i].input.as_deref() else { return };
        let (text, sel) = (input.edit.text.as_str(), input.edit.range());
        self.spelling.observe(&self.nodes[i].path, text, sel, self.clock);
        if !self.spelling.pending(text) {
            return;
        }
        let due = self.spelling.due();
        if self.clock + 1e-6 < due {
            if self.spelling.schedule(due) {
                self.schedule_wakes([std::time::Duration::from_secs_f64(due - self.clock)]);
            }
            return;
        }
        let found = self.spelling.check(text, crate::spell::BUDGET);
        let more = self.spelling.pending(text);
        if found {
            self.dirty = true;
        }
        if more && self.spelling.schedule(self.clock) {
            self.schedule_wakes([std::time::Duration::ZERO]);
        }
    }

    /// A right-click at window point (x, y) on a marked word of a spellchecked field: focuses
    /// the field and selects the word, as Chromium does before its context menu, and returns
    /// it with the checker's suggestions.
    pub(super) fn misspelling_at(&mut self, x: f32, y: f32) -> Option<Misspelling> {
        let id = self.hits.iter().rev().find(|&&(id, r)| self.hit_contains(id, r, x, y))?.0;
        let mut i = *self.node_index.get(&id)?;
        while !self.nodes[i].input.as_deref().is_some_and(on) {
            i = self.nodes[i].parent?;
        }
        if self.subtree_exiting(i) || !self.allowed(i) {
            return None;
        }
        let n = &self.nodes[i];
        let (input, layout) = (n.input.as_deref()?, n.text_layout.clone()?);
        let [lx, ly] = self.to_local(i, x, y);
        let scroll = self.input_scroll.get(&n.path).copied().unwrap_or(0.0);
        let s = self.env.scale;
        let (px, py) = (lx - n.inset[0] + scroll, ly - n.inset[1]);
        let cursor = crate::text::cursor_from_point(&layout, px * s, (py * s).clamp(0.0, (layout.height() - 1e-3).max(0.0)));
        let at = input.edit.model_index(cursor.index());
        self.take_misspelling(i, at)
    }

    /// The Menu key's or Shift+F10's [`Self::misspelling_at`]: the marked word at focused field
    /// `i`'s caret, or the one its selection covers exactly. A wider selection is left alone.
    pub(super) fn misspelling_at_caret(&mut self, i: usize) -> Option<Misspelling> {
        let n = &self.nodes[i];
        let e = &n.input.as_deref().filter(|input| on(input))?.edit;
        let (a, b) = e.range();
        if a != b && self.spelling.at(&n.path, &e.text, (a, b), e.focus) != Some(a..b) {
            return None;
        }
        let at = e.focus;
        self.take_misspelling(i, at)
    }

    /// Field `i`'s marked word at byte `at`, which it focuses the field and selects.
    fn take_misspelling(&mut self, i: usize, at: usize) -> Option<Misspelling> {
        let n = &self.nodes[i];
        let input = n.input.as_deref()?;
        let access = input.access.clone()?;
        let e = &input.edit;
        let range = self.spelling.at(&n.path, &e.text, e.range(), at)?;
        let word = e.text[range.clone()].to_owned();
        let path = n.path.clone();
        let suggestions = crate::spell::suggestions(&word);
        self.set_focus(Some(path), false);
        let edit = access(states!(self));
        edit.break_history_group();
        edit.set_selection(range.start, range.end);
        Some(Misspelling { word, range, suggestions })
    }
}

/// Chromium's spelling marker under bytes `marks` of field `e`, laid out as `layout` from
/// `origin` (device px) at zoom `tk`: a red wave on Windows and Linux, red dots on macOS.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(marks: &[std::ops::Range<usize>], e: &crate::edit::TextEdit, layout: &Layout<Ink>, origin: [f32; 2], tk: f32, s: f32, o: f32, srgb: bool, clip: [f32; 4], fade: [f32; 4], out: &mut Vec<Instance>) {
    let z = s * tk;
    for m in marks {
        for (bb, line) in crate::text::range_boxes(layout, e.display_index(m.start), e.display_index(m.end), false) {
            let Some(line) = layout.get(line) else { continue };
            let (x0, x1) = (origin[0] + bb.x0 as f32 * tk, origin[0] + bb.x1 as f32 * tk);
            let bottom = origin[1] + bb.y1 as f32 * tk;
            let baseline = origin[1] + line.metrics().baseline * tk;
            marker(x0, x1, baseline, bottom, z, o, srgb, clip, fade, out);
        }
    }
}

/// Dots 2 px across every 4 px, whole ones only, in WebKit's red.
#[cfg(target_os = "macos")]
#[allow(clippy::too_many_arguments)]
fn marker(x0: f32, x1: f32, baseline: f32, bottom: f32, z: f32, o: f32, srgb: bool, clip: [f32; 4], fade: [f32; 4], out: &mut Vec<Instance>) {
    let red = Color { r: 1.0, g: 59.0 / 255.0, b: 48.0 / 255.0, a: 0.75 };
    let (d, period) = (2.0 * z, 4.0 * z);
    let y = (baseline + 1.5 * z).min(bottom - d);
    let count = ((x1 - x0 + period - d) / period).floor().max(0.0) as usize;
    for k in 0..count {
        out.push(rect_inst([x0 + k as f32 * period, y, d, d], premul(red, o, srgb), d * 0.5, clip, fade));
    }
}

/// A 1 px wave, 6 px long and about 3 px from crest to trough, in red.
#[cfg(not(target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
fn marker(x0: f32, x1: f32, baseline: f32, bottom: f32, z: f32, o: f32, srgb: bool, clip: [f32; 4], fade: [f32; 4], out: &mut Vec<Instance>) {
    let red = Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
    let (wavelength, amplitude) = (6.0 * z, 1.45 * z);
    let y = (baseline + 3.0 * z).min(bottom - amplitude - 0.5 * z);
    let steps = ((x1 - x0) / (wavelength / 8.0)).ceil().max(1.0) as usize;
    let points: Vec<[f32; 2]> = (0..=steps)
        .map(|k| {
            let x = x0 + (x1 - x0) * k as f32 / steps as f32;
            [x, y - amplitude * (std::f32::consts::TAU * (x - x0) / wavelength).sin()]
        })
        .collect();
    push_shape(out, &Shape::new().stroke(points, z, red), [0.0, 0.0], [1.0, 1.0], 1.0, o, srgb, clip, fade);
}
