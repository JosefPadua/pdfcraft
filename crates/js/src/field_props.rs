//! Field properties beyond value and colours: the option flags of `/Ff`, alignment, rotation,
//! mark style, highlight, font, limit, default value, and the pages a field is on.

use super::host::{FieldKey, arg, charge, error, function, host, read, s, strings, text, text_bytes, value_for, write, write_each};
use super::model::{DISPLAY_HIDDEN, DISPLAY_NO_PRINT, DISPLAY_NO_VIEW, DISPLAY_VISIBLE, FieldState, FieldType};
use super::{Attribute, Context, JsArray, JsObject, JsResult, JsString, JsValue, NativeFunction, ObjectInitializer, js_string};
use boa_engine::property::PropertyDescriptor;

/// A property that is one bit of the field flags (ISO 32000-2 Tables 229, 230 and 231), with the
/// field types that have it.
struct Flag {
    name: &'static str,
    bit: u32,
    kinds: &'static [FieldType],
}

const TEXT: &[FieldType] = &[FieldType::Text];
const CHOICE: &[FieldType] = &[FieldType::ComboBox, FieldType::ListBox];

const FLAGS: [Flag; 11] = [
    Flag { name: "multiline", bit: 1 << 12, kinds: TEXT },
    Flag { name: "password", bit: 1 << 13, kinds: TEXT },
    Flag { name: "editable", bit: 1 << 18, kinds: &[FieldType::ComboBox] },
    Flag { name: "fileSelect", bit: 1 << 20, kinds: TEXT },
    Flag { name: "multipleSelection", bit: 1 << 21, kinds: &[FieldType::ListBox] },
    Flag { name: "doNotSpellCheck", bit: 1 << 22, kinds: &[FieldType::Text, FieldType::ComboBox] },
    Flag { name: "doNotScroll", bit: 1 << 23, kinds: TEXT },
    Flag { name: "comb", bit: 1 << 24, kinds: TEXT },
    Flag { name: "richText", bit: 1 << 25, kinds: TEXT },
    Flag { name: "radiosInUnison", bit: 1 << 25, kinds: &[FieldType::RadioButton] },
    Flag { name: "commitOnSelChange", bit: 1 << 26, kinds: CHOICE },
];

/// Longest `charLimit` a script may set.
const MAX_CHAR_LIMIT: f64 = 32_767.0;

type Capture = (FieldKey, u32);
type Accessor = fn(&JsValue, &[JsValue], &Capture, &mut Context) -> JsResult<JsValue>;

fn flag_get(_: &JsValue, _: &[JsValue], (key, i): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let f = read(c, key)?;
    let on = FLAGS.get(*i as usize).filter(|flag| flag.kinds.contains(&f.kind)).map(|flag| f.flags & flag.bit != 0);
    Ok(on.map_or_else(JsValue::undefined, JsValue::from))
}
fn flag_set(_: &JsValue, args: &[JsValue], (key, i): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let on = arg(args, 0).to_boolean();
    let f = read(c, key)?;
    let Some(flag) = FLAGS.get(*i as usize) else { return Ok(JsValue::undefined()) };
    if !flag.kinds.contains(&f.kind) {
        return Err(error(format!("{} has no {} property: it is a {}", f.name, flag.name, f.kind.name())));
    }
    write(c, key, |f| if on { f.flags |= flag.bit } else { f.flags &= !flag.bit })?;
    Ok(JsValue::undefined())
}

/// The field, refused with `what` unless its type is one of `kinds`.
fn of_kind(c: &Context, key: &FieldKey, kinds: &[FieldType], what: &str) -> JsResult<FieldState> {
    let f = read(c, key)?;
    if kinds.contains(&f.kind) { Ok(f) } else { Err(error(format!("{} has no {what} property: it is a {}", f.name, f.kind.name()))) }
}
/// `value` as one of the names in `names`.
fn one_of(value: &JsValue, names: &[&'static str], what: &str, c: &mut Context) -> JsResult<&'static str> {
    let v = text(value, c)?;
    names.iter().find(|n| **n == v).copied().ok_or_else(|| error(format!("{what} must be one of {}", names.join(", "))))
}

fn char_limit_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(read(c, key)?.char_limit.unwrap_or(0) as f64))
}
/// `charLimit = n`; 0 takes the limit away.
fn char_limit_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let n = arg(args, 0).to_number(c)?;
    if !n.is_finite() || !(0.0..=MAX_CHAR_LIMIT).contains(&n) {
        return Err(error(format!("charLimit must be between 0 and {MAX_CHAR_LIMIT}")));
    }
    of_kind(c, key, TEXT, "charLimit")?;
    write(c, key, |f| f.char_limit = (n >= 1.0).then_some(n as usize))?;
    Ok(JsValue::undefined())
}

fn default_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    Ok(s(&read(c, key)?.default.first().cloned().unwrap_or_default()))
}
fn default_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let values = strings(&arg(args, 0), c)?;
    let f = read(c, key)?;
    if matches!(f.kind, FieldType::Button | FieldType::Signature) {
        return Err(error(format!("{} has no defaultValue property: it is a {}", f.name, f.kind.name())));
    }
    let values: Vec<String> = value_for(f.kind, values).into_iter().take(1).filter(|v| !v.is_empty()).collect();
    charge(c, key, |f| text_bytes(&f.default), text_bytes(&values))?;
    write(c, key, |f| {
        f.default = values;
        f.default_known = true;
    })?;
    Ok(JsValue::undefined())
}

const ALIGNMENTS: [&str; 3] = ["left", "center", "right"];
fn alignment_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let f = read(c, key)?;
    let name = (f.kind == FieldType::Text).then(|| usize::try_from(f.alignment).ok().and_then(|i| ALIGNMENTS.get(i)).unwrap_or(&"left"));
    Ok(name.map_or_else(JsValue::undefined, |n| s(n)))
}
fn alignment_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let v = one_of(&arg(args, 0), &ALIGNMENTS, "alignment", c)?;
    of_kind(c, key, TEXT, "alignment")?;
    let q = ALIGNMENTS.iter().position(|a| *a == v).unwrap_or(0) as i64;
    write(c, key, |f| f.alignment = q)?;
    Ok(JsValue::undefined())
}

fn rotation_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(read(c, key)?.rotation as f64))
}
fn rotation_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let n = arg(args, 0).to_number(c)?;
    let turned = [0i64, 90, 180, 270].into_iter().find(|r| *r as f64 == n).ok_or_else(|| error("rotation must be 0, 90, 180 or 270"))?;
    write_each(c, key, |f| f.rotation = turned)?;
    Ok(JsValue::undefined())
}

const MARKS: [&str; 6] = ["check", "cross", "diamond", "circle", "star", "square"];
const MARKED: &[FieldType] = &[FieldType::CheckBox, FieldType::RadioButton];
fn style_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let f = read(c, key)?;
    Ok(if MARKED.contains(&f.kind) { s(&f.mark_style) } else { JsValue::undefined() })
}
fn style_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let v = one_of(&arg(args, 0), &MARKS, "style", c)?;
    of_kind(c, key, MARKED, "style")?;
    write(c, key, |f| f.mark_style = v.into())?;
    Ok(JsValue::undefined())
}

const HIGHLIGHTS: [&str; 4] = ["none", "invert", "outline", "push"];
fn highlight_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let f = read(c, key)?;
    Ok(if f.kind == FieldType::Button { s(&f.highlight) } else { JsValue::undefined() })
}
fn highlight_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let v = one_of(&arg(args, 0), &HIGHLIGHTS, "highlight", c)?;
    of_kind(c, key, &[FieldType::Button], "highlight")?;
    write(c, key, |f| f.highlight = v.into())?;
    Ok(JsValue::undefined())
}

fn text_font_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    Ok(s(&read(c, key)?.text_font))
}
/// `textFont = name`. Fields are drawn in Helvetica, Times or Courier, so a bold or italic face
/// takes its family, and any other font is refused.
fn text_font_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let v = text(&arg(args, 0), c)?;
    let family = [("Helvetica", "Helvetica"), ("Times", "Times-Roman"), ("Courier", "Courier")]
        .into_iter()
        .find(|(family, _)| v == *family || v.strip_prefix(family).is_some_and(|rest| rest.starts_with('-')))
        .ok_or_else(|| error("textFont must be a Helvetica, Times or Courier font"))?
        .1;
    write(c, key, |f| f.text_font = family.into())?;
    Ok(JsValue::undefined())
}

fn print_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(matches!(read(c, key)?.display, DISPLAY_VISIBLE | DISPLAY_NO_VIEW)))
}
/// `print = false` keeps the field off paper and its place on screen as it is.
fn print_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let on = arg(args, 0).to_boolean();
    write_each(c, key, |f| {
        f.display = match (on, f.display) {
            (true, DISPLAY_NO_PRINT) => DISPLAY_VISIBLE,
            (true, DISPLAY_HIDDEN) => DISPLAY_NO_VIEW,
            (false, DISPLAY_VISIBLE) => DISPLAY_NO_PRINT,
            (false, DISPLAY_NO_VIEW) => DISPLAY_HIDDEN,
            (_, same) => same,
        }
    })?;
    Ok(JsValue::undefined())
}

/// `page`: the 0-based page of the field's widget, an array when it has several, -1 off a page.
fn page_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let pages = read(c, key)?.pages;
    Ok(match pages.as_slice() {
        [] => JsValue::from(-1),
        [one] => JsValue::from(*one as f64),
        many => JsArray::from_iter(many.iter().map(|p| JsValue::from(*p as f64)).collect::<Vec<_>>(), c).into(),
    })
}

fn indices_get(_: &JsValue, _: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let f = read(c, key)?;
    let picked: Vec<JsValue> = f.options.iter().enumerate().filter(|(_, o)| f.value.contains(&o.0)).map(|(i, _)| JsValue::from(i as f64)).collect();
    Ok(match picked.as_slice() {
        [] if matches!(f.kind, FieldType::ComboBox | FieldType::ListBox) => JsValue::from(-1),
        [one] => one.clone(),
        _ => JsArray::from_iter(picked, c).into(),
    })
}
/// `currentValueIndices = n` or an array of them: select those items; -1 selects nothing.
fn indices_set(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let given = strings(&arg(args, 0), c)?;
    let f = of_kind(c, key, CHOICE, "currentValueIndices")?;
    let mut picked = Vec::new();
    for g in given {
        let i = g.trim().parse::<f64>().map_err(|_| error("currentValueIndices needs item numbers"))?;
        if i == -1.0 {
            continue;
        }
        let item = (i >= 0.0 && i.fract() == 0.0).then(|| f.options.get(i as usize)).flatten();
        picked.push(item.ok_or_else(|| error(format!("{} has no item {g}", f.name)))?.0.clone());
    }
    if picked.len() > 1 && (f.kind == FieldType::ComboBox || f.flags & (1 << 21) == 0) {
        return Err(error(format!("{} takes one selected item", f.name)));
    }
    charge(c, key, |f| text_bytes(&f.value), text_bytes(&picked))?;
    super::host::write_value(c, key, picked)?;
    Ok(JsValue::undefined())
}

/// The export value of the widget `args` name in the check box or radio button `key`.
fn mark_of(key: &FieldKey, args: &[JsValue], what: &str, c: &mut Context) -> JsResult<(FieldState, String)> {
    let i = super::document::widget_arg(key, args, c)?;
    let f = of_kind(c, key, MARKED, what)?;
    let export = f.options.get(i).map(|o| o.0.clone()).ok_or_else(|| error(format!("{} has no widget {i}", f.name)))?;
    Ok((f, export))
}
/// `isDefaultChecked(nWidget)`: whether that widget is the one the field's default turns on.
fn is_default_checked(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let (f, export) = mark_of(key, args, "isDefaultChecked", c)?;
    Ok(JsValue::from(f.default.first() == Some(&export)))
}
/// `defaultIsChecked(nWidget, bIsDefaultChecked = true)`: make a reset turn that widget on, or
/// leave it off.
fn default_is_checked(_: &JsValue, args: &[JsValue], (key, _): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let on = args.get(1).is_none_or(|v| v.is_undefined() || v.to_boolean());
    let (f, export) = mark_of(key, args, "defaultIsChecked", c)?;
    if on != (f.default.first() == Some(&export)) {
        write(c, key, |f| {
            f.default = if on { vec![export] } else { Vec::new() };
            f.default_known = true;
        })?;
    }
    Ok(JsValue::from(true))
}

/// `getArray()`: the fields under a parent name, or the field itself.
fn get_array(_: &JsValue, _: &[JsValue], (key, group): &Capture, c: &mut Context) -> JsResult<JsValue> {
    let name = key.0.to_std_string_escaped();
    if *group == 0 {
        return Ok(JsArray::from_iter([super::document::field_object_by_id(c, &name, key.1).into()], c).into());
    }
    let prefix = format!("{name}.");
    let kids: Vec<(String, Option<u64>)> =
        host(c)?.borrow().fields.iter().filter(|f| f.name.starts_with(&prefix)).map(|f| (f.name.clone(), f.object_id)).collect();
    let kids: Vec<JsValue> = kids.into_iter().map(|(n, id)| super::document::field_object_by_id(c, &n, id).into()).collect();
    Ok(JsArray::from_iter(kids, c).into())
}

/// Give a new field object the properties of this module.
pub(crate) fn install(field: &JsObject, key: &FieldKey, ctx: &mut Context) -> JsResult<()> {
    let mut accessors: Vec<(&str, u32, Accessor, Option<Accessor>)> = vec![
        ("charLimit", 0, char_limit_get, Some(char_limit_set)),
        ("defaultValue", 0, default_get, Some(default_set)),
        ("alignment", 0, alignment_get, Some(alignment_set)),
        ("rotation", 0, rotation_get, Some(rotation_set)),
        ("style", 0, style_get, Some(style_set)),
        ("highlight", 0, highlight_get, Some(highlight_set)),
        ("textFont", 0, text_font_get, Some(text_font_set)),
        ("print", 0, print_get, Some(print_set)),
        ("page", 0, page_get, None),
        ("currentValueIndices", 0, indices_get, Some(indices_set)),
    ];
    accessors.extend(FLAGS.iter().zip(0u32..).map(|(f, i)| (f.name, i, flag_get as Accessor, Some(flag_set as Accessor))));
    for (name, i, get, set) in accessors {
        let mut property = PropertyDescriptor::builder().get(method(ctx, key, i, get)).enumerable(true).configurable(true);
        if let Some(set) = set {
            property = property.set(method(ctx, key, i, set));
        }
        field.define_property_or_throw(JsString::from(name), property.build(), ctx)?;
    }
    for (name, call) in [("defaultIsChecked", default_is_checked as Accessor), ("isDefaultChecked", is_default_checked), ("getArray", get_array)] {
        define_method(field, name, method(ctx, key, 0, call), ctx)?;
    }
    Ok(())
}

fn method(ctx: &mut Context, key: &FieldKey, i: u32, call: Accessor) -> boa_engine::object::builtins::JsFunction {
    // A function pointer is not traceable, so it stays in the closure and only data is captured.
    function(
        ctx,
        NativeFunction::from_copy_closure_with_captures(move |this, args, captured: &Capture, c| call(this, args, captured, c), (key.clone(), i)),
    )
}
fn define_method(object: &JsObject, name: &str, f: boa_engine::object::builtins::JsFunction, ctx: &mut Context) -> JsResult<()> {
    object.define_property_or_throw(JsString::from(name), PropertyDescriptor::builder().value(f).writable(true).configurable(true).build(), ctx)?;
    Ok(())
}

/// Make `field`, which stands in for the parent name `group`, list that parent's fields.
pub(crate) fn as_group(field: &JsObject, group: &str, ctx: &mut Context) -> JsResult<()> {
    let key: FieldKey = (JsString::from(group), None, 0, None);
    let list = method(ctx, &key, 1, get_array);
    define_method(field, "getArray", list, ctx)?;
    field.define_property_or_throw(
        js_string!("name"),
        PropertyDescriptor::builder().value(JsString::from(group)).writable(false).enumerable(true).configurable(true).build(),
        ctx,
    )?;
    Ok(())
}

/// The constants these properties are set with: `style`, `highlight` and `font`.
pub(crate) fn install_constants(ctx: &mut Context) -> JsResult<()> {
    let groups: [(&str, &[(&str, &str)]); 3] = [
        ("style", &[("ch", "check"), ("cr", "cross"), ("di", "diamond"), ("ci", "circle"), ("st", "star"), ("sq", "square")]),
        ("highlight", &[("n", "none"), ("i", "invert"), ("o", "outline"), ("p", "push")]),
        (
            "font",
            &[
                ("Times", "Times-Roman"),
                ("TimesB", "Times-Bold"),
                ("TimesI", "Times-Italic"),
                ("TimesBI", "Times-BoldItalic"),
                ("Helv", "Helvetica"),
                ("HelvB", "Helvetica-Bold"),
                ("HelvI", "Helvetica-Oblique"),
                ("HelvBI", "Helvetica-BoldOblique"),
                ("Cour", "Courier"),
                ("CourB", "Courier-Bold"),
                ("CourI", "Courier-Oblique"),
                ("CourBI", "Courier-BoldOblique"),
                ("Symbol", "Symbol"),
                ("ZapfD", "ZapfDingbats"),
            ],
        ),
    ];
    for (name, values) in groups {
        let mut o = ObjectInitializer::new(ctx);
        for (k, v) in values {
            o.property(JsString::from(*k), s(v), Attribute::all());
        }
        let o = o.build();
        ctx.register_global_property(JsString::from(name), o, Attribute::WRITABLE | Attribute::CONFIGURABLE)?;
    }
    Ok(())
}
