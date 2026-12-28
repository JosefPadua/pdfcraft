//! Acrobat's AF functions for scripts that do more than call one of them (#8691): what the Format, Validate and Calculate
//! tabs write, called with computed arguments, under a condition or beside other code. The rules are the native ones of
//! `pdfcraft_forms::af`, which the engine hands in as [`AfRules`], so a field behaves the same whichever way it is run.
//!
//! The bridge follows storytold/pdfcraft#11044 (StrajnarFilip), extended to the keystroke, validation and helper functions.

use crate::globals::make_number;
use crate::host::{arg, error, host, s, strings, text};
use crate::model::Message;
use crate::{Context, JsArray, JsObject, JsResult, JsString, JsValue, NativeFunction, js_string};

/// A format rule as a script names it.
#[derive(Clone, Debug, PartialEq)]
pub enum AfFormat {
    Number { decimals: u8, sep: u8, neg: u8, currency: String, prepend: bool },
    Percent { decimals: u8, sep: u8 },
    DatePreset(u8),
    TimePreset(u8),
    Date(String),
    Time(String),
    Special(u8),
    Mask(String),
}

/// Bounds a value has to keep to, and why it doesn't.
type Range = fn(Option<f64>, Option<f64>, &str) -> Result<(), String>;

/// The native rules. `None` for a preset that doesn't exist.
#[derive(Clone, Copy, Debug)]
pub struct AfRules {
    /// What a field of this format shows for a value; `true` for English month and weekday names.
    pub format: fn(&AfFormat, &str, bool) -> Option<String>,
    /// What a field of this format, named so, stores for typed text, or why it refuses it.
    pub keystroke: fn(&AfFormat, &str, &str) -> Option<Result<String, String>>,
    /// Why a value is outside the bounds.
    pub range: Range,
}

impl PartialEq for AfRules {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.format, other.format)
            && std::ptr::fn_addr_eq(self.keystroke, other.keystroke)
            && std::ptr::fn_addr_eq(self.range, other.range)
    }
}

/// Longest format, mask or currency text, and longest value, in UTF-16 units.
const MAX_PATTERN: usize = 1024;
const MAX_VALUE: usize = 65_536;

fn bounded(value: &JsValue, limit: usize, ctx: &mut Context) -> JsResult<String> {
    if value.is_null() || value.is_undefined() {
        return Ok(String::new());
    }
    let text = value.to_string(ctx)?;
    if text.len() > limit { Err(error("the text given to an AF function is too long")) } else { Ok(text.to_std_string_escaped()) }
}

fn rules(ctx: &Context) -> JsResult<AfRules> {
    host(ctx)?.borrow().doc.af.ok_or_else(|| error("the AF functions are not available here"))
}

fn event(ctx: &mut Context) -> JsResult<JsObject> {
    ctx.global_object().get(js_string!("event"), ctx)?.as_object().ok_or_else(|| error("an AF function needs an event"))
}

fn event_value(event: &JsObject, ctx: &mut Context) -> JsResult<String> {
    let value = event.get(js_string!("value"), ctx)?;
    bounded(&value, MAX_VALUE, ctx)
}

/// Refuse the event's value, saying why.
fn refuse(event: &JsObject, why: String, ctx: &mut Context) -> JsResult<()> {
    event.set(js_string!("rc"), false, true, ctx)?;
    if !why.is_empty() {
        host(ctx)?.borrow_mut().alert(Message::plain(why));
    }
    Ok(())
}

/// The rule function `name` stands for, from its arguments (the same for `_Format` and `_Keystroke`).
fn rule(name: &str, args: &[JsValue], ctx: &mut Context) -> JsResult<AfFormat> {
    let byte = |i: usize, ctx: &mut Context| -> JsResult<u8> {
        let n = match args.get(i) {
            Some(v) => v.to_number(ctx)?,
            None => 0.0,
        };
        if n.is_finite() { Ok(n.clamp(0.0, 255.0) as u8) } else { Err(error(format!("{name}: argument {} is not a number", i.saturating_add(1)))) }
    };
    let pattern = |i: usize, ctx: &mut Context| bounded(&arg(args, i), MAX_PATTERN, ctx);
    Ok(match name.split_once('_').map_or(name, |(kind, _)| kind) {
        "AFNumber" => AfFormat::Number {
            decimals: byte(0, ctx)?,
            sep: byte(1, ctx)?,
            neg: byte(2, ctx)?,
            currency: pattern(4, ctx)?,
            prepend: args.get(5).is_none_or(JsValue::to_boolean),
        },
        "AFPercent" => AfFormat::Percent { decimals: byte(0, ctx)?, sep: byte(1, ctx)? },
        "AFDate" if name.ends_with("Ex") => AfFormat::Date(pattern(0, ctx)?),
        "AFDate" => AfFormat::DatePreset(byte(0, ctx)?),
        "AFTime" if name.ends_with("Ex") => AfFormat::Time(pattern(0, ctx)?),
        "AFTime" => AfFormat::TimePreset(byte(0, ctx)?),
        _ if name.ends_with("Ex") => AfFormat::Mask(pattern(0, ctx)?),
        _ => AfFormat::Special(byte(0, ctx)?.min(3)),
    })
}

/// `AF…_Format(…)`: the event's value becomes what the field shows.
fn format(name: &str, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (rules, event) = (rules(ctx)?, event(ctx)?);
    let (rule, value) = (rule(name, args, ctx)?, event_value(&event, ctx)?);
    let shown = (rules.format)(&rule, &value, crate::format::printd_english()).ok_or_else(|| error(format!("{name}: no such format")))?;
    event.set(js_string!("value"), s(&shown), true, ctx)?;
    Ok(JsValue::undefined())
}

/// `AF…_Keystroke(…)`: on commit, refuses text the format doesn't read. While typing it lets everything through: PdfCraft
/// checks a value when it is committed.
fn keystroke(name: &str, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (rules, event) = (rules(ctx)?, event(ctx)?);
    let rule = rule(name, args, ctx)?;
    if !event.get(js_string!("willCommit"), ctx)?.to_boolean() {
        return Ok(JsValue::undefined());
    }
    let value = event_value(&event, ctx)?;
    let field = event.get(js_string!("targetName"), ctx)?;
    let field = bounded(&field, MAX_VALUE, ctx)?;
    match (rules.keystroke)(&rule, &field, &value).ok_or_else(|| error(format!("{name}: no such format")))? {
        Ok(kept) if kept != value => {
            event.set(js_string!("value"), s(&kept), true, ctx)?;
        }
        Ok(_) => {}
        Err(why) => refuse(&event, why, ctx)?,
    }
    Ok(JsValue::undefined())
}

/// `AFRange_Validate(bGreaterThan, nGreaterThan, bLessThan, nLessThan)`, both bounds included.
fn range_validate(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (rules, event) = (rules(ctx)?, event(ctx)?);
    let bound = |on: usize, at: usize, ctx: &mut Context| -> JsResult<Option<f64>> {
        if !arg(args, on).to_boolean() {
            return Ok(None);
        }
        let n = number(&arg(args, at), ctx)?;
        n.map(Some).ok_or_else(|| error(format!("AFRange_Validate: argument {} is not a number", at.saturating_add(1))))
    };
    let (min, max) = (bound(0, 1, ctx)?, bound(2, 3, ctx)?);
    let value = event_value(&event, ctx)?;
    if let Err(why) = (rules.range)(min, max, &value) {
        refuse(&event, why, ctx)?;
    }
    Ok(JsValue::undefined())
}

/// A number, or text read as [`make_number`] reads it.
fn number(v: &JsValue, ctx: &mut Context) -> JsResult<Option<f64>> {
    if let Some(n) = v.as_number() {
        return Ok(n.is_finite().then_some(n));
    }
    Ok(if v.is_string() { make_number(&bounded(v, MAX_VALUE, ctx)?) } else { None })
}

/// `AFMakeNumber(string)`: the number the text holds, else null.
fn af_make_number(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    Ok(number(&arg(args, 0), ctx)?.map_or_else(JsValue::null, JsValue::from))
}

/// `AFSimple(cFunction, nValue1, nValue2)`: one step of a simple calculation.
fn simple(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let op = text(&arg(args, 0), ctx)?;
    let mut value = |i: usize| -> JsResult<f64> {
        number(&arg(args, i), ctx)?.ok_or_else(|| error(format!("AFSimple: argument {} is not a number", i.saturating_add(1))))
    };
    let (a, b) = (value(1)?, value(2)?);
    Ok(JsValue::from(match op.as_str() {
        "SUM" => a + b,
        "PRD" => a * b,
        "AVG" => (a + b) / 2.0,
        "MIN" => a.min(b),
        "MAX" => a.max(b),
        _ => return Err(error("AFSimple: the function is one of SUM, PRD, AVG, MIN and MAX")),
    }))
}

/// `AFExtractNums(string)`: its runs of digits, or null without any. A leading `.` or `,` has a 0 before it.
fn extract_nums(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let typed = bounded(&arg(args, 0), MAX_VALUE, ctx)?;
    if !typed.contains(|c: char| c.is_ascii_digit()) {
        return Ok(JsValue::null());
    }
    let zero = typed.starts_with(['.', ',']).then_some("0");
    let runs = typed.split(|c: char| !c.is_ascii_digit()).filter(|run| !run.is_empty());
    let found: Vec<&str> = zero.into_iter().chain(runs).take(crate::run::MAX_ARRAY_LENGTH as usize).collect();
    Ok(JsArray::from_iter(found.into_iter().map(s), ctx).into())
}

/// `AFMakeArrayFromList(list)`: the names a comma-separated text holds; an array as it is.
fn array_from_list(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let list = arg(args, 0);
    if !list.is_string() {
        return Ok(list);
    }
    let names = strings(&list, ctx)?;
    let names: Vec<&str> = names.first().map_or("", String::as_str).split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    if names.len() as u64 > crate::run::MAX_ARRAY_LENGTH {
        return Err(error(format!("array length exceeds {}", crate::run::MAX_ARRAY_LENGTH)));
    }
    Ok(JsArray::from_iter(names.into_iter().map(s), ctx).into())
}

/// `AFMergeChange(event)`: the value as the change leaves it; on commit the value itself.
fn merge_change(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let event = arg(args, 0).as_object().ok_or_else(|| error("AFMergeChange: the argument is the event"))?;
    let value = event.get(js_string!("value"), ctx)?;
    if event.get(js_string!("willCommit"), ctx)?.to_boolean() {
        return Ok(value);
    }
    let bounded_text = |v: &JsValue, ctx: &mut Context| -> JsResult<JsString> {
        let t = if v.is_null() || v.is_undefined() { js_string!("") } else { v.to_string(ctx)? };
        if t.len() > MAX_VALUE { Err(error("the text given to an AF function is too long")) } else { Ok(t) }
    };
    let value = bounded_text(&value, ctx)?;
    let change = event.get(js_string!("change"), ctx)?;
    let change = bounded_text(&change, ctx)?;
    // UTF-16 units, as the selection counts; an end outside the text is its end.
    let place = |key: JsString, ctx: &mut Context| -> JsResult<usize> {
        let n = event.get(key, ctx)?.to_number(ctx)?;
        Ok(if n >= 0.0 { (n as usize).min(value.len()) } else { value.len() })
    };
    let start = place(js_string!("selStart"), ctx)?;
    let end = place(js_string!("selEnd"), ctx)?.max(start);
    let units: Vec<u16> = value.iter().take(start).chain(change.iter()).chain(value.iter().skip(end)).collect();
    Ok(JsString::from(units.as_slice()).into())
}

/// `AFParseDateEx(cString, cOrder)`: the date `cString` holds, its day, month and year in the order `cOrder` gives
/// (`"dmy"`; a whole format is read as one), or null.
fn parse_date(this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let order = bounded(&arg(args, 1), MAX_PATTERN, ctx)?;
    let typed = bounded(&arg(args, 0), MAX_VALUE, ctx)?;
    if typed.trim().is_empty() {
        return Ok(JsValue::null());
    }
    let letters = order.len() <= 3 && order.chars().all(|c| matches!(c.to_ascii_lowercase(), 'd' | 'm' | 'y'));
    let format = if letters {
        // A year typed whole has four digits in a row.
        let whole = typed.split(|c: char| !c.is_ascii_digit()).any(|run| run.len() == 4);
        let named = typed.chars().any(char::is_alphabetic);
        let part = |c: char| match c.to_ascii_lowercase() {
            'd' => "d",
            'm' if named => "mmm",
            'm' => "m",
            _ if whole => "yyyy",
            _ => "yy",
        };
        order.chars().map(part).collect::<Vec<_>>().join("/")
    } else {
        order
    };
    crate::scand(this, &[s(&format), s(typed.trim())], ctx)
}

pub(crate) fn install(ctx: &mut Context) -> JsResult<()> {
    for name in ["AFNumber_Format", "AFPercent_Format", "AFDate_Format", "AFDate_FormatEx", "AFTime_Format", "AFTime_FormatEx", "AFSpecial_Format"] {
        let f = NativeFunction::from_copy_closure(move |_, args, ctx| format(name, args, ctx));
        ctx.register_global_callable(JsString::from(name), 1, f)?;
    }
    for name in [
        "AFNumber_Keystroke",
        "AFPercent_Keystroke",
        "AFDate_Keystroke",
        "AFDate_KeystrokeEx",
        "AFTime_Keystroke",
        "AFTime_KeystrokeEx",
        "AFSpecial_Keystroke",
        "AFSpecial_KeystrokeEx",
    ] {
        let f = NativeFunction::from_copy_closure(move |_, args, ctx| keystroke(name, args, ctx));
        ctx.register_global_callable(JsString::from(name), 1, f)?;
    }
    let helpers: [(&str, usize, NativeFunction); 7] = [
        ("AFRange_Validate", 4, NativeFunction::from_fn_ptr(range_validate)),
        ("AFMakeNumber", 1, NativeFunction::from_fn_ptr(af_make_number)),
        ("AFSimple", 3, NativeFunction::from_fn_ptr(simple)),
        ("AFExtractNums", 1, NativeFunction::from_fn_ptr(extract_nums)),
        ("AFMakeArrayFromList", 1, NativeFunction::from_fn_ptr(array_from_list)),
        ("AFMergeChange", 1, NativeFunction::from_fn_ptr(merge_change)),
        ("AFParseDateEx", 2, NativeFunction::from_fn_ptr(parse_date)),
    ];
    for (name, len, f) in helpers {
        ctx.register_global_callable(JsString::from(name), len, f)?;
    }
    Ok(())
}
