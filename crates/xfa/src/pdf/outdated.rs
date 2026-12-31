//! Whether a form an earlier version of PdfCraft laid out, and saved, is to be laid out again: it keeps the look that
//! version gave it, since a form with a layout is opened as it is.

use super::{AREA_KEY, Dict, Document, LAYOUT_KEY, LAYOUT_VERSION, NODE_KEY, ObjRef, Object, SOM_KEY};

/// Whether the document's layout is an earlier version's, and laying it out again loses nothing: the form isn't signed,
/// and its pages hold only what the layout wrote. A page with a comment, a field or a link someone added stays as it is.
pub fn layout_is_outdated(doc: &Document) -> bool {
    let Some(mark) = layout_mark(doc) else { return false };
    if mark.int(b"Version").unwrap_or(1) >= LAYOUT_VERSION || crate::packets::has_signature(doc) {
        return false;
    }
    let Some(pages) = page_refs(doc) else { return false };
    mark.int(b"Pages") == i64::try_from(pages.len()).ok() && pages.into_iter().all(|p| page_is_as_written(doc, p))
}

fn layout_mark(doc: &Document) -> Option<Dict> {
    let catalog = doc.get(doc.root()?);
    let acro = doc.resolve(catalog.as_dict()?.get(b"AcroForm")?);
    let mark = doc.resolve(acro.as_dict()?.get(LAYOUT_KEY)?);
    mark.as_dict().cloned()
}

/// The pages, which the layout lists directly under the root of the page tree. `None` for any other tree.
fn page_refs(doc: &Document) -> Option<Vec<ObjRef>> {
    let catalog = doc.get(doc.root()?);
    let tree = doc.resolve(catalog.as_dict()?.get(b"Pages")?);
    let kids = doc.resolve(tree.as_dict()?.get(b"Kids")?);
    kids.as_array()?.iter().map(Object::as_ref).collect()
}

/// Whether page `page` has only the entries the layout writes, one content stream, and only its fields and links.
fn page_is_as_written(doc: &Document, page: ObjRef) -> bool {
    let page = doc.get(page);
    let Some(page) = page.as_dict() else { return false };
    let written: [&[u8]; 7] = [b"Type", b"Parent", b"MediaBox", b"Resources", b"Contents", b"Annots", AREA_KEY];
    let one_stream = page.get(b"Contents").is_some_and(|c| matches!(&*doc.resolve(c), Object::Stream(_)));
    let annots = page.get(b"Annots").map(|a| doc.resolve(a));
    page.name(b"Type") == Some(b"Page".as_slice())
        && page.iter().all(|(key, _)| written.contains(&key.as_slice()))
        && one_stream
        && annots.is_none_or(|a| a.as_array().is_some_and(|a| a.iter().all(|a| annotation_is_as_written(doc, a))))
}

fn annotation_is_as_written(doc: &Document, annotation: &Object) -> bool {
    let annotation = doc.resolve(annotation);
    let Some(d) = annotation.as_dict() else { return false };
    let generated = |d: &Dict| d.contains(SOM_KEY) || d.contains(NODE_KEY);
    match d.name(b"Subtype") {
        Some(b"Widget") => generated(d) || d.get(b"Parent").is_some_and(|p| doc.resolve(p).as_dict().is_some_and(generated)),
        // A link over the form's own text: exactly the entries the layout writes for one.
        Some(b"Link") => {
            let written: [&[u8]; 7] = [b"Type", b"Subtype", b"Rect", b"P", b"F", b"Border", b"A"];
            d.iter().count() == written.len() && written.iter().all(|k| d.contains(k)) && d.int(b"F") == Some(4)
        }
        _ => false,
    }
}
