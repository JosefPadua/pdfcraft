//! What PdfCraft's dialogs share, so they look like one product: captions stand at one edge and fields at another through
//! the whole dialog, and a group of fields has the same heading everywhere. The margin and the order of the buttons are
//! the framework's: a dialog that sets its own stands out from the others.

use craft::ui::contract::{CaptionAlign, CaptionColumn, Props as _, Show as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::form::FieldGroup;
use craft::ui::patterns::form_dialogs::{FormLook, Param, ParamKind};
use craft::ui::runtime::env::{AppValues, Label};
use craft::ui::sections::{HeaderStrength, TitleRow};
use craft::ui::style::TypeRole;
use egui::{Response, Ui};

/// Sets the look for the dialogs, over the app's own values.
pub(crate) fn set(values: &mut AppValues) {
    values.set(CaptionColumn::SHARED).set(CaptionAlign::Start).set(FormLook::Plain);
}

/// The rows of a dialog built by hand, named `name` for assistive technology: every caption in them, those of a
/// `FieldGroup::joined` included, shares one column. A parameter dialog does this by itself.
pub(crate) fn rows(ui: &mut Ui, name: impl Into<Label>, body: impl FnMut(&mut Ui)) {
    let mut body = body;
    FieldGroup::new(name).show(ui, |ui, _| body(ui));
}

/// A check box row of a parameter dialog, under the fields of the rows that have a caption. A dialog built by hand
/// ([`rows`]) stands its check boxes there by itself.
pub(crate) fn check(key: impl Into<String>, label: impl Into<Label>, on: bool) -> Param {
    Param::new(key, label, ParamKind::bool(on)).check_caption("")
}

/// The heading over a group of rows, as strong as the print dialog's.
pub(crate) fn heading(ui: &mut Ui, title: impl Into<Label>) {
    TitleRow::new(title).strength(HeaderStrength::Section).show(ui);
}

/// A [`heading`] and the rows under it, whose captions join the column of the [`rows`] around. The heading names them, so
/// the group itself has no name: a screen reader would say it twice.
pub(crate) fn group(ui: &mut Ui, title: &'static str, body: impl FnMut(&mut Ui)) {
    let mut body = body;
    heading(ui, title);
    FieldGroup::new("").id_salt(title).joined(true).show(ui, |ui, _| body(ui));
}

/// A line that explains the rows above it, as a parameter dialog shows its notes.
pub(crate) fn note(ui: &mut Ui, text: impl Into<Label>) -> Response {
    Text::new(text).role(TypeRole::Caption).shade(Shade::Muted).show(ui)
}

/// A [`note`] row of a parameter dialog, under the fields as the [`check`] or field it explains.
pub(crate) fn note_row(key: impl Into<String>, text: &'static str) -> Param {
    Param::custom(key, "", move |ui, _, _| note(ui, text)).hide_caption()
}
