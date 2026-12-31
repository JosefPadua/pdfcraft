//! A decimal field of an XFA form shows its number as the form's language writes it, and keeps it as the data holds it.

use std::sync::Arc;

use pdfcraft_cos::{Document, Object};
use pdfcraft_engine::{Edit, FieldValue, Session};

const LOCALES: &str = r#"<localeSet xmlns="http://www.xfa.org/schema/xfa-locale-set/2.7/"><locale name="cs_CZ">
 <numberPatterns><numberPattern name="numeric">z,zz9.zz</numberPattern></numberPatterns>
 <numberSymbols><numberSymbol name="decimal">,</numberSymbol><numberSymbol name="grouping">&#160;</numberSymbol><numberSymbol name="minus">-</numberSymbol></numberSymbols>
</locale></localeSet>"#;

fn form(locales: &str) -> Arc<Vec<u8>> {
    let xdp = format!(
        r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb" locale="cs_CZ">
 <pageSet><pageArea name="p"><contentArea x="36pt" y="36pt" w="540pt" h="720pt"/><medium short="612pt" long="792pt"/></pageArea></pageSet>
 <field name="amount" w="300pt" h="20pt"><ui><numericEdit/></ui><value><decimal leadDigits="8"/></value></field>
 <field name="year" w="300pt" h="20pt"><ui><numericEdit/></ui><value><integer/></value></field>
 <field name="code" w="300pt" h="20pt"><ui><textEdit/></ui></field>
</subform></template>
<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form><amount>15000.00</amount><year>2026</year><code>15000</code></form></xfa:data></xfa:datasets>
{locales}</xdp:xdp>"#
    );
    Arc::new(pdfcraft_xfa::fixtures::shell(&xdp))
}

/// The value the field called `name` holds, and whether its look draws `text`.
fn draws(bytes: &Arc<Vec<u8>>, name: &str, text: &str) -> (String, bool) {
    let doc = Document::open(bytes.clone()).expect("opens");
    let field = pdfcraft_forms::fields(&doc).into_iter().find(|f| f.name.starts_with(name)).expect("the field");
    let widget = doc.get(field.widgets[0].obj);
    let looks = widget.as_dict().and_then(|w| w.get(b"AP")).map(|ap| doc.resolve(ap)).expect("a look");
    let normal = doc.resolve(looks.as_dict().and_then(|a| a.get(b"N")).expect("a normal look"));
    let Object::Stream(s) = &*normal else { panic!("one look") };
    let drawn = String::from_utf8_lossy(&s.decoded().expect("decodes")).into_owned();
    (field.value.concat(), drawn.contains(&format!("({text})")))
}

#[test]
fn a_decimal_field_shows_its_number_as_the_forms_language_writes_it() {
    let mut s = Session::new();
    let id = s.open("form.pdf", None, form(LOCALES), None).expect("opens");
    let bytes = s.get(id).expect("the document").bytes.clone();
    assert_eq!(draws(&bytes, "amount", "15 000"), ("15000.00".into(), true));
    assert_eq!(draws(&bytes, "year", "2026"), ("2026".into(), true), "a whole number, such as a year, stays");
    assert_eq!(draws(&bytes, "code", "15000"), ("15000".into(), true), "text stays");

    let name = s.get(id).expect("the document").form.iter().find(|f| f.name.starts_with("amount")).expect("the field").name.clone();
    s.apply(id, Edit::SetFieldValue { name, value: FieldValue::Text("1234567,5".into()) }).expect("the value is set");
    let saved = s.save_bytes(id).expect("saves");
    assert_eq!(draws(&saved, "amount", "1 234 567,5"), ("1234567.5".into(), true));
    let packets = pdfcraft_xfa::read_packets(&Document::open(saved).expect("opens")).expect("reads").expect("a form");
    assert!(packets.xdp.contains(">1234567.5<"), "the data holds the number as data does");
}

#[test]
fn without_the_languages_symbols_a_number_shows_as_it_is_kept() {
    let mut s = Session::new();
    let id = s.open("form.pdf", None, form(""), None).expect("opens");
    let bytes = s.get(id).expect("the document").bytes.clone();
    assert_eq!(draws(&bytes, "amount", "15000.00"), ("15000.00".into(), true));
}
