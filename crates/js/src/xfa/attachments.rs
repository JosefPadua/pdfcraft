//! The attached files an XFA form's scripts write (`event.target.createDataObject`, `setDataObjectContents`,
//! `removeDataObject`) and the streams they are written with (`util.streamFromString`, `util.stringFromStream`). Forms that
//! check themselves keep the result as a file in the PDF: a list of errors, or the XML to hand in.
//!
//! A script reads back only what it wrote itself: the contents of the files the document came with never enter the realm.

use std::collections::HashMap;
use std::sync::Arc;

use super::host::host;
use super::model::{MAX_LINE, XfaEffect, payload};
use super::{Attribute, Context, JsObject, JsResult, JsValue, NativeFunction, ObjectInitializer, arg, error, js_string, s, text};
use crate::DataObjectInfo;

/// What a script holds of files and streams, for the run.
#[derive(Default)]
pub(crate) struct Files {
    /// The contents the script gave attached files, by name.
    written: HashMap<String, Arc<[u8]>>,
    /// The streams it made, each with how far `read` got.
    streams: Vec<(Arc<[u8]>, usize)>,
}

/// The property holding a stream object's place in [`Files::streams`].
const STREAM: &str = "__xfa_stream";

/// Argument `at` of a call, or the member `key` when the call gives one object of named arguments.
fn named(args: &[JsValue], at: usize, key: &str, ctx: &mut Context) -> JsResult<JsValue> {
    match args.first().and_then(JsValue::as_object).filter(|o| !o.is_array() && !o.is_callable()) {
        Some(o) => o.get(boa_engine::JsString::from(key), ctx),
        None => Ok(arg(args, at)),
    }
}

/// `v` as text, `None` when it was left out.
fn optional(v: &JsValue, ctx: &mut Context) -> JsResult<Option<String>> {
    if v.is_null_or_undefined() { Ok(None) } else { text(v, ctx).map(Some) }
}

/// The attached file's name a call gives: a plain file name (any folder part is dropped, as the attachment is kept).
fn file_name(args: &[JsValue], method: &str, ctx: &mut Context) -> JsResult<String> {
    let given = named(args, 0, "cName", ctx)?;
    let given = optional(&given, ctx)?.unwrap_or_default();
    let name = given.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() {
        return Err(error(format!("{method} needs cName, the attached file's name")));
    }
    if name.chars().count() > MAX_LINE {
        return Err(error(format!("{method}: the attached file's name is too long")));
    }
    Ok(name.to_string())
}

/// The character set a call names: only UTF-8, which is also what is meant when it names none.
fn utf8_only(charset: &JsValue, ctx: &mut Context) -> JsResult<()> {
    let name = optional(charset, ctx)?.unwrap_or_default().to_ascii_lowercase();
    if matches!(name.as_str(), "" | "utf-8" | "utf8") {
        Ok(())
    } else {
        Err(error(format!("the character set {name} is not supported here, only utf-8")))
    }
}

/// A stream object over `bytes`: `read(n)` gives the next `n` bytes as hexadecimal text, as Acrobat's do.
fn stream(bytes: Arc<[u8]>, ctx: &mut Context) -> JsResult<JsValue> {
    let at = {
        let mut h = host(ctx)?.borrow_mut();
        if !h.room(bytes.len()) {
            return Err(error("the script's files are too large"));
        }
        h.files.streams.push((bytes, 0));
        h.files.streams.len() - 1
    };
    Ok(ObjectInitializer::new(ctx)
        .property(js_string!(STREAM), JsValue::from(at as f64), Attribute::empty())
        .function(NativeFunction::from_fn_ptr(read), js_string!("read"), 1)
        .build()
        .into())
}

/// The place in [`Files::streams`] of the stream object `v`.
fn stream_index(v: &JsValue, ctx: &mut Context) -> JsResult<usize> {
    let missing = || error("a stream object is needed here (util.streamFromString makes one)");
    let object: JsObject = v.as_object().ok_or_else(missing)?.clone();
    let at = object.get(js_string!(STREAM), ctx)?;
    let at = at.as_number().ok_or_else(missing)? as usize;
    if at < host(ctx)?.borrow().files.streams.len() { Ok(at) } else { Err(missing()) }
}

fn read(this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let at = stream_index(this, ctx)?;
    let wanted = arg(args, 0);
    let wanted = if wanted.is_undefined() { usize::MAX } else { wanted.to_number(ctx)?.max(0.0) as usize };
    let mut h = host(ctx)?.borrow_mut();
    let Some((bytes, from)) = h.files.streams.get(at).cloned() else { return Ok(s("")) };
    let end = from.saturating_add(wanted).min(bytes.len());
    let part = bytes.get(from..end).unwrap_or_default();
    if !h.room(part.len().saturating_mul(2)) {
        return Err(error("the script's files are too large"));
    }
    if let Some(stream) = h.files.streams.get_mut(at) {
        stream.1 = end;
    }
    let hex: String = part.iter().flat_map(|b| [b >> 4, b & 15]).filter_map(|d| char::from_digit(u32::from(d), 16)).collect();
    Ok(s(&hex))
}

/// `util.streamFromString(cString, cCharSet)`.
pub(super) fn stream_from_string(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let charset = arg(args, 1);
    utf8_only(&charset, ctx)?;
    let t = text(&arg(args, 0), ctx)?;
    stream(t.into_bytes().into(), ctx)
}

/// `util.stringFromStream(oStream, cCharSet)`: all of the stream's text.
pub(super) fn string_from_stream(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let at = stream_index(&arg(args, 0), ctx)?;
    let charset = arg(args, 1);
    utf8_only(&charset, ctx)?;
    let bytes = host(ctx)?.borrow().files.streams.get(at).map(|(b, _)| Arc::clone(b)).unwrap_or_default();
    Ok(s(&String::from_utf8_lossy(&bytes)))
}

/// Give the attached file `name` the contents `bytes`: at once for the script (`dataObjects`, `getDataObjectContents`), and
/// in the document when the script ends.
fn write(name: String, file: Option<String>, bytes: Arc<[u8]>, mime: Option<String>, ctx: &mut Context) -> JsResult<()> {
    let mut h = host(ctx)?.borrow_mut();
    let e = XfaEffect::SetAttachment { name: name.clone(), file: file.clone(), bytes: Arc::clone(&bytes), mime: mime.clone() };
    // A file that wasn't kept whole is worse than none: the script hears of it.
    if !h.reserve(&e, payload(&e)) {
        return Err(error("the script's files are too large"));
    }
    h.record(e);
    let mut items: Vec<DataObjectInfo> = h.doc.data_objects.to_vec();
    let known = items.iter().position(|d| d.name == name);
    let info = DataObjectInfo {
        name: name.clone(),
        path: file.unwrap_or_else(|| name.clone()),
        description: None,
        mime_type: mime,
        size: Some(bytes.len() as u64),
        creation_date: None,
        mod_date: None,
    };
    match known.and_then(|i| items.get_mut(i)) {
        Some(item) => *item = info,
        None => items.push(info),
    }
    h.doc.data_objects = items.into();
    h.files.written.insert(name, bytes);
    Ok(())
}

/// `createDataObject(cName, cValue, cMIMEType)`: attach a file holding the text `cValue`. A file of that name is replaced.
pub(super) fn create(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = file_name(args, "createDataObject", ctx)?;
    let value = named(args, 1, "cValue", ctx)?;
    let value = optional(&value, ctx)?.unwrap_or_default();
    let mime = named(args, 2, "cMIMEType", ctx)?;
    let mime = optional(&mime, ctx)?.filter(|m| m.len() <= MAX_LINE);
    write(name, None, value.into_bytes().into(), mime, ctx)?;
    Ok(JsValue::undefined())
}

/// `importDataObject(cName)`: attach a file the user picks, called `cName` for the form's scripts. When the user picks
/// none, nothing is attached. A script may not name the file itself (`cDIPath`).
pub(super) fn import(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = file_name(args, "importDataObject", ctx)?;
    let path = named(args, 1, "cDIPath", ctx)?;
    if optional(&path, ctx)?.is_some_and(|p| !p.is_empty()) {
        return Err(error("importDataObject: a form may not choose the file (cDIPath); the user picks it"));
    }
    let slot = crate::interaction::FileSlot::default();
    super::globals::ask(crate::interaction::Prompt::File(slot.clone()), ctx)?;
    let Some(picked) = slot.take() else { return Ok(JsValue::undefined()) };
    let file = Some(super::model::clip(picked.name)).filter(|f| !f.is_empty() && *f != name);
    write(name, file, picked.bytes, picked.mime, ctx)?;
    Ok(JsValue::undefined())
}

/// `setDataObjectContents(cName, oStream)`: replace what an attached file holds.
pub(super) fn set_contents(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = file_name(args, "setDataObjectContents", ctx)?;
    let given = named(args, 1, "oStream", ctx)?;
    let at = stream_index(&given, ctx)?;
    let (bytes, mime, file) = {
        let h = host(ctx)?.borrow();
        let Some(known) = h.doc.data_objects.iter().find(|d| d.name == name) else {
            return Err(error(format!("setDataObjectContents: the document has no attached file {name}")));
        };
        (
            h.files.streams.get(at).map(|(b, _)| Arc::clone(b)).unwrap_or_default(),
            known.mime_type.clone(),
            Some(known.path.clone()).filter(|p| *p != name),
        )
    };
    write(name, file, bytes, mime, ctx)?;
    Ok(JsValue::undefined())
}

/// `getDataObjectContents(cName)`: a stream over a file this script wrote.
pub(super) fn contents(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = file_name(args, "getDataObjectContents", ctx)?;
    let (written, known) = {
        let h = host(ctx)?.borrow();
        (h.files.written.get(&name).cloned(), h.doc.data_objects.iter().any(|d| d.name == name))
    };
    match written {
        Some(bytes) => stream(bytes, ctx),
        None if known => Err(error(format!("getDataObjectContents: a script may only read a file it wrote itself, not {name}"))),
        None => Err(error(format!("getDataObjectContents: the document has no attached file {name}"))),
    }
}

/// `removeDataObject(cName)`: take an attached file out; nothing when there is none of that name (forms clear the last
/// result before writing the next).
pub(super) fn remove(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = file_name(args, "removeDataObject", ctx)?;
    let mut h = host(ctx)?.borrow_mut();
    if !h.doc.data_objects.iter().any(|d| d.name == name) {
        return Ok(JsValue::undefined());
    }
    let e = XfaEffect::RemoveAttachment { name: name.clone() };
    if h.reserve(&e, payload(&e)) {
        h.record(e);
        h.doc.data_objects = h.doc.data_objects.iter().filter(|d| d.name != name).cloned().collect();
        h.files.written.remove(&name);
    }
    Ok(JsValue::undefined())
}
