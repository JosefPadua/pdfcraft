//! The sheet preview of the Print dialog: the laid-out sheet as `PrintSheet` rows, its pager and the page pictures it
//! asks `Thumbnails<PrintPage>` for.

use std::collections::HashMap;

use craft::print::ui::{PrintSheet, SheetPage};
use craft_ui::patterns::form_dialogs::{PagerUnit, PanePager};
use craft_ui::primitives::{Priority, TextureState, ThumbRequest, ThumbSource, Thumbnails};
use craft_ui::runtime::env::Label;
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use pdfcraft_engine::DocId;
use pdfcraft_engine::print::{self, Sheet};

use super::draft::{Handling, PaperCount, PrintDraft};
use super::preview_rasters;
use crate::canvas::pictures::PrintPage;

fn lbl(text: impl AsRef<str>) -> Label {
    Label::from(text.as_ref().to_owned())
}

/// What the layout of this pass says, for [`build`].
#[derive(Clone, Copy)]
pub(super) struct SheetInput<'a> {
    /// The document being printed; its pictures are keyed by it.
    pub doc: DocId,
    /// The draft; `d.sheet` is already clamped to `sheets`.
    pub d: &'a PrintDraft,
    /// The document's page sizes.
    pub sizes: &'a [(f64, f64)],
    /// The document's page labels.
    pub labels: &'a [String],
    /// What the draft says to print, or why it can't.
    pub settings: &'a Result<print::Settings, String>,
    /// The laid-out sheets.
    pub sheets: &'a [Sheet],
    /// Creep within its field's range was still too much for the booklet.
    pub too_much_creep: bool,
    /// The spooler listed no printer at all.
    pub no_printers: bool,
    /// The page box the preview drew last pass, in physical pixels; `None` before it is drawn.
    pub paper_px: Option<[u32; 2]>,
}

/// The preview for the sheet `d.sheet` of `sheets`, and the pager under it.
///
/// `settings` is what the draft says to print; its error, or the creep being too much, replaces the sheet with a
/// message. What to know about the job stands under it either way. Pages on the shown sheet are asked for first, the neighbours' after.
pub(super) fn build(
    input: SheetInput<'_>,
    thumbs: &Thumbnails<PrintPage>,
    source: &dyn ThumbSource<PrintPage>,
    ctx: &egui::Context,
) -> (PrintSheet, Option<PanePager>) {
    let SheetInput { d, settings, sheets, too_much_creep, .. } = input;
    let count = sheets.len();
    let pager =
        PanePager { shown: d.sheet + 1, count, shown_label: None, back: d.sheet > 0, next: d.sheet + 1 < count, unit: PagerUnit::Sheet, keys: None };
    let paper = vec2(d.paper_size().0 as f32, d.paper_size().1 as f32);
    let mut sheet = match (settings, sheets.get(d.sheet)) {
        (Err(e), _) => PrintSheet::message(paper, lbl(tl!(e.as_str())), Label::default()),
        (Ok(_), None) if too_much_creep => PrintSheet::message(
            paper,
            lbl(tl!("The creep moves the innermost sheet's pages too far for this many pages. Reduce Creep.")),
            Label::default(),
        ),
        (Ok(_), None) => PrintSheet::message(paper, lbl(tl!("No sheets")), Label::default()),
        (Ok(_), Some(shown)) => shown_sheet(input, shown, thumbs, source, ctx),
    };
    sheet.notes.splice(0..0, job_notes(input));
    sheet.warnings = job_warnings(input);
    (sheet, Some(pager))
}

/// The quiet line under the pager: the scale of a page printed one to a sheet, the pages on a sheet that holds several,
/// and the paper the whole job takes (the pager counts printed sides).
fn readout(d: &PrintDraft, shown: &Sheet, sides: usize) -> String {
    let mut parts = Vec::new();
    if let Some(scale) = page_scale(d, shown) {
        parts.push(crate::i18n::fmt(tl!("PDF scale: {scale}%"), &[("scale", &format!("{scale:.2}"))]));
    }
    if d.handling == Handling::Multiple {
        let mut pages: Vec<usize> = shown.placed.iter().map(|p| p.page).collect();
        pages.sort_unstable();
        pages.dedup();
        if !pages.is_empty() {
            parts.push(crate::marks_ui::pages_phrase(&pages, tl!("Page {pages}"), tl!("Pages {pages}")));
        }
    }
    let lang = crate::i18n::current();
    match d.sheets_of_paper(sides) {
        Some(PaperCount::Exactly(n)) => parts.push(crate::i18n::trn(lang, n, "{n} sheet of paper", "{n} sheets of paper")),
        Some(PaperCount::AtMost(n)) => parts.push(crate::i18n::trn(lang, n, "At most {n} sheet of paper", "At most {n} sheets of paper")),
        None => {}
    }
    parts.join(" · ")
}

/// The scale of the page in percent, where one page goes on each sheet.
fn page_scale(d: &PrintDraft, shown: &Sheet) -> Option<f64> {
    let placed = shown.placed.first().filter(|_| d.handling == Handling::Size)?;
    Some(placed.matrix.0[0].hypot(placed.matrix.0[1]) * 100.0)
}

/// What is wrong with the printers, whichever sheet is shown.
fn job_warnings(input: SheetInput<'_>) -> Vec<Label> {
    let SheetInput { d, no_printers, .. } = input;
    let mut notes = Vec::new();
    // The spooler answered with no printer at all (#160): say so, rather than leaving Save as PDF looking like the only
    // thing PdfCraft can do.
    if no_printers {
        notes.push(lbl(tl!("No printers were found. Check that the printer is installed and the print spooler is running, then open Print again.")));
    }
    if let Some(e) = d.driver_settings_error.as_ref().or(d.driver_error.as_ref()) {
        notes.push(lbl(crate::i18n::fmt(tl!("Couldn't open the printer's preferences: {e}"), &[("e", e)])));
    }
    notes
}

/// What to know about the job whichever sheet is shown.
fn job_notes(input: SheetInput<'_>) -> Vec<Label> {
    let SheetInput { d, sizes, .. } = input;
    let mut notes = Vec::new();
    // Windows says which drivers can't print two-sided as they're asked; they keep their own setting.
    if d.printer_two_sided() == Some(false) {
        notes.push(lbl(tl!(
            "This printer's driver doesn't take two-sided settings from other programs, so its own setting applies. Change it in Properties…"
        )));
    }
    if d.cut_and_stack() {
        notes.push(lbl(tl!("Print single-sided. Keep the sheets in order, cut at the marks, then stack the piles left to right, top to bottom.")));
    }
    // The Paper list says the paper's size already.
    let (across, down) = d.paper_size();
    let same = |(w, h): (f64, f64)| ((w - across).abs() < 1.0 && (h - down).abs() < 1.0) || ((w - down).abs() < 1.0 && (h - across).abs() < 1.0);
    if let Some(&(width, height)) = sizes.get(d.current_page).filter(|size| !same(**size)) {
        notes.push(lbl(crate::i18n::fmt(tl!("PDF page: {size}"), &[("size", &d.units.size(width, height))])));
    }
    notes
}

fn shown_sheet(
    input: SheetInput<'_>,
    shown: &Sheet,
    thumbs: &Thumbnails<PrintPage>,
    source: &dyn ThumbSource<PrintPage>,
    ctx: &egui::Context,
) -> PrintSheet {
    let SheetInput { doc, d, sizes, labels, sheets, paper_px, .. } = input;
    let ppp = ctx.pixels_per_point();
    let on_sheet: Vec<usize> = shown.placed.iter().map(|p| p.page).collect();
    // The preview drew its page box in physical pixels; the rasters are sized from it in points.
    let pane = paper_px.map(|[w, h]| vec2(w as f32 / ppp, h as f32 / ppp));
    let rasters = preview_rasters(d, sizes, labels, ppp, ctx.input(|i| i.max_texture_side) as f32, pane);
    let mut states: HashMap<usize, TextureState> = HashMap::new();
    for (page, scale) in rasters {
        let Some(&size) = sizes.get(page) else { continue };
        let priority = if on_sheet.contains(&page) { Priority::VISIBLE } else { Priority::NEAR };
        let request = ThumbRequest::for_cell(size.0.max(size.1) as f32 * scale / ppp, ppp);
        let state = thumbs.state(ctx, source, &PrintPage { doc, page, grayscale: d.grayscale }, &request, priority);
        states.entry(page).or_insert(state);
    }

    // Sheet space runs up from the bottom-left corner; paper points run down from the top-left.
    let height = shown.size.1;
    let to_paper = |x: f64, y: f64| -> Pos2 { pos2(x as f32, (height - y) as f32) };
    let pages = shown
        .placed
        .iter()
        .filter_map(|pl| {
            let &(dw, dh) = sizes.get(pl.page)?;
            if !(dw > 0.0 && dh > 0.0) {
                return None;
            }
            let [x0, y0, x1, y1] = pl.clip;
            // The picture's top-left, top-right, bottom-right and bottom-left, turned with the placement.
            let corners = [(x0, y1), (x1, y1), (x1, y0), (x0, y0)].map(|(x, y)| {
                let (sx, sy) = pl.matrix.apply(x, y);
                to_paper(sx, sy)
            });
            let mut page = SheetPage::new(corners, (pl.page + 1).to_string());
            if let Some(texture) = states.get(&pl.page).and_then(TextureState::shown) {
                // Texture y runs down from the page top.
                let uv = Rect::from_min_max(pos2((x0 / dw) as f32, (1.0 - y1 / dh) as f32), pos2((x1 / dw) as f32, (1.0 - y0 / dh) as f32));
                page = page.picture(texture.id, uv);
            }
            Some(page)
        })
        .collect();

    let paper = Vec2::new(shown.size.0 as f32, shown.size.1 as f32);
    let readout = lbl(readout(d, shown, sheets.len()));
    let borders = shown.borders.iter().map(|b| Rect::from_two_pos(to_paper(b[0], b[1]), to_paper(b[2], b[3]))).collect();
    let cuts = shown.lines.iter().map(|l| [to_paper(l[0], l[1]), to_paper(l[2], l[3])]).collect();
    let mut notes = Vec::new();
    // One of the two: a page already printed at another size needs no word on what the driver may add.
    match page_scale(d, shown) {
        Some(scale) if (scale - 100.0).abs() > 0.01 => notes.push(lbl(tl!("Drawing scale changes. Use Actual size for full-scale plans."))),
        Some(_) => notes.push(lbl(tl!("Printer paper and scaling may differ. Check driver settings."))),
        None => {}
    }
    PrintSheet::pages(paper, pages, readout).borders(borders).cuts(cuts).notes(notes)
}
