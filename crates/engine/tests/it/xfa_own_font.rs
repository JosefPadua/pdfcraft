//! An XFA form that embeds the font its fields name (XFA forms carry it in the AcroForm's `/DR`):
//! a value is written in that font, the letters its `/Encoding` leaves out too, also after it is
//! edited, saved and opened again. The bundled Inter stands in for the form's font.

use std::sync::Arc;

use pdfcraft_cos::{Dict, Document, Object, SaveOptions, Stream, write_full};
use pdfcraft_engine::{Edit, FieldValue, Session};
use pdfcraft_fonts::pdf::Metrics;

const PROGRAM: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");

fn form() -> Vec<u8> {
    let xdp = r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb">
 <pageSet><pageArea name="p"><contentArea x="36pt" y="36pt" w="540pt" h="720pt"/><medium short="612pt" long="792pt"/></pageArea></pageSet>
 <field name="who" w="300pt" h="20pt"><font typeface="Made Up" size="10pt"/><ui><textEdit/></ui><value><text>Ada</text></value></field>
</subform></template></xdp:xdp>"#;
    let mut doc = Document::open(Arc::new(pdfcraft_xfa::fixtures::shell(xdp))).expect("the shell opens");
    let file = doc.add(Object::Stream(Stream::flate(Dict::new(), PROGRAM)));
    let mut descriptor = Dict::new();
    descriptor.set(b"FontFile2".to_vec(), Object::Ref(file));
    let mut font = Dict::new();
    for (k, v) in [("Type", "Font"), ("Subtype", "TrueType"), ("BaseFont", "MadeUp-Regular"), ("Encoding", "WinAnsiEncoding")] {
        font.set(k.as_bytes().to_vec(), Object::name(v));
    }
    font.set(b"FontDescriptor".to_vec(), Object::Dict(descriptor));
    let (mut fonts, mut dr) = (Dict::new(), Dict::new());
    fonts.set(b"MadeUp-Regular".to_vec(), Object::Dict(font));
    dr.set(b"Font".to_vec(), Object::Dict(fonts));
    let root = doc.root().expect("a catalog");
    doc.update_dict(root, |c| {
        let mut acro = c.get(b"AcroForm").and_then(Object::as_dict).cloned().unwrap_or_default();
        acro.set(b"DR".to_vec(), Object::Dict(dr));
        c.set(b"AcroForm".to_vec(), Object::Dict(acro));
    })
    .expect("the catalog is a dictionary");
    write_full(&doc, &SaveOptions::default()).expect("the form saves")
}

/// The fonts the appearance of field `who` uses, and whether it shows `text` in the only one.
fn shows(bytes: &[u8], text: &str) -> (usize, bool) {
    let doc = Document::open(Arc::new(bytes.to_vec())).expect("the saved form opens");
    let field = pdfcraft_forms::fields(&doc).into_iter().find(|f| f.name.starts_with("who")).expect("the field");
    let widget = doc.dict(&Object::Ref(field.widgets[0].obj)).expect("its widget");
    let ap = doc.dict(widget.get(b"AP").expect("an appearance")).expect("a dictionary");
    let normal = doc.resolve(ap.get(b"N").expect("a normal appearance"));
    let Object::Stream(s) = &*normal else { panic!("the appearance is a stream") };
    let fonts = doc.dict(s.dict.get(b"Resources").expect("resources")).and_then(|r| doc.dict(r.get(b"Font")?)).expect("fonts");
    let (_, font) = fonts.iter().next().expect("a font");
    let font = doc.dict(font).expect("a font dictionary");
    let shown = Metrics::from_dict(&doc, &font).encode(text).map(|codes| pdfcraft_fonts::literal(&codes));
    let content = s.decoded().expect("the content decodes");
    let own = pdfcraft_fonts::pdf::embedded_sfnt(&doc, &font).is_some_and(|p| p == PROGRAM);
    (fonts.iter().count(), own && shown.is_some_and(|t| content.windows(t.len()).any(|w| w == t)))
}

#[test]
fn a_value_is_written_in_the_forms_own_font_after_an_edit_and_a_save() {
    let mut s = Session::new();
    let mut bytes = Arc::new(form());
    for text in ["Příliš žluťoučký", "Ďábelské ódy"] {
        let id = s.open("form.pdf", None, bytes, None).expect("opens");
        let name = s.get(id).expect("the document").form[0].name.clone();
        s.apply(id, Edit::SetFieldValue { name, value: FieldValue::Text(text.into()) }).expect("the value is set");
        bytes = s.save_bytes(id).expect("saves");
        assert_eq!(shows(&bytes, text), (1, true), "{text}");
    }
}
