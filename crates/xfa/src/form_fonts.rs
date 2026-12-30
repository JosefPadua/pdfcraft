//! The fonts a form brings with it. A template names its typefaces ("Myriad Pro", bold), and the
//! PDF around it often embeds them whole, in the AcroForm's `/DR`, for the fields. Those programs
//! measure and draw the form's text when one matches by family, weight and posture; a typeface
//! without one, a program that can't be used and a letter it lacks are left to the standard fonts
//! ([`crate::text`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use pdfcraft_cos::{DecodeBudget, Dict, Document, Object};
use pdfcraft_fonts::DocumentFont;

use crate::model::Template;

/// Most `/DR` fonts looked at.
const MAX_FONTS: usize = 512;
/// Most programs read, and most of their bytes in all.
const MAX_PROGRAMS: usize = 32;
const MAX_BYTES: usize = 48 << 20;

/// The form's own fonts, by the typeface as the template writes it.
#[derive(Clone, Default)]
pub struct FormFonts(Arc<BTreeMap<String, Arc<OwnFace>>>);

impl FormFonts {
    /// The form's own fonts of `typeface`.
    pub fn of(&self, typeface: &str) -> Option<&Arc<OwnFace>> {
        self.0.get(typeface)
    }
}

impl PartialEq for FormFonts {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.is_empty() && other.0.is_empty()
    }
}

impl std::fmt::Debug for FormFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// What the form embeds of one typeface.
#[derive(Debug, Default)]
pub struct OwnFace {
    /// Regular, bold, italic and bold italic.
    styles: [Option<Arc<DocumentFont>>; 4],
    /// The typeface's name itself asks for bold or italic ("MyriadPro-Bold").
    bold: bool,
    italic: bool,
}

impl OwnFace {
    /// The program of this weight and posture, when the form embeds it.
    pub fn style(&self, bold: bool, italic: bool) -> Option<&Arc<DocumentFont>> {
        self.styles.get(style_index(bold || self.bold, italic || self.italic))?.as_ref()
    }
}

fn style_index(bold: bool, italic: bool) -> usize {
    usize::from(bold) + 2 * usize::from(italic)
}

/// A font name's letters and digits, in lower case.
fn key(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// A typeface or PostScript name as its family, and whether it says bold and italic:
/// `Myriad Pro` and `MyriadPro-Regular` are one family, `MyriadPro-Semibold` another.
fn split_name(name: &str) -> (String, bool, bool) {
    let (stem, style) = name.split_once(['-', ',']).unwrap_or((name, ""));
    let stem = key(stem);
    let mut family = ["psmt", "mt", "ps"].iter().find_map(|end| stem.strip_suffix(end)).filter(|s| !s.is_empty()).unwrap_or(&stem).to_string();
    let (mut bold, mut italic) = (false, false);
    let style = key(style);
    let mut rest = style.as_str();
    while !rest.is_empty() {
        let known = ["regular", "roman", "normal", "bold", "italic", "oblique", "psmt", "mt"].iter().find_map(|w| Some((*w, rest.strip_prefix(w)?)));
        let (word, tail) = known.or_else(|| Some(("italic", rest.strip_prefix("it")?))).unwrap_or(("", ""));
        match word {
            "bold" => bold = true,
            "italic" | "oblique" => italic = true,
            // A weight or width of its own ("Semibold", "Cond") is another family.
            "" => family.push_str(rest),
            _ => {}
        }
        rest = tail;
    }
    (family, bold, italic)
}

/// A `/DR` font that may be one of the template's typefaces, its program not read yet.
struct Candidate {
    font: Dict,
    full: String,
    families: [String; 2],
    bold: bool,
    italic: bool,
}

fn candidate(doc: &Document, font: &Object) -> Option<Candidate> {
    let font = doc.dict(font)?;
    let base = String::from_utf8_lossy(font.name(b"BaseFont")?).into_owned();
    let descriptor = doc.dict(font.get(b"FontDescriptor")?)?;
    let (family, bold, italic) = split_name(&base);
    // The descriptor's family doesn't tell a semibold or condensed face apart; the name does.
    let plain = split_name(base.split(['-', ',']).next().unwrap_or_default()).0 == family;
    let named = descriptor.get(b"FontFamily").map(|f| doc.resolve(f)).and_then(|f| f.as_string().map(|f| f.to_text()));
    let number = |k: &[u8]| descriptor.get(k).and_then(|v| doc.resolve(v).as_f64()).unwrap_or(0.0);
    Some(Candidate {
        full: key(&base),
        families: [family, named.filter(|_| plain).map(|f| split_name(&f).0).unwrap_or_default()],
        bold: bold || number(b"FontWeight") >= 600.0,
        italic: italic || number(b"ItalicAngle") != 0.0,
        font,
    })
}

/// Give `tpl` the fonts `doc`'s AcroForm embeds for the typefaces it names.
pub fn resolve(tpl: &mut Template, doc: &Document) {
    tpl.fonts = FormFonts(Arc::new(find(&tpl.typefaces, doc).unwrap_or_default()));
}

fn find(typefaces: &BTreeSet<String>, doc: &Document) -> Option<BTreeMap<String, Arc<OwnFace>>> {
    if typefaces.is_empty() {
        return None;
    }
    let acro = doc.dict(doc.dict(&Object::Ref(doc.root()?))?.get(b"AcroForm")?)?;
    let fonts = doc.dict(doc.dict(acro.get(b"DR")?)?.get(b"Font")?)?;
    let candidates: Vec<Candidate> = fonts.iter().take(MAX_FONTS).filter_map(|(_, f)| candidate(doc, f)).collect();
    let mut budget = DecodeBudget::new(MAX_BYTES, 0);
    let mut read: Vec<Option<Option<Arc<DocumentFont>>>> = candidates.iter().map(|_| None).collect();
    let mut left = MAX_PROGRAMS;
    let mut out = BTreeMap::new();
    for typeface in typefaces {
        let (family, bold, italic) = split_name(typeface);
        let full = key(typeface);
        if full.is_empty() {
            continue;
        }
        let in_family = |c: &Candidate, family: &String| !family.is_empty() && c.families.contains(family);
        // By family, else by the font's whole name ("Arial Bold" for `Arial-Bold`).
        let (family, bold, italic) = if candidates.iter().any(|c| in_family(c, &family)) {
            (family, bold, italic)
        } else if let Some(c) = candidates.iter().find(|c| c.full == full) {
            (c.families[0].clone(), c.bold, c.italic)
        } else {
            continue;
        };
        let mut own = OwnFace { styles: Default::default(), bold, italic };
        for (c, read) in candidates.iter().zip(&mut read).filter(|(c, _)| in_family(c, &family)) {
            let Some(slot) = own.styles.get_mut(style_index(c.bold, c.italic)).filter(|s| s.is_none()) else { continue };
            if read.is_none() && left > 0 {
                left -= 1;
                *read = Some(DocumentFont::read(doc, &c.font, &mut budget).map(Arc::new));
            }
            *slot = read.clone().flatten();
        }
        if own.styles.iter().any(Option::is_some) {
            out.insert(typeface.clone(), Arc::new(own));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::split_name;

    #[test]
    fn names_of_one_family_share_it_and_say_their_style() {
        let family = |n: &str| split_name(n).0;
        for n in ["MyriadPro-Regular", "MyriadPro-Bold", "MyriadPro-BoldIt", "MyriadPro,Italic"] {
            assert_eq!(family(n), family("Myriad Pro"), "{n}");
        }
        assert_eq!(family("TimesNewRomanPS-BoldMT"), family("Times New Roman"));
        assert_eq!(family("Arial-BoldItalicMT"), family("ArialMT"));
        assert_ne!(family("MyriadPro-Semibold"), family("Myriad Pro"));
        assert_ne!(family("MyriadPro-BoldCond"), family("Myriad Pro"));
        let style = |n: &str| (split_name(n).1, split_name(n).2);
        assert_eq!(
            [style("X-Regular"), style("X-Bold"), style("X-It"), style("X-BoldOblique")],
            [(false, false), (true, false), (false, true), (true, true)]
        );
    }
}
