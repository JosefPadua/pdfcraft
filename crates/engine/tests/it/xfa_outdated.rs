//! A dynamic XFA form an earlier version laid out and saved is laid out again on opening, when that loses nothing.

use std::sync::Arc;

use pdfcraft_cos::{Dict, Document, ObjRef, Object, SaveOptions, Stream, write_full};
use pdfcraft_engine::{Edit, FieldValue, Session};

const OLD_LOOK: &[u8] = b"% an earlier version's look\n";

fn page(doc: &Document) -> ObjRef {
    let catalog = doc.get(doc.root().expect("a catalog"));
    let tree = doc.dict(catalog.as_dict().and_then(|c| c.get(b"Pages")).expect("pages")).expect("a page tree");
    let kids = doc.resolve(tree.get(b"Kids").expect("kids"));
    kids.as_array().and_then(|k| k.first()).and_then(Object::as_ref).expect("a page")
}

fn has_old_look(bytes: &[u8]) -> bool {
    let doc = Document::open(Arc::new(bytes.to_vec())).expect("opens");
    let contents = doc.get(page(&doc)).as_dict().and_then(|p| p.get(b"Contents")).map(|c| doc.resolve(c)).expect("contents");
    let Object::Stream(s) = &*contents else { panic!("one content stream") };
    s.decoded().expect("decodes") == OLD_LOOK
}

/// A form filled in and saved, then given an earlier version's page and layout mark. `change` edits the document further.
fn saved_before(change: impl FnOnce(&mut Document)) -> Arc<Vec<u8>> {
    let xdp = r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb">
 <pageSet><pageArea name="p"><contentArea x="36pt" y="36pt" w="540pt" h="720pt"/><medium short="612pt" long="792pt"/></pageArea></pageSet>
 <field name="who" w="300pt" h="20pt"><ui><textEdit/></ui></field>
 <field name="seal" w="200pt" h="40pt"><ui><signature/></ui></field>
</subform></template></xdp:xdp>"#;
    let mut s = Session::new();
    let id = s.open("form.pdf", None, Arc::new(pdfcraft_xfa::fixtures::shell(xdp)), None).expect("opens");
    let name = s.get(id).expect("the document").form.iter().find(|f| f.name.starts_with("who")).expect("the field").name.clone();
    s.apply(id, Edit::SetFieldValue { name, value: FieldValue::Text("Ada".into()) }).expect("the value is set");
    let mut doc = Document::open(s.save_bytes(id).expect("saves")).expect("the saved form opens");
    let look = doc.add(Object::Stream(Stream::flate(Dict::new(), OLD_LOOK)));
    let first = page(&doc);
    doc.update_dict(first, |p| p.set(b"Contents".to_vec(), Object::Ref(look))).expect("the page is a dictionary");
    with_mark(&mut doc, |mark| {
        mark.remove(b"Version").expect("the layout notes its version");
    });
    change(&mut doc);
    Arc::new(write_full(&doc, &SaveOptions::default()).expect("saves"))
}

fn with_mark(doc: &mut Document, change: impl FnOnce(&mut Dict)) {
    let root = doc.root().expect("a catalog");
    let form = doc.get(root).as_dict().and_then(|c| c.get(b"AcroForm")).cloned().expect("a form");
    let mut acro = doc.dict(&form).expect("a dictionary");
    let mut mark = doc.dict(acro.get(pdfcraft_xfa::LAYOUT_KEY).expect("a layout")).expect("a dictionary");
    change(&mut mark);
    acro.set(pdfcraft_xfa::LAYOUT_KEY.to_vec(), Object::Dict(mark));
    doc.update_dict(root, |c| c.set(b"AcroForm".to_vec(), Object::Dict(acro))).expect("the catalog is a dictionary");
}

/// The form as opened shows the old look, and holds the value it was saved with.
fn opened_with_old_look(bytes: Arc<Vec<u8>>) -> bool {
    assert!(has_old_look(&bytes), "the file as saved has the old look");
    let mut s = Session::new();
    let id = s.open("form.pdf", None, bytes, None).expect("opens");
    let doc = s.get(id).expect("the document");
    let who = doc.form.iter().find(|f| f.name.starts_with("who")).expect("the field");
    assert_eq!(who.value, ["Ada"], "the value stays");
    has_old_look(&doc.bytes)
}

#[test]
fn a_form_an_earlier_version_laid_out_is_laid_out_again() {
    assert!(!opened_with_old_look(saved_before(|_| {})));
}

#[test]
fn a_form_this_version_laid_out_is_opened_as_it_is() {
    let current = saved_before(|doc| with_mark(doc, |mark| mark.set(b"Version".to_vec(), Object::Int(1_000))));
    assert!(opened_with_old_look(current));
}

#[test]
fn a_page_someone_added_to_keeps_its_look() {
    let commented = saved_before(|doc| {
        let mut note = Dict::new();
        note.set(b"Type".to_vec(), Object::name("Annot"));
        note.set(b"Subtype".to_vec(), Object::name("Text"));
        note.set(b"Rect".to_vec(), Object::Array([50, 50, 70, 70].map(Object::Int).to_vec()));
        let note = doc.add(Object::Dict(note));
        let first = page(doc);
        let mut annots = doc.get(first).as_dict().and_then(|p| p.get(b"Annots")).and_then(Object::as_array).cloned().expect("annotations");
        annots.push(Object::Ref(note));
        doc.update_dict(first, |p| p.set(b"Annots".to_vec(), Object::Array(annots))).expect("the page is a dictionary");
    });
    assert!(opened_with_old_look(commented), "the comment would be lost");
    let cropped = saved_before(|doc| {
        let first = page(doc);
        let crop = Object::Array([0, 0, 300, 300].map(Object::Int).to_vec());
        doc.update_dict(first, |p| p.set(b"CropBox".to_vec(), crop)).expect("the page is a dictionary");
    });
    assert!(opened_with_old_look(cropped), "the crop would be lost");
}

#[test]
fn a_signed_form_keeps_its_look() {
    let signed = saved_before(|doc| {
        let field = pdfcraft_forms::fields(doc).into_iter().find(|f| f.kind == pdfcraft_forms::FieldKind::Signature).expect("the box");
        let mut value = Dict::new();
        value.set(b"Type".to_vec(), Object::name("Sig"));
        let value = doc.add(Object::Dict(value));
        doc.update_dict(field.obj, |d| d.set(b"V".to_vec(), Object::Ref(value))).expect("the field is a dictionary");
    });
    assert!(opened_with_old_look(signed));
}
