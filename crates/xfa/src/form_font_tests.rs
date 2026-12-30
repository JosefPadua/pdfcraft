//! Forms that embed the fonts their template names ([`crate::form_fonts`]). The bundled Inter
//! stands in for a form's own font, under a made-up name.

use std::sync::Arc;

use pdfcraft_cos::{Dict, Document, Object, Stream};

use crate::fixtures::shell;
use crate::layout::Item;
use crate::template_of;
use crate::text::Span;

const REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");

/// A form whose caption, text and field are all in `typeface`.
fn form(typeface: &str, text: &str) -> String {
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/"><template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb">
 <pageSet><pageArea name="page"><contentArea x="0.5in" y="0.5in" w="7.5in" h="10in"/><medium short="8.5in" long="11in"/></pageArea></pageSet>
 <draw name="note" w="6in" h="0.3in"><font typeface="{typeface}" size="10pt"/><value><text>{text}</text></value></draw>
 <draw name="loud" w="6in" h="0.3in"><font typeface="{typeface}" size="10pt" weight="bold"/><value><text>{text}</text></value></draw>
 <field name="name" w="6in" h="0.3in"><font typeface="{typeface}" size="10pt"/><ui><textEdit/></ui><value><text>{text}</text></value></field>
</subform></template></xdp:xdp>"##
    )
}

/// The document around `xdp`, embedding `fonts` (a `/BaseFont` and its program) in its `/DR` as
/// simple WinAnsi fonts.
fn document(xdp: &str, fonts: &[(&str, &[u8])]) -> Document {
    let mut doc = Document::open(Arc::new(shell(xdp))).unwrap();
    let mut resources = Dict::new();
    for (base, program) in fonts {
        let file = doc.add(Object::Stream(Stream::flate(Dict::new(), program)));
        let mut descriptor = Dict::new();
        descriptor.set(b"FontName".to_vec(), Object::name(base));
        descriptor.set(b"FontFile2".to_vec(), Object::Ref(file));
        let descriptor = doc.add(Object::Dict(descriptor));
        let mut font = Dict::new();
        for (k, v) in [("Type", "Font"), ("Subtype", "TrueType"), ("BaseFont", base), ("Encoding", "WinAnsiEncoding")] {
            font.set(k.as_bytes().to_vec(), Object::name(v));
        }
        font.set(b"FontDescriptor".to_vec(), Object::Ref(descriptor));
        resources.set(base.as_bytes().to_vec(), Object::Ref(doc.add(Object::Dict(font))));
    }
    let mut dr = Dict::new();
    dr.set(b"Font".to_vec(), Object::Dict(resources));
    let root = doc.root().unwrap();
    doc.update_dict(root, |c| {
        let mut acro = c.get(b"AcroForm").and_then(Object::as_dict).cloned().unwrap();
        acro.set(b"DR".to_vec(), Object::Dict(dr));
        c.set(b"AcroForm".to_vec(), Object::Dict(acro));
    })
    .unwrap();
    doc
}

/// The text spans `doc`'s form is laid out to.
fn spans(doc: &Document) -> Vec<Span> {
    let form = crate::layout(&template_of(doc).unwrap(), None).unwrap();
    form.pages[0].items.iter().filter_map(|i| if let Item::Text(s) = i { Some(s.clone()) } else { None }).collect()
}

/// Whether `doc` embeds a font for `typeface`, regular and bold.
fn found(doc: &Document, typeface: &str) -> [bool; 2] {
    let tpl = template_of(doc).unwrap();
    [false, true].map(|bold| tpl.fonts.of(typeface).is_some_and(|f| f.style(bold, false).is_some()))
}

/// `bytes` with its OS/2 `fsType` replaced.
fn with_fs_type(bytes: &[u8], fs_type: u16) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let record = (0..usize::from(bytes[5])).map(|i| 12 + 16 * i).find(|&r| &bytes[r..r + 4] == b"OS/2").unwrap();
    let os2 = u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
    bytes[os2 + 8..os2 + 10].copy_from_slice(&fs_type.to_be_bytes());
    bytes
}

/// A typeface is looked for among the fonts the form embeds by family, weight and posture; a style
/// it doesn't embed, a font of another family, a subset, a damaged program and one whose embedding
/// flags forbid editing are not used.
#[test]
fn a_typeface_finds_the_font_the_form_embeds() {
    let xdp = form("Made Up", "Text");
    let both = document(&xdp, &[("MadeUp-Regular", REGULAR), ("MadeUp-Bold", BOLD)]);
    assert_eq!(found(&both, "Made Up"), [true; 2]);
    let tpl = template_of(&both).unwrap();
    let own = tpl.fonts.of("Made Up").unwrap();
    assert!(!Arc::ptr_eq(own.style(false, false).unwrap(), own.style(true, false).unwrap()));
    assert_eq!(found(&document(&xdp, &[("MadeUp-Regular", REGULAR)]), "Made Up"), [true, false]);
    // The typeface may be the font's own name.
    assert_eq!(found(&document(&form("MadeUp-Regular", "Text"), &[("MadeUp-Regular", REGULAR)]), "MadeUp-Regular"), [true, false]);
    let restricted = with_fs_type(REGULAR, 0x0002);
    let mut damaged = REGULAR.to_vec();
    damaged.truncate(REGULAR.len() / 50);
    for (name, program) in [
        ("Other-Regular", REGULAR),
        ("ABCDEF+MadeUp-Regular", REGULAR),
        ("MadeUp-Regular", restricted.as_slice()),
        ("MadeUp-Regular", &damaged),
        ("MadeUp-Regular", b""),
    ] {
        assert_eq!(found(&document(&xdp, &[(name, program)]), "Made Up"), [false; 2], "{name}, {} bytes", program.len());
    }
}

/// Text is measured with the form's own font, the letters its `/Encoding` leaves out too, and a
/// character the font lacks with the fonts it falls back to. A form without the font measures as
/// it did.
#[test]
fn text_is_as_wide_as_in_the_forms_font() {
    let face = |fonts: &[(&str, &[u8])]| spans(&document(&form("Made Up", "Text"), fonts))[0].face.clone();
    let (own, plain) = (face(&[("MadeUp-Regular", REGULAR)]), face(&[]));
    // Inter's advances as another reader of the program has them.
    let inter = |s: &str| pdfcraft_fonts::inter_width(s, 10.0);
    for text in ["Titul", "Příjmení a jméno"] {
        assert!((own.width(text) - inter(text)).abs() < 0.01, "{text}");
        assert!((own.width(text) - plain.width(text)).abs() > 0.1, "{text}");
    }
    let thai = "\u{0E01}";
    assert!((own.width(&format!("Titul{thai}")) - own.width("Titul") - plain.width(thai)).abs() < 1e-6);
}
