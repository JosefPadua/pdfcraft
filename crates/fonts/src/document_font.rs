//! A font program a document already embeds, for new text in that document: its glyphs reached
//! through the program's own cmap, so letters its simple-font `/Encoding` leaves out (`č` beside
//! WinAnsiEncoding) can be measured and shown. Nothing is added but the font dictionaries over the
//! same program, and only when the program's embedding flags allow editing.

use std::collections::HashMap;

use pdfcraft_cos::{DecodeBudget, Dict, Document, Object};
use skrifa::{
    FontRef, GlyphId, MetadataProvider, Tag,
    instance::{LocationRef, Size},
    raw::ps::cff::CffFontRef,
};

use crate::embedding;

/// The largest program read.
const MAX_PROGRAM: usize = 16 << 20;
/// Most characters a program may map: the maps written for it are read again for each field drawn
/// in it. The faces of forms map a few thousand at most.
const MAX_CHARACTERS: usize = 10_000;

/// A complete embedded program that can show new text.
pub struct DocumentFont {
    bytes: Vec<u8>,
    /// The reference to the program's stream.
    program: Object,
    name: String,
    /// What [`embedding::embed_existing`] writes: code `i + 1` shows entry `i`.
    mappings: Vec<(String, GlyphId)>,
    /// Each character's code and its advance in em.
    codes: HashMap<char, (u16, f64)>,
}

impl std::fmt::Debug for DocumentFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DocumentFont({}, {} characters)", self.name, self.codes.len())
    }
}

impl DocumentFont {
    /// The program font dictionary `font` embeds, decoded against `budget`. `None` when it has
    /// none that is a whole TrueType or OpenType font this can write text in: a subset (its other
    /// glyphs are gone), a bare Type 1 or CFF program, a damaged one, or one whose embedding flags
    /// don't allow editing.
    pub fn read(doc: &Document, font: &Dict, budget: &mut DecodeBudget) -> Option<Self> {
        let base = String::from_utf8_lossy(font.name(b"BaseFont")?).into_owned();
        if base.contains('+') {
            return None;
        }
        let descriptor = doc.dict(font.get(b"FontDescriptor")?)?;
        let program = descriptor.get(b"FontFile2").or_else(|| descriptor.get(b"FontFile3")).filter(|p| matches!(p, Object::Ref(_)))?.clone();
        let object = doc.resolve(&program);
        let Object::Stream(stream) = object.as_ref() else { return None };
        let bytes = budget.decode_stages_within(doc, stream, MAX_PROGRAM).ok()?;
        embedding::validate(&bytes).ok()?;
        let mappings = embedding::unicode_mappings(&bytes).ok()?;
        if mappings.is_empty() || mappings.len() > MAX_CHARACTERS {
            return None;
        }
        let sfnt = FontRef::new(&bytes).ok()?;
        // The font written numbers a CFF program's glyphs by position; a CID-keyed one is addressed
        // by the CIDs of its charset instead.
        if sfnt.table_data(Tag::new(b"CFF ")).is_some_and(|cff| CffFontRef::new(cff.as_bytes(), 0, None).map_or(true, |f| f.is_cid())) {
            return None;
        }
        let metrics = sfnt.metrics(Size::unscaled(), LocationRef::default());
        metrics.bounds?;
        let advances = sfnt.glyph_metrics(Size::unscaled(), LocationRef::default());
        let mut codes = HashMap::with_capacity(mappings.len());
        for (i, (text, glyph)) in mappings.iter().enumerate() {
            let advance = f64::from(advances.advance_width(*glyph)?) / f64::from(metrics.units_per_em);
            // As `embed_existing` accepts them.
            if !(0.0..=16.0).contains(&advance) {
                return None;
            }
            codes.insert(text.chars().next()?, (u16::try_from(i.checked_add(1)?).ok()?, advance));
        }
        let name = embedding::font_name(&base).ok()?;
        Some(DocumentFont { bytes, program, name, mappings, codes })
    }

    /// The advance of `c` in em; `None` when the program has no glyph for it.
    pub fn advance(&self, c: char) -> Option<f64> {
        self.codes.get(&c).map(|(_, advance)| *advance)
    }

    /// The string that shows `text` in the font [`Self::resource`] writes; `None` when a character
    /// is missing.
    pub fn encode(&self, text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len().saturating_mul(2));
        for c in text.chars() {
            out.extend_from_slice(&self.codes.get(&c)?.0.to_be_bytes());
        }
        Some(out)
    }

    /// The name in `fonts` of the composite font over this program, made when `fonts` doesn't have
    /// it yet. It maps every character of the program both ways, so any viewer can show, copy and
    /// search the text.
    pub fn resource(&self, doc: &mut Document, fonts: &mut Dict) -> Result<String, String> {
        embedding::embed_existing(doc, fonts, &self.bytes, &self.program, &self.name, &self.mappings)
    }
}

/// Whether `font` is a composite font over an embedded program that this crate wrote with maps both
/// ways ([`embedding`]), under resource name `name`: text can be written in it by its
/// [`crate::pdf::Metrics`].
pub fn is_written_composite(doc: &Document, name: &str, font: &Dict) -> bool {
    let program = |cid: &Dict| {
        let descriptor = doc.dict(cid.get(b"FontDescriptor")?)?;
        descriptor.get(b"FontFile2").or_else(|| descriptor.get(b"FontFile3")).cloned()
    };
    name.starts_with(embedding::RESOURCE_PREFIX)
        && font.name(b"Subtype") == Some(b"Type0")
        && font.contains(b"ToUnicode")
        && font.get(b"DescendantFonts").and_then(|d| doc.dict(doc.resolve(d).as_array()?.first()?)).and_then(|cid| program(&cid)).is_some()
}
