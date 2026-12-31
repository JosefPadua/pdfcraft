//! The Print dialog's rows: the app's sections for `HostedPrint`, and the conversion between the
//! draft and the dialog's field values.
//!
//! The draft is the model; the fields are what the rows edit. The shared job settings (printer,
//! copies, collate, grayscale, two-sided) live in the dialog's `State`, not in the fields.

use craft::print::ui::PrintSection;
use craft_ui::buttons::{Button, Link};
use craft_ui::choice::{Segmented, SegmentedLook};
use craft_ui::contract::{Bind, Entry, Gap, Props as _, Show as _, ShowContainer as _, Sizing, clicked};
use craft_ui::layout_components::Row;
use craft_ui::patterns::form_dialogs::{DialogFields, Param, ParamKind};
use craft_ui::runtime::env::{Label, UnitKind};
use pdfcraft_engine::print::{self, Binding, BookletSubset, Content, Orientation, PageOrder, Subset, spool};

use super::draft::{CUSTOM_SCALE, Handling, IMAGE_DPI, PrintDraft, Which};
use crate::print_paper::CustomPaper;
use crate::units::Unit;

const WHICH: [(Which, &str); 5] =
    [(Which::All, "all"), (Which::Current, "current"), (Which::Range, "range"), (Which::Area, "area"), (Which::Selected, "selected")];
const HANDLING: [(Handling, &str); 5] = [
    (Handling::Size, "size"),
    (Handling::Poster, "poster"),
    (Handling::Multiple, "multiple"),
    (Handling::Booklet, "booklet"),
    (Handling::Label, "label"),
];
const SUBSET: [(Subset, &str); 3] = [(Subset::All, "all"), (Subset::Odd, "odd"), (Subset::Even, "even")];
const ORIENTATION: [(Orientation, &str); 3] =
    [(Orientation::Auto, "auto"), (Orientation::Portrait, "portrait"), (Orientation::Landscape, "landscape")];
const ORDER: [(PageOrder, &str); 5] = [
    (PageOrder::Horizontal, "horizontal"),
    (PageOrder::HorizontalReversed, "horizontal_reversed"),
    (PageOrder::Vertical, "vertical"),
    (PageOrder::VerticalReversed, "vertical_reversed"),
    (PageOrder::CutStack, "cut_stack"),
];
const BOOKLET: [(BookletSubset, &str); 3] =
    [(BookletSubset::BothSides, "both"), (BookletSubset::FrontOnly, "front"), (BookletSubset::BackOnly, "back")];
const BINDING: [(Binding, &str); 2] = [(Binding::Left, "left"), (Binding::Right, "right")];
const CONTENT: [(Content, &str); 4] = [
    (Content::Document, "document"),
    (Content::DocumentAndMarkups, "document_and_markups"),
    (Content::DocumentAndStamps, "document_and_stamps"),
    (Content::FormFieldsOnly, "form_fields_only"),
];
/// The pages-per-sheet counts the dialog offers.
const PER_SHEET: [usize; 5] = [2, 4, 6, 9, 16];
/// The id of the typed columns by rows grid among the pages-per-sheet choices.
const CUSTOM_GRID: &str = "custom";
/// The width of the page range in digits: it stands on the line of its radio button.
const RANGE_CHARS: u16 = 12;

fn id_of<T: Copy + PartialEq>(table: &[(T, &'static str)], value: T) -> &'static str {
    table.iter().find(|(v, _)| *v == value).map_or("", |(_, id)| id)
}

fn value_of<T: Copy>(table: &[(T, &'static str)], id: &str) -> Option<T> {
    table.iter().find(|(_, i)| *i == id).map(|(v, _)| *v)
}

/// The sizing tab a `handling.<id>` action names.
pub(super) fn handling_from_id(id: &str) -> Option<Handling> {
    value_of(&HANDLING, id)
}

fn lbl(text: impl AsRef<str>) -> Label {
    Label::from(text.as_ref().to_owned())
}

/// A row label: the dialog's captions end in a colon, a row's label does not.
fn row_label(text: impl AsRef<str>) -> Label {
    lbl(text.as_ref().trim_end_matches(':'))
}

/// The options of a choice row: `labelled` pairs each value with its caption, the ids come from `table`.
fn options<T: Copy + PartialEq>(table: &[(T, &'static str)], labelled: Vec<(T, Label)>) -> Vec<(String, Label)> {
    labelled.into_iter().map(|(v, l)| (id_of(table, v).to_owned(), l)).collect()
}

fn choice(key: &str, label: Label, options: Vec<(String, Label)>, current: &str) -> Param {
    Param::new(key, label, ParamKind::choice(options, Some(current.to_owned())))
}

fn radio(key: &str, label: Label, options: Vec<(String, Label)>, current: &str) -> Param {
    Param::new(key, label, ParamKind::radio(options, Some(current.to_owned())))
}

fn check(key: &str, label: Label, on: bool) -> Param {
    Param::new(key, label, ParamKind::bool(on))
}

fn number(key: &str, label: Label, (lo, hi): (f64, f64), value: f64, step: f64, decimals: u32, unit: UnitKind) -> Param {
    Param::new(key, label, ParamKind::number(Some(lo), Some(hi), value, step, decimals)).unit(unit)
}

fn note(key: &str, text: impl AsRef<str>) -> Param {
    Param::read_only_text(key, Label::default(), lbl(text))
}

fn unit_kind(unit: Unit) -> UnitKind {
    match unit {
        Unit::Inches => UnitKind::Inches,
        Unit::Millimetres => UnitKind::Millimetres,
        Unit::Centimetres => UnitKind::Centimetres,
        Unit::Points => UnitKind::Points,
    }
}

/// One button of a row: its id, caption, whether it is enabled and its tooltip.
type RowButton = (&'static str, Label, bool, Option<Label>);

/// A row of push buttons in the control column, on as many lines as it needs; a press files its id as the dialog's
/// action.
fn button_row(key: &str, label: Label, buttons: Vec<RowButton>) -> Param {
    Param::custom(key, label, move |ui, _, cx| {
        let mut last = None;
        Row::new().wrap(true).show(ui, |ui, _| {
            for (id, text, enabled, tip) in &buttons {
                let mut button = Button::new(text.clone()).enabled(*enabled).id_salt(*id);
                if let Some(tip) = tip {
                    button = button.tooltip(tip.clone());
                }
                let shown = button.show(ui);
                if clicked(&shown) {
                    cx.request_action(*id);
                }
                last = Some(shown);
            }
        });
        last.map_or_else(|| ui.response(), |b| b.response)
    })
    .hide_caption()
}

/// [`button_row`] for the lesser actions of the row above, drawn as links. They act here and open nothing, so
/// assistive technology reads them as buttons.
fn link_row(key: &str, label: Label, buttons: Vec<RowButton>) -> Param {
    Param::custom(key, label, move |ui, _, cx| {
        let mut last = None;
        Row::new().wrap(true).gap(Gap::Section).show(ui, |ui, _| {
            for (id, text, enabled, tip) in &buttons {
                let mut link = Link::new(text.clone()).enabled(*enabled).id_salt(*id);
                if let Some(tip) = tip {
                    link = link.tooltip(tip.clone());
                    if !enabled {
                        link = link.description(tip.as_str());
                    }
                }
                let shown = link.show(ui);
                ui.ctx().accesskit_node_builder(shown.response.id, |node| node.set_role(egui::accesskit::Role::Button));
                if clicked(&shown) {
                    cx.request_action(*id);
                }
                last = Some(shown);
            }
        });
        last.map_or_else(|| ui.response(), |b| b.response)
    })
    .hide_caption()
}

/// The Size, Poster, Multiple, Booklet and Label tabs. A press writes the `handling` field, which `draft_from_fields`
/// applies through the draft's `set_handling`; every tab but Size is off while an area is chosen.
fn handling_tabs(d: &PrintDraft) -> Param {
    let area = d.which == Which::Area;
    let tabs = [
        (Handling::Size, lbl(tl!("Size"))),
        (Handling::Poster, lbl(tl!("Poster"))),
        (Handling::Multiple, lbl(tl!("Multiple"))),
        (Handling::Booklet, lbl(tl!("Booklet"))),
        (Handling::Label, lbl(tl!("Label"))),
    ];
    let name = lbl(tl!("Page Sizing & Handling"));
    Param::custom("handling", name.clone(), move |ui, fields, _| {
        let now = fields.text("handling").unwrap_or("size").to_owned();
        let entries: Vec<Entry<String>> =
            tabs.iter().map(|(h, text)| Entry::new(id_of(&HANDLING, *h).to_owned(), text.clone()).enabled(!area || *h == Handling::Size)).collect();
        let shown = Segmented::new(name.clone(), Bind::given(now.clone()), &entries).look(SegmentedLook::Buttons).sizing(Sizing::FillWidth).show(ui);
        if let Some(picked) = shown.value().cloned()
            && picked != now
        {
            fields.set("handling", picked);
        }
        shown.response
    })
    .full_width()
}

/// The dialog's sections for this draft. `has_area` offers the selected area.
pub(super) fn build(d: &PrintDraft, sizes: &[(f64, f64)], units: Unit, has_area: bool) -> Vec<PrintSection> {
    let mut sections = vec![paper_section(d, sizes, units)];
    if d.show_driver_options
        && let Some(section) = driver_section(d)
    {
        sections.push(section);
    }
    sections.push(pages_section(d, sizes.len(), units, has_area));
    sections.push(sizing_section(d));
    sections.push(PrintSection::new(lbl(tl!("Comments & Forms")), vec![content_row(d)]).untitled());
    sections.push(advanced_section(d));
    sections
}

fn content_row(d: &PrintDraft) -> Param {
    let opts = options(
        &CONTENT,
        vec![
            (Content::Document, lbl(tl!("Document"))),
            (Content::DocumentAndMarkups, lbl(tl!("Document and markups"))),
            (Content::DocumentAndStamps, lbl(tl!("Document and stamps"))),
            (Content::FormFieldsOnly, lbl(tl!("Form fields only"))),
        ],
    );
    choice("content", lbl(tl!("Comments & Forms")), opts, id_of(&CONTENT, d.content))
}

/// A paper's name in the list with its size beside it, unless the name itself gives the size.
fn paper_label(name: &str, (width, height): (f64, f64), units: Unit) -> String {
    if names_a_size(name) { tl!(name).to_owned() } else { format!("{} ({})", tl!(name), units.size(width, height)) }
}

/// Whether a paper's name gives its sides, as "F4 (210 x 330 mm)" and a driver's `Letter 8.5" x 11"` do: a number on
/// each side of a times sign.
fn names_a_size(name: &str) -> bool {
    name.match_indices(['x', 'X', '×']).any(|(at, sign)| {
        let before = name.get(..at).unwrap_or_default().trim_end_matches([' ', '"', '\'']);
        let after = name.get(at + sign.len()..).unwrap_or_default().trim_start();
        before.ends_with(|c: char| c.is_ascii_digit()) && after.starts_with(|c: char| c.is_ascii_digit())
    })
}

fn paper_section(d: &PrintDraft, sizes: &[(f64, f64)], units: Unit) -> PrintSection {
    let detecting = d.papers_loading();
    // Each paper is keyed by its name, which no two papers share: a list that changes under the
    // dialog (a printer's own sizes arriving) leaves a pick on the paper it named.
    let mut papers: Vec<(String, Label)> = d.papers.iter().map(|(name, size)| (name.clone(), lbl(paper_label(name, *size, units)))).collect();
    // The line between the standard sizes and the custom ones falls before the first custom size.
    let mut separator = papers.len();
    papers.extend(d.custom_papers.iter().map(|p| (p.name.clone(), lbl(format!("{} ({})", p.name, units.size(p.width, p.height))))));
    if detecting {
        papers.insert(0, ("detecting".to_owned(), lbl(tl!("Detecting paper…"))));
        separator += 1;
    }
    let mut paper = Param::new("paper", row_label(tl!("Paper:")), ParamKind::choice(papers, Some(d.paper_name())));
    if !d.custom_papers.is_empty() {
        paper = paper.separated_at(separator);
    }
    if detecting {
        paper = paper.disabled_option("detecting", lbl(tl!("The printer's paper sizes are still being read")));
    }
    let browser = d.printer.as_deref() == Some(crate::web_print::BROWSER_PRINTER);
    let mut buttons = Vec::new();
    // Why a button is dimmed. It takes no keyboard focus, so its tooltip alone would leave the reason to the mouse.
    let mut dimmed = Vec::new();
    // Only where the system has such a dialog.
    if spool::HAS_PRINTER_PREFERENCES && !browser {
        let tip = if d.printer.is_none() {
            let why = tl!("Save as PDF has no printer settings.");
            dimmed.push(("note.page_setup", why));
            why
        } else {
            tl!("Selects paper size and orientation from the printer driver. For paper tray, print quality or other driver defaults, use Properties…")
        };
        buttons.push(("paper.setup", lbl(tl!("Page Setup…")), d.printer.is_some(), Some(lbl(tip))));
    }
    if let Some(source) = sizes.get(d.current_page).copied() {
        let no_match = d.matching_paper(source).is_none().then(|| tl!("This page isn't the size of any standard or printer paper."));
        dimmed.extend(no_match.map(|why| ("note.paper_match", why)));
        buttons.push(("paper.match", lbl(tl!("Match page at 100%")), no_match.is_none(), no_match.map(lbl)));
    }
    if d.paper_is_custom() {
        buttons.push(("paper.remove", lbl(tl!("Remove")), true, Some(lbl(tl!("Take this paper size off the list")))));
    }
    let mut params = vec![paper, custom_button()];
    if !buttons.is_empty() {
        params.push(link_row("paper_actions", row_label(tl!("Paper:")), buttons));
    }
    params.extend(dimmed.into_iter().map(|(key, why)| Param::read_only_text(key, row_label(tl!("Paper:")), lbl(why)).hide_caption()));

    let sides = (0.0, crate::print_paper::MAX_SIDE * units.per_point());
    let kind = unit_kind(units);
    let decimals = units.decimals() as u32;
    params.push(Param::new("custom_name", lbl(tl!("Name")), ParamKind::text(String::new())).visible_when("custom_open", true));
    params.push(number("custom_width", lbl(tl!("Width")), sides, 0.0, units.speed(), decimals, kind).visible_when("custom_open", true));
    params.push(number("custom_height", lbl(tl!("Height")), sides, 0.0, units.speed(), decimals, kind).visible_when("custom_open", true));
    let accepted = typed_custom_paper(d, units).is_some();
    params.push(
        button_row(
            "custom_buttons",
            row_label(tl!("Paper:")),
            vec![("custom.add", lbl(tl!("Add")), accepted, None), ("custom.cancel", lbl(tl!("Cancel")), true, None)],
        )
        .visible_when("custom_open", true),
    );

    PrintSection::new(lbl(tl!("Paper")), params).untitled().with_previous()
}

/// Custom…, at the end of the paper row.
fn custom_button() -> Param {
    Param::custom("custom_paper", lbl(tl!("Custom…")), |ui, _, cx| {
        let button = Button::new(lbl(tl!("Custom…"))).tooltip(lbl(tl!("Add a paper size of your own to the list"))).sizing(Sizing::FillWidth);
        let shown = button.id_salt("custom").show(ui);
        if clicked(&shown) {
            cx.request_action("custom");
        }
        shown.response
    })
    .full_width()
    .at_row_end()
}

/// The paper the custom row has typed, when the paper list would take it.
pub(super) fn typed_custom_paper(d: &PrintDraft, units: Unit) -> Option<CustomPaper> {
    let (name, width, height) = d.custom_new.as_ref()?;
    let side = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok().map(|v| v / units.per_point());
    CustomPaper::new(name, side(width)?, side(height)?)
}

/// Printer properties: the driver's options grouped as the driver groups them, as their own section while Properties…
/// is open. `None` while the driver's options have not been asked for.
fn driver_section(d: &PrintDraft) -> Option<PrintSection> {
    let title = lbl(tl!("Printer properties"));
    let loading = d.driver_options.is_none() && d.driver_options_loading.is_some();
    let section = |params: Vec<Param>| {
        PrintSection::new(title.clone(), params).button("driver.done", lbl(tl!("Done")), true).button(
            "driver.reset",
            lbl(tl!("Reset to printer defaults")),
            !d.driver_choices.is_empty(),
        )
    };
    if loading {
        return Some(section(vec![note("note.driver_loading", tl!("Reading the printer's settings…"))]));
    }
    let (_, driver) = d.driver_options.as_ref()?;
    if driver.is_empty() {
        return Some(section(vec![note("note.driver_none", tl!("This printer offers no settings of its own."))]));
    }
    let mut params = Vec::new();
    for chunk in driver.chunk_by(|a, b| a.group == b.group) {
        let group = chunk.first().map_or("", |o| o.group.as_str());
        if !group.is_empty() {
            // Option and group names are the driver's own text.
            params.push(Param::section(lbl(group)));
        }
        for o in chunk {
            let current = d.driver_choices.get(&o.key).unwrap_or(&o.default);
            let opts = o.choices.iter().map(|(k, l)| (k.clone(), lbl(l))).collect();
            params.push(choice(&driver_key(&o.key), lbl(&o.label), opts, current));
        }
    }
    Some(section(params))
}

/// The field key of a driver option.
fn driver_key(option: &str) -> String {
    format!("driver.{option}")
}

fn pages_section(d: &PrintDraft, count: usize, units: Unit, has_area: bool) -> PrintSection {
    let mut which = vec![(Which::All, lbl(tl!("All"))), (Which::Current, lbl(tl!("Current page"))), (Which::Range, lbl(tl!("Pages")))];
    // Offered only when an area was chosen with Snapshot (its menu's Print area…).
    if let (true, Some((page, a))) = (has_area, d.area) {
        let text = crate::i18n::fmt(
            tl!("Selected area (page {page}, {size})"),
            &[("page", &(page + 1).to_string()), ("size", &units.size(a[2] - a[0], a[3] - a[1]))],
        );
        which.push((Which::Area, lbl(text)));
    }
    // Offered only when pages were picked before the dialog opened.
    if !d.selected.is_empty() {
        which.push((Which::Selected, lbl(format!("{} ({})", tl!("Selected pages"), d.selected.len()))));
    }
    let subset = options(
        &SUBSET,
        vec![(Subset::All, lbl(tl!("All pages in range"))), (Subset::Odd, lbl(tl!("Odd pages only"))), (Subset::Even, lbl(tl!("Even pages only")))],
    );
    PrintSection::new(
        lbl(tl!("Pages to Print")),
        vec![
            radio("which", lbl(tl!("Pages to Print")), options(&WHICH, which), id_of(&WHICH, d.which)).options_in_row(),
            // Typed text, not a from-to range: it reads page labels ("iii", "1-4"). Always enabled: a disabled
            // field never takes the keyboard, so a range typed there with All chosen was not printed (#7541).
            Param::new("range", lbl(tl!("Pages")), ParamKind::text(d.range.clone()))
                .hint(lbl(format!("1-{count}")))
                .field_chars(RANGE_CHARS)
                .under_option("range"),
            choice("subset", row_label(tl!("More options:")), subset, id_of(&SUBSET, d.subset)),
            check("reverse", lbl(tl!("Reverse pages")), d.reverse).at_row_end(),
        ],
    )
}

fn sizing_section(d: &PrintDraft) -> PrintSection {
    let on = |tab: &'static str| move |p: Param| p.visible_when("handling", tab);
    let (size, poster, multiple, booklet, label) = (on("size"), on("poster"), on("multiple"), on("booklet"), on("label"));
    let mut params = vec![handling_tabs(d)];

    let sizing = vec![
        ("fit".to_owned(), lbl(tl!("Fit"))),
        ("actual".to_owned(), lbl(tl!("Actual size"))),
        ("shrink".to_owned(), lbl(tl!("Shrink oversized pages"))),
        ("custom".to_owned(), row_label(tl!("Custom scale:"))),
    ];
    params.push(size(radio("size", lbl(tl!("Size")), sizing, print::names::size_mode(d.size)).options_in_row()));
    let scale = (*CUSTOM_SCALE.start(), *CUSTOM_SCALE.end());
    params.push(size(
        number("custom_scale", lbl(tl!("Custom scale")), scale, d.custom_scale, 1.0, 0, UnitKind::Percent)
            .enabled_when("size", "custom")
            .under_option("custom"),
    ));

    params.push(label(Param::content_line(
        "note.label",
        lbl(tl!("Cuts each page to its printed area, turns it upright and fits it to the sheet without stretching. One label per sheet.")),
    )));
    params.push(label(check("label_flip", lbl(tl!("Turn upside down (180°)")), d.label_flip)));

    params.push(poster(number("poster_scale", row_label(tl!("Tile scale:")), (10.0, 1000.0), d.poster_scale, 1.0, 0, UnitKind::Percent)));
    params.push(poster(number("overlap", row_label(tl!("Overlap:")), (0.0, 144.0), d.overlap, 1.0, 0, UnitKind::Points)));
    params.push(poster(check("cut_marks", lbl(tl!("Cut marks")), d.cut_marks)));

    let mut per_sheet: Vec<(String, Label)> = PER_SHEET.iter().map(|n| (n.to_string(), lbl(n.to_string()))).collect();
    per_sheet.push((CUSTOM_GRID.to_owned(), lbl(tl!("Custom"))));
    let per = if d.custom_grid { CUSTOM_GRID.to_owned() } else { d.per_sheet.to_string() };
    params.push(multiple(choice("per_sheet", row_label(tl!("Pages per sheet:")), per_sheet, &per)));
    let grid = (1.0, print::MAX_GRID as f64);
    // Plain counts: the unit "col" is a width in columns of text.
    let count = |key: &str, label: Label, value: usize| Param::new(key, label, ParamKind::number(Some(grid.0), Some(grid.1), value as f64, 1.0, 0));
    params.push(multiple(count("cols", lbl(tl!("Columns")), d.cols)).visible_when("per_sheet", CUSTOM_GRID));
    params.push(multiple(count("rows", lbl(tl!("Rows")), d.rows)).visible_when("per_sheet", CUSTOM_GRID));
    let order = options(
        &ORDER,
        vec![
            (PageOrder::Horizontal, lbl(tl!("Horizontal"))),
            (PageOrder::HorizontalReversed, lbl(tl!("Horizontal reversed"))),
            (PageOrder::Vertical, lbl(tl!("Vertical"))),
            (PageOrder::VerticalReversed, lbl(tl!("Vertical reversed"))),
            (PageOrder::CutStack, lbl(tl!("Cut and stack"))),
        ],
    );
    params.push(multiple(choice("order", row_label(tl!("Page order:")), order, id_of(&ORDER, d.order))));
    params.push(multiple(check("border", lbl(tl!("Print page border")), d.border)));
    params.push(multiple(check("auto_rotate", lbl(tl!("Auto-rotate pages")), d.auto_rotate).beside_previous()));

    let subset = options(
        &BOOKLET,
        vec![
            (BookletSubset::BothSides, lbl(tl!("Both sides"))),
            (BookletSubset::FrontOnly, lbl(tl!("Front side only"))),
            (BookletSubset::BackOnly, lbl(tl!("Back side only"))),
        ],
    );
    params.push(booklet(choice("booklet_subset", row_label(tl!("Booklet subset:")), subset, id_of(&BOOKLET, d.booklet_subset))));
    let binding = options(&BINDING, vec![(Binding::Left, lbl(tl!("Left"))), (Binding::Right, lbl(tl!("Right")))]);
    params.push(booklet(choice("binding", row_label(tl!("Binding:")), binding, id_of(&BINDING, d.binding))));
    params.push(booklet(
        number("creep", row_label(tl!("Creep:")), (0.0, print::MAX_CREEP), d.creep, 0.05, 2, UnitKind::Points).tooltip(lbl(tl!(
            "Moves each sheet's pages toward the fold by this much more than the sheet outside it, so the margins match once the booklet is folded and trimmed."
        ))),
    ));

    let orientation = options(
        &ORIENTATION,
        vec![
            (Orientation::Auto, lbl(tl!("Auto portrait/landscape"))),
            (Orientation::Portrait, lbl(tl!("Portrait"))),
            (Orientation::Landscape, lbl(tl!("Landscape"))),
        ],
    );
    // A booklet's sheets are always landscape, folded down the middle.
    params.push(
        radio("orientation", row_label(tl!("Orientation:")), orientation, id_of(&ORIENTATION, d.orientation))
            .options_after_caption()
            .visible_when_in("handling", HANDLING.iter().filter(|(h, _)| *h != Handling::Booklet).map(|(_, id)| *id)),
    );
    PrintSection::new(lbl(tl!("Page Sizing & Handling")), params)
}

fn advanced_section(d: &PrintDraft) -> PrintSection {
    let dpi: Vec<(String, Label)> = IMAGE_DPI.iter().map(|v| ((*v as u32).to_string(), lbl(format!("{} dpi", *v as u32)))).collect();
    let dpi = choice("dpi", row_label(tl!("Resolution:")), dpi, &(d.dpi.round() as u32).to_string());
    // Print colours as black prints pictures too, so the resolution is live while either is on.
    let dpi = if d.black_only { dpi } else { dpi.enabled_when("as_image", true) };
    PrintSection::new(
        lbl(tl!("Advanced")),
        vec![
            check("as_image", lbl(tl!("Print as image")), d.as_image),
            dpi,
            note(
                "note.image",
                tl!("Use it when a printer skips text, shading or transparency. The print is no longer searchable text; with Print in grayscale, the pictures are grey."),
            ),
            check("black_only", lbl(tl!("Print colours as black")), d.black_only),
            note(
                "note.black_only",
                tl!("Prints the pages as pure black and white pictures: everything that isn't white comes out solid black, with no grey screen."),
            ),
        ],
    )
    .folded(d.as_image || d.black_only)
    .with_previous()
}

/// The values of every row the draft decides.
pub(super) fn fields_from_draft(d: &PrintDraft) -> DialogFields {
    let mut f = DialogFields::new();
    f.set("which", id_of(&WHICH, d.which));
    f.set("range", d.range.clone());
    f.set("subset", id_of(&SUBSET, d.subset));
    f.set("reverse", d.reverse);
    f.set("handling", id_of(&HANDLING, d.handling));
    f.set("size", print::names::size_mode(d.size));
    f.set("custom_scale", d.custom_scale);
    f.set("per_sheet", if d.custom_grid { CUSTOM_GRID.to_owned() } else { d.per_sheet.to_string() });
    f.set("cols", d.cols as f64);
    f.set("rows", d.rows as f64);
    f.set("order", id_of(&ORDER, d.order));
    f.set("border", d.border);
    f.set("auto_rotate", d.auto_rotate);
    f.set("booklet_subset", id_of(&BOOKLET, d.booklet_subset));
    f.set("binding", id_of(&BINDING, d.binding));
    f.set("creep", d.creep);
    f.set("poster_scale", d.poster_scale);
    f.set("overlap", d.overlap);
    f.set("cut_marks", d.cut_marks);
    f.set("label_flip", d.label_flip);
    f.set("orientation", id_of(&ORIENTATION, d.orientation));
    f.set("content", id_of(&CONTENT, d.content));
    f.set("as_image", d.as_image);
    f.set("black_only", d.black_only);
    f.set("dpi", (d.dpi.round() as u32).to_string());
    f.set("paper", d.paper_name());
    f.set("custom_open", d.custom_new.is_some());
    if let Some((name, width, height)) = &d.custom_new {
        let typed = |s: &str| s.trim().parse::<f64>().unwrap_or(0.0);
        f.set("custom_name", name.clone());
        f.set("custom_width", typed(width));
        f.set("custom_height", typed(height));
    }
    if let Some((_, options)) = &d.driver_options {
        for o in options {
            f.set(driver_key(&o.key), d.driver_choices.get(&o.key).unwrap_or(&o.default).clone());
        }
    }
    f
}

/// Applies the rows the user edited to the draft. `edited` is the keys an edit changed since the last pass: a row nobody
/// touched leaves the draft alone, so what the app sets on the draft between passes is not overwritten by the fields'
/// older values.
#[allow(clippy::cognitive_complexity)]
pub(super) fn draft_from_fields(d: &mut PrintDraft, f: &DialogFields, edited: &[String]) {
    let on = |key: &str| edited.iter().any(|e| e == key);
    let text = |key: &str| f.text(key);
    let num = |key: &str| f.number(key).filter(|n| n.is_finite());
    if on("which")
        && let Some(which) = text("which").and_then(|t| value_of(&WHICH, t))
    {
        // Leaving Label this way gives back the paper it replaced, as its tabs do.
        if which == Which::Area && d.which != Which::Area {
            d.set_handling(Handling::Size);
        }
        d.which = which;
    }
    if on("range")
        && let Some(range) = text("range")
    {
        d.range = range.to_owned();
        // Typing in the range picks it.
        d.which = Which::Range;
    }
    if on("subset")
        && let Some(v) = text("subset").and_then(|t| value_of(&SUBSET, t))
    {
        d.subset = v;
    }
    if on("reverse")
        && let Some(v) = f.bool("reverse")
    {
        d.reverse = v;
    }
    if on("handling")
        && let Some(h) = text("handling").and_then(handling_from_id)
        && h != d.handling
    {
        d.set_handling(h);
    }
    if on("paper")
        && let Some(p) = text("paper").and_then(|t| d.paper_index(t))
        && p != d.paper
    {
        d.pending_setup_paper = None;
        let before = d.paper;
        d.paper = p;
        d.paper_overridden = true;
        // Label stock gets the label layout (cut, turned upright, fitted).
        if p == print::LABEL_PAPER && d.which != Which::Area {
            d.paper_before_label = Some(before);
            d.handling = Handling::Label;
            d.sheet = 0;
        }
    }
    if on("custom_scale")
        && let Some(v) = num("custom_scale")
    {
        d.custom_scale = v;
    }
    if on("size")
        && let Some(mode) = text("size").and_then(|t| print::names::parse_size_mode(t, d.custom_scale))
    {
        d.size = mode;
    }
    if on("per_sheet")
        && let Some(t) = text("per_sheet")
    {
        if t == CUSTOM_GRID {
            d.custom_grid = true;
        } else if let Ok(n) = t.parse::<usize>() {
            d.custom_grid = false;
            d.per_sheet = n;
        }
    }
    let grid = |v: f64| (v.round().max(1.0) as usize).min(print::MAX_GRID);
    if on("cols")
        && let Some(v) = num("cols")
    {
        d.cols = grid(v);
    }
    if on("rows")
        && let Some(v) = num("rows")
    {
        d.rows = grid(v);
    }
    if on("order")
        && let Some(v) = text("order").and_then(|t| value_of(&ORDER, t))
    {
        d.order = v;
    }
    if on("border")
        && let Some(v) = f.bool("border")
    {
        d.border = v;
    }
    if on("auto_rotate")
        && let Some(v) = f.bool("auto_rotate")
    {
        d.auto_rotate = v;
    }
    if on("booklet_subset")
        && let Some(v) = text("booklet_subset").and_then(|t| value_of(&BOOKLET, t))
    {
        d.booklet_subset = v;
    }
    if on("binding")
        && let Some(v) = text("binding").and_then(|t| value_of(&BINDING, t))
    {
        d.binding = v;
    }
    if on("creep")
        && let Some(v) = num("creep")
    {
        d.creep = v.clamp(0.0, print::MAX_CREEP);
    }
    if on("poster_scale")
        && let Some(v) = num("poster_scale")
    {
        d.poster_scale = v;
    }
    if on("overlap")
        && let Some(v) = num("overlap")
    {
        d.overlap = v;
    }
    if on("cut_marks")
        && let Some(v) = f.bool("cut_marks")
    {
        d.cut_marks = v;
    }
    if on("label_flip")
        && let Some(v) = f.bool("label_flip")
    {
        d.label_flip = v;
    }
    if on("orientation")
        && let Some(v) = text("orientation").and_then(|t| value_of(&ORIENTATION, t))
    {
        d.orientation = v;
    }
    if on("content")
        && let Some(v) = text("content").and_then(|t| value_of(&CONTENT, t))
    {
        d.content = v;
    }
    if on("as_image")
        && let Some(v) = f.bool("as_image")
    {
        d.as_image = v;
    }
    if on("black_only")
        && let Some(v) = f.bool("black_only")
    {
        d.black_only = v;
    }
    if on("dpi")
        && let Some(v) = text("dpi").and_then(|t| t.parse::<f64>().ok()).filter(|v| IMAGE_DPI.contains(v))
    {
        d.dpi = v;
    }
    if let Some((name, width, height)) = d.custom_new.as_mut() {
        let typed = |n: f64| if n > 0.0 { n.to_string() } else { String::new() };
        if on("custom_name")
            && let Some(t) = text("custom_name")
        {
            *name = t.to_owned();
        }
        if on("custom_width")
            && let Some(v) = num("custom_width")
        {
            *width = typed(v);
        }
        if on("custom_height")
            && let Some(v) = num("custom_height")
        {
            *height = typed(v);
        }
    }
    // Only the choices away from the printer's defaults are kept, and sent with the job.
    if let Some((_, options)) = &d.driver_options {
        for o in options {
            let key = driver_key(&o.key);
            if !on(&key) {
                continue;
            }
            match text(&key) {
                Some(pick) if pick != o.default => {
                    d.driver_choices.insert(o.key.clone(), pick.to_owned());
                }
                Some(_) => {
                    d.driver_choices.remove(&o.key);
                }
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "A4" says nothing about how big the sheet is; "F4 (210 x 330 mm)" already does, and a size said twice, in two
    /// units, would only be longer.
    #[test]
    fn each_paper_in_the_list_gives_its_size_once() {
        let mut d = PrintDraft::default();
        let size = (595.28, 841.89);
        d.papers.push(("Letter 8.5\" x 11\"".into(), size));
        d.papers.push(("A4 (Borderless)".into(), size));
        for units in Unit::ALL {
            let section = paper_section(&d, &[], units);
            let paper = section.params.iter().find(|p| p.key == "paper").unwrap();
            let ParamKind::Choice { options, .. } = &paper.kind else { panic!("the papers are a list") };
            let label = |name: &str| options.iter().find(|(id, _)| id == name).unwrap().1.as_str().to_owned();
            for name in ["A4", "A4 (Borderless)"] {
                assert_eq!(label(name).matches(&units.size(size.0, size.1)).count(), 1, "{}", label(name));
            }
            for name in ["F4 (210 x 330 mm)", "Letter 8.5\" x 11\""] {
                assert_eq!(label(name), name);
            }
        }
    }
}
