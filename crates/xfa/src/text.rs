//! Text measurement and line breaking with the standard 14 fonts that stand in for the
//! template's typefaces, or with the form's own program for a typeface it embeds
//! ([`crate::form_fonts`]). What neither has, Thai and
//! the letters WinAnsi lacks, are measured as the faces that draw them shape them
//! ([`shaped_pieces`]); the outlines of those fallback glyphs are embedded, as Type 3 fonts.

use crate::form_fonts::OwnFace;
use crate::model::{Font, HAlign, Para, Rect, RichText, Run};
use pdfcraft_fonts::shaped_text::{self, Piece};
use pdfcraft_fonts::{DocumentFont, Std14};
use std::sync::Arc;

/// `text` split as the form's text is drawn: its Thai shaped from the Thai face, the Latin, Greek
/// and Cyrillic letters WinAnsiEncoding lacks (`č`, `ř`, `ů`, `Ж`) shaped from the bundled Inter
/// face, as form fields draw them, and the rest left to the standard font. `None` when it has
/// nothing for those faces, or they can't shape it: the standard font then draws all of it and
/// writes `?` for what it lacks. Without a Thai face the other letters are still drawn from Inter.
pub fn shaped_pieces(text: &str) -> Option<Vec<Piece>> {
    let thai = text.chars().any(shaped_text::is_thai);
    let latin = text.chars().any(shaped_text::latin_fallback);
    if !thai && !latin {
        return None;
    }
    shaped_text::fallback_pieces(text, thai, latin)
        .ok()
        .or_else(|| if thai && latin { shaped_text::fallback_pieces(text, false, true).ok() } else { None })
}

/// The standard-14 family a typeface maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Helvetica,
    Courier,
    Times,
}

impl Family {
    pub fn of(typeface: &str) -> Family {
        let t = typeface.to_ascii_lowercase();
        // Preserve the pitch of common form fonts, including PostScript family
        // names with a style suffix. Both line breaking and drawing use this face.
        let family = t.split_once('-').map_or(t.as_str(), |(name, _)| name);
        if t.contains("courier")
            || t.contains("mono")
            || matches!(family, "consolas" | "lucida console" | "lucidaconsole" | "menlo" | "monaco" | "source code pro" | "sourcecodepro")
        {
            Family::Courier
        } else if t.contains("times")
            || t.contains("georgia")
            || t.contains("garamond")
            || t.contains("minion")
            || matches!(family, "cambria" | "palatino" | "palatino linotype" | "palatinolinotype" | "book antiqua" | "bookantiqua")
            || t.contains("serif") && !t.contains("sans")
        {
            Family::Times
        } else {
            Family::Helvetica
        }
    }

    /// The standard-14 font this family draws in, as `bold` and `italic` ask.
    pub fn std14(self, bold: bool, italic: bool) -> Std14 {
        match (self, bold, italic) {
            (Family::Helvetica, false, false) => Std14::Helvetica,
            (Family::Helvetica, true, false) => Std14::HelveticaBold,
            (Family::Helvetica, false, true) => Std14::HelveticaOblique,
            (Family::Helvetica, true, true) => Std14::HelveticaBoldOblique,
            (Family::Courier, false, false) => Std14::Courier,
            (Family::Courier, true, false) => Std14::CourierBold,
            (Family::Courier, false, true) => Std14::CourierOblique,
            (Family::Courier, true, true) => Std14::CourierBoldOblique,
            (Family::Times, false, false) => Std14::TimesRoman,
            (Family::Times, true, false) => Std14::TimesBold,
            (Family::Times, false, true) => Std14::TimesItalic,
            (Family::Times, true, true) => Std14::TimesBoldItalic,
        }
    }

    /// The PDF base font name for a face.
    pub fn base_font(self, bold: bool, italic: bool) -> &'static str {
        self.std14(bold, italic).base_font()
    }

    /// The resource name used in content streams and `/DA` strings (Acrobat's conventions).
    pub fn resource_name(self, bold: bool, italic: bool) -> &'static str {
        match (self, bold, italic) {
            (Family::Helvetica, false, false) => "Helv",
            (Family::Helvetica, true, false) => "HeBo",
            (Family::Helvetica, false, true) => "HeOb",
            (Family::Helvetica, true, true) => "HeBO",
            (Family::Courier, false, false) => "Cour",
            (Family::Courier, true, false) => "CoBo",
            (Family::Courier, false, true) => "CoOb",
            (Family::Courier, true, true) => "CoBO",
            (Family::Times, false, false) => "TiRo",
            (Family::Times, true, false) => "TiBo",
            (Family::Times, false, true) => "TiIt",
            (Family::Times, true, true) => "TiBI",
        }
    }
}

/// A resolved face: family, weight, posture, size and colour.
#[derive(Clone, Debug)]
pub struct Face {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
    pub size: f64,
    pub color: [f64; 3],
    pub underline: bool,
    /// Horizontal scale of the glyphs (`fontHorizontalScale`), as a fraction: widths are
    /// measured at it and the text is written with `Tz`.
    pub h_scale: f64,
    /// What the form embeds of the typeface, if anything.
    pub own: Option<Arc<OwnFace>>,
}

impl PartialEq for Face {
    fn eq(&self, other: &Self) -> bool {
        let own = |f: &Face| f.own.as_ref().map(Arc::as_ptr);
        (self.family, self.bold, self.italic, self.underline) == (other.family, other.bold, other.italic, other.underline)
            && (self.size, self.color, self.h_scale) == (other.size, other.color, other.h_scale)
            && own(self) == own(other)
    }
}

impl Face {
    /// The face a resolved font is drawn in: the standard-14 family its typeface maps to,
    /// with its size and horizontal scale clamped to a drawable range.
    pub fn of(font: &Font) -> Face {
        Face {
            family: Family::of(&font.typeface),
            bold: font.bold,
            italic: font.italic,
            size: font.size.clamp(1.0, 300.0),
            color: font.color.0,
            underline: font.underline,
            h_scale: font.h_scale.clamp(0.01, 10.0),
            own: font.fonts.of(&font.typeface).cloned(),
        }
    }

    /// This face with what a rich-text run sets in place of its own: weight, posture,
    /// underline, size, color and horizontal scale. The family stays.
    pub fn with_run(&self, run: &Run) -> Face {
        Face {
            family: self.family,
            bold: run.bold.unwrap_or(self.bold),
            italic: run.italic.unwrap_or(self.italic),
            size: run.size.unwrap_or(self.size).clamp(1.0, 300.0),
            color: run.color.map_or(self.color, |c| c.0),
            underline: run.underline.unwrap_or(self.underline),
            h_scale: run.h_scale.unwrap_or(self.h_scale).clamp(0.01, 10.0),
            own: self.own.clone(),
        }
    }

    /// This face as designed, without a horizontal scale: field text is drawn by the forms
    /// layer, whose appearances have none, so it is measured that way too.
    pub fn unscaled(self) -> Face {
        Face { h_scale: 1.0, ..self }
    }

    /// The form's own program for this face, when it embeds one of this weight and posture.
    pub fn own_font(&self) -> Option<&Arc<DocumentFont>> {
        self.own.as_ref()?.style(self.bold, self.italic)
    }

    /// `s` split into what the form's own font draws and what is left to the standard fonts: the
    /// characters it lacks, and a letter with combining marks, which it would not place.
    fn own_runs<'a>(font: &DocumentFont, s: &'a str) -> Vec<(bool, &'a str)> {
        let mut runs: Vec<(bool, &str)> = Vec::new();
        let (mut start, mut end) = (0, 0);
        for cluster in char_clusters(s) {
            let mut chars = cluster.chars();
            let own = chars.next().is_some_and(|c| font.advance(c).is_some()) && chars.next().is_none();
            if runs.last().is_none_or(|(was, _)| *was != own) {
                start = end;
                runs.push((own, ""));
            }
            end += cluster.len();
            if let Some((_, run)) = runs.last_mut() {
                *run = s.get(start..end).unwrap_or_default();
            }
        }
        runs
    }

    /// The resource name of this face's standard font, as content streams and `/DA` strings
    /// refer to it.
    pub fn resource_name(&self) -> &'static str {
        self.family.resource_name(self.bold, self.italic)
    }

    /// Advance of `s` at this face's size: at the form's own font's widths what that draws, and
    /// the rest as the standard-14 font it is drawn in, at that font's own widths (ISO 32000-2 Annex D) and encoded as it is written, then the horizontal scale.
    /// What [`shaped_pieces`] draws from other faces is measured as they shape it.
    pub fn width(&self, s: &str) -> f64 {
        #[cfg(test)]
        MEASURED.with(|m| m.set(m.get().saturating_add(s.len() as u64)));
        match self.own_font() {
            Some(font) => {
                Self::own_runs(font, s)
                    .into_iter()
                    .map(|(own, run)| {
                        if own {
                            run.chars().filter_map(|c| font.advance(c)).sum::<f64>() * self.size * self.h_scale
                        } else {
                            self.standard_width(run)
                        }
                    })
                    .sum()
            }
            None => self.standard_width(s),
        }
    }

    /// [`Self::width`] in the standard fonts.
    fn standard_width(&self, s: &str) -> f64 {
        let std14 = self.family.std14(self.bold, self.italic);
        let standard = |t: &str, size: f64| std14.text_width(t, size);
        // With the retry of `shaped_pieces`; the runs' advances are remembered, as layout measures
        // the same letters again and again (#10396).
        let shaped = |thai: bool| shaped_text::shaped_width(s, self.size, thai, true, standard);
        shaped(true).or_else(|| shaped(false)).unwrap_or_else(|| standard(s, self.size)) * self.h_scale
    }
}

// Bytes of text measured on this thread, for tests that bound layout work.
#[cfg(test)]
thread_local! {
    pub(crate) static MEASURED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Default line height: XFA's font leading for the standard faces.
pub fn line_height(size: f64) -> f64 {
    size * 1.15
}

/// One positioned piece of text, ready to emit.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub x: f64,
    /// Baseline, top-left based (y grows downwards).
    pub baseline: f64,
    pub text: String,
    pub face: Face,
    /// Where the text links to (its run's `<a href>`), as the template writes it, shared with the
    /// link's other spans.
    pub link: Option<std::sync::Arc<str>>,
}

impl Span {
    /// This span as it is drawn: the pieces the form's own font has, and those left to the standard
    /// fonts, whose face has no font of the form's.
    fn drawn(self) -> Vec<Span> {
        let Some(font) = self.face.own_font() else { return vec![self] };
        let runs = Face::own_runs(font, &self.text);
        if runs.iter().all(|(own, _)| *own) {
            return vec![self];
        }
        let mut x = self.x;
        runs.into_iter()
            .map(|(own, text)| {
                let mut face = self.face.clone();
                if !own {
                    face.own = None;
                }
                let span = Span { x, baseline: self.baseline, text: text.to_string(), link: self.link.clone(), face };
                x += span.face.width(text);
                span
            })
            .collect()
    }
}

/// A laid-out block of text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub spans: Vec<Span>,
    /// Height used, from the top of the box.
    pub height: f64,
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    face: Face,
    width: f64,
    /// The link of the run the word came from, shared, not copied, so a long link over many
    /// words costs one address.
    link: Option<std::sync::Arc<str>>,
}

/// The width of `w` without the spaces it ends with: what it takes at the end of a line, where
/// a space is never drawn.
fn ink_width(w: &Word) -> f64 {
    let ink = w.text.trim_end_matches(' ');
    if ink.len() == w.text.len() { w.width } else { w.face.width(ink) }
}

/// Most bytes of embedded field values one text block shows, as much as a text of its own
/// holds: a value embedded over and over is expanded only so far.
pub(crate) const MAX_EMBEDDED: usize = 1 << 20;

/// The longest prefix of `s` at most `max` bytes long that ends on a character boundary.
pub fn prefix(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let end = s.char_indices().map(|(i, _)| i).take_while(|i| *i <= max).last().unwrap_or(0);
    s.get(..end).unwrap_or_default()
}

/// Break the runs of a paragraph into words (spaces stay attached to the word before them).
/// Embedded values take from `embed_left` bytes and are cut when it runs out; `embed` is asked
/// for at most that many bytes of each.
fn words(runs: &[Run], base: &Face, embed: &dyn Fn(&str, usize) -> String, embed_left: &mut usize) -> Vec<Word> {
    let mut out = Vec::new();
    for run in runs {
        let face = base.with_run(run);
        let text: String = match &run.embed {
            Some(_) if *embed_left == 0 => String::new(),
            Some(id) => {
                let mut v = embed(id, *embed_left);
                if v.len() > *embed_left {
                    v = prefix(&v, *embed_left).to_string();
                }
                *embed_left = embed_left.saturating_sub(v.len());
                v
            }
            None => run
                .text
                .chars()
                .filter_map(|c| match c {
                    '\r' | '\n' | '\t' | '\u{2028}' | '\u{2029}' | '\u{2009}' | '\u{202F}' | '\u{3000}' => Some(' '),
                    '\u{00AD}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => None,
                    '\u{2010}'..='\u{2013}' => Some('-'),
                    '\u{2018}' | '\u{2019}' => Some('\''),
                    _ => Some(c),
                })
                .collect(),
        };
        let mut cur = String::new();
        for ch in text.chars() {
            cur.push(ch);
            if ch == ' ' {
                let width = face.width(&cur);
                out.push(Word { text: std::mem::take(&mut cur), face: face.clone(), width, link: run.link.clone() });
            }
        }
        if !cur.is_empty() {
            let width = face.width(&cur);
            out.push(Word { text: cur, face, width, link: run.link.clone() });
        }
    }
    out
}

/// Lay `rich` out inside `rect` with `para` and `base` face. `embed` resolves embedded fields to
/// their text. Returns the spans (absolute coordinates) and the height the text takes.
pub fn layout(rich: &RichText, rect: Rect, para: &Para, base: &Face, embed: &dyn Fn(&str, usize) -> String) -> Block {
    struct Line {
        words: Vec<Word>,
        width: f64,
        size: f64,
        first: bool,
    }
    // Every paragraph's words first (the hang depends on the widest glyph), in order, so
    // embedded fields share one text budget as they did paragraph by paragraph.
    let mut embed_left = MAX_EMBEDDED;
    let paragraphs: Vec<Vec<Word>> = rich.paragraphs.iter().map(|p| words(&p.runs, base, embed, &mut embed_left)).collect();
    // A negative textIndent is a hanging indent: the first line starts left of the others. It
    // never starts left of the box, so the others move in to make room, as other viewers lay
    // such labels out; never so far that a line after the first has no room for the widest
    // glyph, however wide the hang.
    let widest = paragraphs.iter().flatten().map(widest_glyph).fold(1.0, f64::max);
    let hang = (-para.text_indent).min((rect.w - para.margin_right - widest).max(0.0));
    let (margin_left, first_indent) = indents(para, hang);
    let avail = (rect.w - margin_left - para.margin_right).max(1.0);
    let mut lines: Vec<(Line, Option<HAlign>)> = Vec::new();
    let mut total = 0.0;
    for (pi, (p, ws)) in rich.paragraphs.iter().zip(paragraphs).enumerate() {
        let mut line = Line { words: Vec::new(), width: 0.0, size: base.size, first: true };
        let mut first_in_para = true;
        let indent = |first: bool| if first { first_indent } else { 0.0 };
        for w in ws {
            // A word fits when what it draws does: the spaces after it would end the line. Spaces
            // alone draw nothing, so they always stay on the line (keeping their width, so a word
            // after them still starts past them).
            let ink = ink_width(&w);
            let blank = w.text.trim_end_matches(' ').is_empty();
            let fits = blank || line.width + ink <= avail - indent(line.first) || line.words.is_empty() && ink <= avail - indent(line.first);
            if !fits && !line.words.is_empty() {
                let done = std::mem::replace(&mut line, Line { words: Vec::new(), width: 0.0, size: base.size, first: false });
                lines.push((done, p.h_align));
            }
            if ink > avail - indent(line.first) && line.words.is_empty() {
                // A word longer than a line: break it by character, a combining mark or Thai
                // vowel or tone mark staying on its letter. A piece is measured as it is drawn:
                // letters shaped together are kerned, so their own widths don't add up to it.
                let mut rest = w.text.as_str();
                loop {
                    let (piece, tail) = rest.split_at(fitting_prefix(&w.face, rest, avail - indent(line.first)));
                    let width = w.face.width(piece);
                    line.size = line.size.max(w.face.size);
                    line.width += width;
                    line.words.push(Word { text: piece.to_string(), face: w.face.clone(), width, link: w.link.clone() });
                    rest = tail;
                    if rest.is_empty() {
                        break;
                    }
                    let done = std::mem::replace(&mut line, Line { words: Vec::new(), width: 0.0, size: base.size, first: false });
                    lines.push((done, p.h_align));
                }
                first_in_para = false;
                continue;
            }
            line.size = line.size.max(w.face.size);
            line.width += w.width;
            line.words.push(w);
            first_in_para = false;
        }
        if !line.words.is_empty() || first_in_para && pi + 1 < rich.paragraphs.len() {
            lines.push((line, p.h_align));
        }
        total += para.space_above + para.space_below;
    }
    let heights: Vec<f64> = lines.iter().map(|(l, _)| para.line_height.unwrap_or_else(|| line_height(l.size))).collect();
    total += heights.iter().sum::<f64>();
    let start_y = match para.v_align {
        crate::model::VAlign::Top => rect.y,
        crate::model::VAlign::Middle => rect.y + ((rect.h - total) / 2.0).max(0.0),
        crate::model::VAlign::Bottom => rect.y + (rect.h - total).max(0.0),
    };
    let mut spans = Vec::new();
    let mut y = start_y + para.space_above;
    for ((line, align), lh) in lines.into_iter().zip(heights) {
        let indent = if line.first { first_indent } else { 0.0 };
        // Trailing spaces don't count for alignment: those of the last word with ink, and any
        // words of spaces alone after it.
        let mut trailing = 0.0;
        for w in line.words.iter().rev() {
            let ink = ink_width(w);
            trailing += w.width - ink;
            if !w.text.trim_end_matches(' ').is_empty() {
                break;
            }
        }
        let used = (line.width - trailing).max(0.0);
        let mut x = rect.x + margin_left + indent;
        x += match align.unwrap_or(para.h_align) {
            HAlign::Left | HAlign::Justify => 0.0,
            HAlign::Center => ((avail - indent - used) / 2.0).max(0.0),
            HAlign::Right => (avail - indent - used).max(0.0),
        };
        // Baseline: ascent sits about 0.8 of the size below the line top for these faces.
        let baseline = y + lh - (lh - line.size * 0.8).max(0.0) / 2.0 - line.size * 0.08;
        // Words of one face and one link make one span, so a link's text is a span of its own.
        let mut run: Option<Span> = None;
        for w in line.words {
            match &mut run {
                Some(s) if s.face == w.face && s.link == w.link => s.text.push_str(&w.text),
                _ => {
                    if let Some(s) = run.take() {
                        x += s.face.width(&s.text);
                        spans.extend(s.drawn());
                    }
                    run = Some(Span { x, baseline, text: w.text, face: w.face, link: w.link });
                }
            }
        }
        if let Some(s) = run.take() {
            spans.extend(s.drawn());
        }
        y += lh;
    }
    Block { spans, height: total }
}

/// The width `rich` takes with no line wrapped (its longest paragraph, with the paragraph's
/// margins and first-line indent): how wide a box without an explicit width grows.
pub fn natural_width(rich: &RichText, para: &Para, base: &Face, embed: &dyn Fn(&str, usize) -> String) -> f64 {
    // Unwrapped, every line is a paragraph's first line; the hang is as wide as asked, since the
    // box will be as wide as this.
    let (margin_left, first_indent) = indents(para, -para.text_indent);
    let mut embed_left = MAX_EMBEDDED;
    let widest =
        rich.paragraphs.iter().map(|p| words(&p.runs, base, embed, &mut embed_left).iter().map(|w| w.width).sum::<f64>()).fold(0.0, f64::max);
    (margin_left + first_indent + widest + para.margin_right).max(0.0)
}

/// The width of the widest glyph `w` draws (spaces draw nothing).
fn widest_glyph(w: &Word) -> f64 {
    char_clusters(&w.text).filter(|c| *c != " ").map(|c| w.face.width(c)).fold(0.0, f64::max)
}

/// The length in bytes of the longest start of `s`, in whole [`char_clusters`], that is at most
/// `room` wide; its first cluster at least, however wide. The clusters' own widths add up to
/// about where that is, and lengths ever further from there are measured until it is passed: a
/// line measures a few times its own text, not every start of it.
fn fitting_prefix(face: &Face, s: &str, room: f64) -> usize {
    let mut clusters = char_clusters(s).scan(0_usize, |end, c| {
        *end = end.saturating_add(c.len());
        Some(*end)
    });
    // The ends of the clusters looked at so far. The first `fit` of them fit, the first `over` don't.
    let mut ends: Vec<usize> = Vec::new();
    let mut sum = 0.0;
    for end in clusters.by_ref() {
        sum += face.width(s.get(ends.last().copied().unwrap_or(0)..end).unwrap_or_default());
        ends.push(end);
        if sum > room {
            break;
        }
    }
    let end_of = |ends: &[usize], n: usize| ends.get(n.saturating_sub(1)).copied().unwrap_or(s.len());
    let fits = |ends: &[usize], n: usize| s.get(..end_of(ends, n)).is_some_and(|piece| face.width(piece) <= room);
    let mut fit = if sum > room { ends.len().saturating_sub(1) } else { ends.len() }.max(1);
    let mut over;
    let mut step = 1_usize;
    if fit == 1 || fits(&ends, fit) {
        loop {
            over = fit.saturating_add(step);
            ends.extend(clusters.by_ref().take(over.saturating_sub(ends.len())));
            over = over.min(ends.len());
            if over <= fit {
                return end_of(&ends, fit);
            }
            if !fits(&ends, over) {
                break;
            }
            fit = over;
            step = step.saturating_mul(2);
        }
    } else {
        loop {
            over = fit;
            fit = fit.saturating_sub(step).max(1);
            if fit == 1 || fits(&ends, fit) {
                break;
            }
            step = step.saturating_mul(2);
        }
    }
    while over.saturating_sub(fit) > 1 {
        let mid = fit.midpoint(over);
        if fits(&ends, mid) {
            fit = mid;
        } else {
            over = mid;
        }
    }
    end_of(&ends, fit)
}

/// `s` split where a line may break inside a word: before each character but a combining mark or
/// Thai vowel or tone mark drawn on the letter before it ([`shaped_text::joins_previous`]), and
/// not after a Thai leading vowel (U+0E40..U+0E44), which is written before its consonant.
fn char_clusters(s: &str) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        let mut chars = rest.char_indices().peekable();
        // Leading vowels stay with the consonant that follows them.
        while chars.next_if(|(_, c)| matches!(u32::from(*c), 0x0E40..=0x0E44)).is_some() {}
        if rest.is_empty() {
            return None;
        }
        chars.next();
        let end = chars.find(|(_, c)| !shaped_text::joins_previous(*c)).map_or(rest.len(), |(i, _)| i);
        let (cluster, tail) = rest.split_at(end);
        rest = tail;
        Some(cluster)
    })
}

/// The left margin of a paragraph's lines and where its first line starts from them, for a
/// hanging indent of `hang` (the negative textIndent, as far as the box allows): the first line
/// never starts left of the box, so the other lines move in to make room.
/// Without a negative textIndent the margins are as given (a negative marginLeft still moves
/// every line left) and the first line's indent is the textIndent, at least 0.
fn indents(para: &Para, hang: f64) -> (f64, f64) {
    if para.text_indent >= 0.0 || para.text_indent.is_nan() {
        return (para.margin_left, para.text_indent.max(0.0));
    }
    let margin_left = para.margin_left.max(hang);
    (margin_left, para.text_indent.max(-margin_left))
}

/// Height `rich` needs at `width` (for boxes without an explicit height).
pub fn measure_height(rich: &RichText, width: f64, para: &Para, base: &Face, embed: &dyn Fn(&str, usize) -> String) -> f64 {
    let p = Para { v_align: crate::model::VAlign::Top, ..para.clone() };
    layout(rich, Rect::new(0.0, 0.0, width.max(1.0), 0.0), &p, base, embed).height
}

/// Plain text as rich text (paragraphs split on line breaks; a carriage return and line feed
/// together are one break, as form data often holds them).
pub fn plain(text: &str) -> RichText {
    RichText {
        paragraphs: text
            .replace("\r\n", "\n")
            .split(['\n', '\r', '\u{2028}', '\u{2029}'])
            .map(|l| crate::model::Paragraph { runs: vec![Run { text: l.to_string(), ..Run::default() }], h_align: None })
            .collect(),
    }
}

#[test]
fn fallback_metrics_preserve_columns_and_serif_wrapping() {
    let face = |name: &str| Face::of(&Font { typeface: name.into(), ..Font::default() });
    let height = |name: &str, width| measure_height(&plain("iiii iiii"), width, &Para::default(), &face(name), &|_, _| String::new());
    let sans = face("Arial");
    let fixed = face("Courier");
    let width = (sans.width("iiii iiii") + fixed.width("iiii iiii")) / 2.0;
    for name in ["Consolas", "Lucida Console", "Menlo-Bold", "SourceCodePro-Regular"] {
        assert_eq!(face(name).width("iiii"), face(name).width("WWWW"), "{name}");
        assert!(height(name, width) > height("Arial", width), "{name}");
    }
    let serif_width = (sans.width("iiii iiii") + face("Times").width("iiii iiii")) / 2.0;
    for name in ["Cambria", "Palatino Linotype", "Book Antiqua"] {
        assert!(height(name, serif_width) > height("sans-serif", serif_width), "{name}");
    }
}

#[test]
fn text_is_measured_as_its_shaped_pieces_are_drawn() {
    let face = Face::of(&Font::default());
    let std14 = face.family.std14(face.bold, face.italic);
    for text in ["Příliš žluťoučký kůň", "ke\u{30C}", "Жук a Γειά", "plain"] {
        let expected = match shaped_pieces(text) {
            Some(pieces) => shaped_text::pieces_width(&pieces, face.size, 0.0, |t, size| std14.text_width(t, size)),
            None => std14.text_width(text, face.size),
        };
        assert_eq!(face.width(text).to_bits(), (expected * face.h_scale).to_bits(), "{text}");
    }
}

/// A word longer than its line breaks where the letters drawn on the line end: kerning makes
/// `ГАГАТУ` narrower than its letters on their own, and `řř` wider.
#[test]
fn a_broken_word_fills_its_lines_as_it_is_drawn() {
    let face = Face::of(&Font { size: 20.0, ..Font::default() });
    for (letters, width) in [("ГАТУ", 90.0), ("ΑΥ", 90.0), ("ř", 86.4), ("ř", 90.0), ("m", 90.0), ("e\u{30C}", 90.0), ("W", 5.0)] {
        let word = letters.repeat(24);
        let block = layout(&plain(&word), Rect { x: 0.0, y: 0.0, w: width, h: 500.0 }, &Para::default(), &face, &|_, _| String::new());
        let lines: Vec<&str> = block.spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(lines.concat(), word);
        assert!(lines.len() > 1, "{letters}");
        for pair in lines.windows(2) {
            let [line, next] = pair else { continue };
            let one = char_clusters(line).count() == 1;
            assert!(one || face.width(line) <= width, "{line} is {} wide in {width}", face.width(line));
            let more = format!("{line}{}", char_clusters(next).next().unwrap());
            assert!(face.width(&more) > width, "{more} fits in {width}");
        }
    }
}
