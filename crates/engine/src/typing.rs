//! A field's Keystroke script while its text is typed: it sees each change before the text takes
//! it, and may refuse or rewrite it (Acrobat's `event.willCommit` false). The commit runs the
//! script again with the whole value, as any other change does.

use std::ops::Range;
use std::sync::Arc;

use crate::{DocId, Document, EditError, Session};
use pdfcraft_forms::Field;
use pdfcraft_js::{Event, FieldState, Outcome};

/// One change to the text being typed in a field. Positions are characters of `value`.
#[derive(Clone, Debug)]
pub struct Typing<'a> {
    /// The text before the change.
    pub value: &'a str,
    /// The part of it replaced.
    pub range: Range<usize>,
    /// The text going in, no longer than the field takes; empty when text is deleted.
    pub change: &'a str,
    /// All that was typed or pasted.
    pub full: &'a str,
}

/// What the script made of a [`Typing`].
#[derive(Clone, Debug)]
pub struct Typed {
    /// Whether the text takes the change (`event.rc`).
    pub accepted: bool,
    pub range: Range<usize>,
    pub change: String,
    pub effects: TypingEffects,
}

/// What else the script did, for [`Session::apply_typing`].
#[derive(Clone, Debug)]
pub struct TypingEffects {
    states: Arc<Vec<FieldState>>,
    outcome: Outcome,
}

fn utf16_at(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// The character `units` UTF-16 units into `text`, its end when past it.
fn char_at(text: &str, units: usize) -> usize {
    text.chars()
        .scan(0usize, |at, c| {
            *at = at.saturating_add(c.len_utf16());
            Some(*at)
        })
        .take_while(|end| *end <= units)
        .count()
}

impl Document {
    /// Run `field`'s Keystroke script for one change to its text. `None` when it has none of its
    /// own, or can't run it: the text then takes the change. A script that fails leaves the
    /// change as it is.
    pub fn typing(&self, field: &Field, t: &Typing<'_>, highlight: bool) -> Option<Typed> {
        let script = field.actions.scripts.keystroke.as_ref()?;
        if self.info.xfa.is_some() {
            return None;
        }
        let cos = &self.editor.as_ref()?.cos;
        let event = Event {
            target_id: Some(crate::js::field_object_id(field.obj)),
            change: t.change.into(),
            change_ex: Some(t.full.into()),
            will_commit: false,
            selection: (utf16_at(t.value, t.range.start), utf16_at(t.value, t.range.end)),
            field_full: t.change.len() < t.full.len(),
            ..Event::field("Keystroke", &field.name, t.value)
        };
        let (_, states, outcome) = crate::js::run_in_realm(self, cos, highlight, script, event, &[]).ok()?;
        let failed = outcome.error.is_some() || outcome.execution_refused;
        let (accepted, range, change) = if failed {
            (true, t.range.clone(), t.change.to_owned())
        } else {
            let start = char_at(t.value, outcome.selection.0);
            (outcome.rc, start..char_at(t.value, outcome.selection.1).max(start), outcome.change.clone())
        };
        Some(Typed { accepted, range, change, effects: TypingEffects { states, outcome } })
    }
}

impl Session {
    /// Apply what a Keystroke script did besides answering [`Document::typing`]: its changes to
    /// other fields are one undoable edit. Returns whether the document changed; what it showed
    /// or asked for is in [`Session::take_js_output`]. It runs unasked, so it may not print, open
    /// Save As or show a panel.
    pub fn apply_typing(&mut self, id: DocId, effects: TypingEffects) -> Result<bool, EditError> {
        let TypingEffects { states, outcome } = effects;
        let before = self.get(id).ok_or(EditError::NoDocument)?.generation;
        let discard = outcome.execution_refused && !outcome.realm_untouched;
        let applied = self.apply_script_outcome(id, &states, outcome, false, false);
        if discard || applied.is_err() {
            self.invalidate_javascript(id);
        }
        let outcome = applied?;
        let doc = self.doc_mut(id)?;
        doc.js_output.absorb(&outcome);
        Ok(doc.generation != before)
    }
}
