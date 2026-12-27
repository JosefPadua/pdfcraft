//! `app.execDialog(monitor)`: a form's own dialog box. The monitor object describes it (`description`) and holds the
//! functions it calls: `initialize`, `validate`, `commit` and `destroy`, and one named after an element's `item_id` when
//! the user changes or presses that element. They get a dialog object with `load`, `store`, `enable`, `visible`, `focus`
//! and `end`.
//!
//! The viewer only shows a [`DialogSpec`], a bounded copy of the description with the current values, and answers with a
//! line of JSON: `{"action": "ok", "values": {"code": 3}}`. The action is `ok`, `other`, `cancel` or the `item_id` of an
//! element; a value is text, true or false, or for a list the place of the chosen entry (or its text, or several).

use std::cell::RefCell;

use crate::host::{arg, error, s, text_with_budget};
use crate::{Attribute, Context, JsObject, JsResult, JsString, JsValue, NativeFunction, ObjectInitializer, js_string};

/// Most elements a dialog has, and entries all its lists have together.
const MAX_ELEMENTS: usize = 1_000;
const MAX_ENTRIES: usize = 20_000;
/// Deepest nesting of elements, and of a list's entries.
const MAX_DEPTH: usize = 16;
/// Longest text of an element or entry, and all of a dialog's text together.
const MAX_TEXT: usize = 64 * 1024;
const MAX_ALL_TEXT: usize = 4 * 1024 * 1024;
/// Most times one dialog may be shown again (an element's function ran, or `validate` said no).
const MAX_ROUNDS: usize = 1_000;
/// Most dialogs open at once (a dialog's function may open another).
const MAX_OPEN: usize = 4;

/// An entry of a list, in the order a depth-first walk reaches it.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogItem {
    pub label: String,
    pub depth: usize,
    /// It holds the deeper entries after it and can't be chosen.
    pub group: bool,
    pub selected: bool,
}

/// What an element is, with what it holds.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogControl {
    /// A `view` or `cluster` (`framed`, with its name as a heading) of further elements, next to each other when `row`.
    Group {
        framed: bool,
        row: bool,
        children: Vec<DialogElement>,
    },
    /// Text to read.
    Label(String),
    Edit {
        text: String,
        multiline: bool,
        password: bool,
        readonly: bool,
    },
    Check(bool),
    /// One of the radio buttons of `group`.
    Radio {
        group: String,
        on: bool,
    },
    /// A drop-down (`popup`) or an open list, of one choice or several.
    List {
        items: Vec<DialogItem>,
        popup: bool,
        multiple: bool,
    },
    Button,
    Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogElement {
    /// `item_id`; empty when it has none.
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub visible: bool,
    /// The script wants to hear at once when the user changes or presses it.
    pub notifies: bool,
    pub control: DialogControl,
}

/// The buttons that close the dialog, by their text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DialogButtons {
    pub ok: Option<String>,
    pub cancel: Option<String>,
    pub other: Option<String>,
}

/// A script's dialog as it is to be shown now.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogSpec {
    pub title: String,
    pub elements: Vec<DialogElement>,
    pub buttons: DialogButtons,
    /// The `item_id` to put the focus on.
    pub focus: Option<String>,
    /// The dialog was already on screen: its script ran for something the user did there.
    pub again: bool,
}

impl DialogSpec {
    /// The element whose `item_id` is `id`.
    pub fn element_mut(&mut self, id: &str) -> Option<&mut DialogElement> {
        find(&mut self.elements, id)
    }

    /// Turn off every radio button of `group` but the one called `id`.
    pub fn choose_radio(&mut self, group: &str, id: &str) {
        visit(&mut self.elements, &mut |e| {
            if let DialogControl::Radio { group: g, on } = &mut e.control
                && g == group
            {
                *on = e.id == id;
            }
        });
    }

    /// The answer that `action` was taken with the dialog's values as they are here.
    pub fn answer(&self, action: &str) -> String {
        let mut values = serde_json::Map::new();
        collect(&self.elements, &mut values);
        serde_json::json!({ "action": action, "values": values }).to_string()
    }
}

fn find<'a>(elements: &'a mut [DialogElement], id: &str) -> Option<&'a mut DialogElement> {
    for e in elements {
        if !id.is_empty() && e.id == id {
            return Some(e);
        }
        if let DialogControl::Group { children, .. } = &mut e.control
            && let Some(found) = find(children, id)
        {
            return Some(found);
        }
    }
    None
}

fn visit(elements: &mut [DialogElement], f: &mut impl FnMut(&mut DialogElement)) {
    for e in elements {
        f(e);
        if let DialogControl::Group { children, .. } = &mut e.control {
            visit(children, f);
        }
    }
}

/// The values of `elements` that a user can set, by `item_id`.
fn collect(elements: &[DialogElement], out: &mut serde_json::Map<String, serde_json::Value>) {
    for e in elements {
        let value = match &e.control {
            DialogControl::Group { children, .. } => {
                collect(children, out);
                continue;
            }
            DialogControl::Edit { text, .. } => text.clone().into(),
            DialogControl::Check(on) | DialogControl::Radio { on, .. } => (*on).into(),
            DialogControl::List { items, .. } => items.iter().enumerate().filter(|(_, i)| i.selected).map(|(at, _)| at).collect::<Vec<_>>().into(),
            _ => continue,
        };
        if !e.id.is_empty() {
            out.insert(e.id.clone(), value);
        }
    }
}

/// A dialog that is open, for its dialog object's methods.
struct Open {
    /// Which dialog it is: an object kept past its dialog's end reaches no other.
    id: u64,
    spec: DialogSpec,
    /// What `end` closed it with.
    ended: Option<String>,
}

thread_local! {
    static OPEN: RefCell<(u64, Vec<Open>)> = const { RefCell::new((0, Vec::new())) };
}

/// `f` on the open dialog `id`; nothing once it is closed.
fn with<R>(id: u64, f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with(|o| o.borrow_mut().1.iter_mut().find(|d| d.id == id).map(f))
}

/// How much a description or `load` may still hold.
struct Budget {
    elements: usize,
    entries: usize,
    text: usize,
}

impl Budget {
    fn new() -> Budget {
        Budget { elements: MAX_ELEMENTS, entries: MAX_ENTRIES, text: MAX_ALL_TEXT }
    }

    fn text(&mut self, v: &JsValue, ctx: &mut Context) -> JsResult<String> {
        let t = text_with_budget(v, ctx, MAX_TEXT.min(self.text), "execDialog: the dialog's text is too long")?;
        self.text = self.text.saturating_sub(t.len());
        Ok(t)
    }
}

fn get(o: &JsObject, key: &str, ctx: &mut Context) -> JsResult<JsValue> {
    o.get(JsString::from(key), ctx)
}

/// `o`'s own enumerable members, in order.
fn entries(o: &JsObject, ctx: &mut Context) -> JsResult<Vec<(JsString, JsValue)>> {
    let mut out = Vec::new();
    for key in o.own_property_keys(ctx)? {
        let name = match &key {
            boa_engine::property::PropertyKey::String(name) => name.clone(),
            boa_engine::property::PropertyKey::Index(i) => JsString::from(i.get().to_string()),
            boa_engine::property::PropertyKey::Symbol(_) => continue,
        };
        // An array's `length` is no entry.
        if o.is_array() && name == js_string!("length") {
            continue;
        }
        let value = o.get(key, ctx)?;
        out.push((name, value));
    }
    Ok(out)
}

/// The entries `load` gives a list: `{"One": 1, "Two": -1, "More": {"Three": -2}}`, chosen where the number is positive.
fn read_items(o: &JsObject, depth: usize, budget: &mut Budget, out: &mut Vec<DialogItem>, ctx: &mut Context) -> JsResult<()> {
    if depth >= MAX_DEPTH {
        return Err(error("execDialog: a list's entries are nested too deeply"));
    }
    for (label, value) in entries(o, ctx)? {
        budget.entries = budget.entries.checked_sub(1).ok_or_else(|| error("execDialog: a list has too many entries"))?;
        let label = budget.text(&label.into(), ctx)?;
        match value.as_object() {
            Some(inner) => {
                out.push(DialogItem { label, depth, group: true, selected: false });
                read_items(&inner, depth.saturating_add(1), budget, out, ctx)?;
            }
            None => {
                let selected = value.to_number(ctx)? > 0.0;
                out.push(DialogItem { label, depth, group: false, selected });
            }
        }
    }
    Ok(())
}

/// The elements of `list` (a description's `elements`), with the closing buttons among them put in `buttons`.
fn read_elements(
    list: &JsValue,
    monitor: &JsObject,
    depth: usize,
    budget: &mut Budget,
    buttons: &mut DialogButtons,
    ctx: &mut Context,
) -> JsResult<Vec<DialogElement>> {
    let Some(list) = list.as_object() else { return Ok(Vec::new()) };
    if depth >= MAX_DEPTH {
        return Err(error("execDialog: the elements are nested too deeply"));
    }
    let mut out = Vec::new();
    for (_, e) in entries(&list, ctx)? {
        // A trailing comma or a commented-out element leaves a hole.
        let Some(e) = e.as_object() else { continue };
        budget.elements = budget.elements.checked_sub(1).ok_or_else(|| error("execDialog: the dialog has too many elements"))?;
        let mut text = |key: &str, ctx: &mut Context| -> JsResult<String> {
            let v = get(&e, key, ctx)?;
            budget.text(&v, ctx)
        };
        let kind = text("type", ctx)?;
        let id = text("item_id", ctx)?;
        let name = text("name", ctx)?;
        let mut named = |key: &str, default: &str, ctx: &mut Context| -> JsResult<Option<String>> {
            let t = text(key, ctx)?;
            Ok(Some(if t.is_empty() { default.to_string() } else { t }))
        };
        if matches!(kind.as_str(), "ok" | "ok_cancel" | "ok_cancel_other") {
            buttons.ok = named("ok_name", "", ctx)?;
            if kind != "ok" {
                buttons.cancel = named("cancel_name", "", ctx)?;
            }
            if kind == "ok_cancel_other" {
                buttons.other = named("other_name", "Other", ctx)?;
            }
            continue;
        }
        let align = named("align_children", "", ctx)?.unwrap_or_default();
        let group = named("group_id", "", ctx)?.unwrap_or_default();
        let flag = |key: &str, ctx: &mut Context| get(&e, key, ctx).map(|v| v.to_boolean());
        let control = match kind.as_str() {
            "view" | "cluster" => {
                let children = get(&e, "elements", ctx)?;
                let children = read_elements(&children, monitor, depth.saturating_add(1), budget, buttons, ctx)?;
                let row = matches!(align.as_str(), "align_row" | "align_top" | "align_distribute" | "align_fill_row");
                DialogControl::Group { framed: kind == "cluster", row, children }
            }
            "static_text" => DialogControl::Label(name.clone()),
            "edit_text" => DialogControl::Edit {
                text: String::new(),
                multiline: flag("multiline", ctx)?,
                password: flag("password", ctx)?,
                readonly: flag("readonly", ctx)?,
            },
            "check_box" => DialogControl::Check(false),
            "radio" => DialogControl::Radio { group, on: false },
            "popup" => DialogControl::List { items: Vec::new(), popup: true, multiple: false },
            "list_box" | "hier_list_box" => DialogControl::List { items: Vec::new(), popup: false, multiple: flag("multiselect", ctx)? },
            "button" => DialogControl::Button,
            "gap" => DialogControl::Gap,
            // Pictures and colours can't be shown: their name stands in for them.
            _ => DialogControl::Label(name.clone()),
        };
        let notifies = !id.is_empty() && get(monitor, &id, ctx)?.is_callable();
        out.push(DialogElement { id, name, enabled: true, visible: true, notifies, control });
    }
    Ok(out)
}

/// The dialog `monitor.description` describes.
fn read_spec(monitor: &JsObject, ctx: &mut Context) -> JsResult<DialogSpec> {
    let description = get(monitor, "description", ctx)?;
    let description = description.as_object().ok_or_else(|| error("execDialog: the dialog has no description"))?;
    let mut budget = Budget::new();
    let title = get(&description, "name", ctx)?;
    let title = budget.text(&title, ctx)?;
    let list = get(&description, "elements", ctx)?;
    let mut buttons = DialogButtons::default();
    let elements = read_elements(&list, monitor, 0, &mut budget, &mut buttons, ctx)?;
    let focus = get(&description, "first_tab", ctx)?;
    let focus = Some(budget.text(&focus, ctx)?).filter(|f| !f.is_empty());
    Ok(DialogSpec { title, elements, buttons, focus, again: false })
}

/// `dialog.load({id: value, …})`: put values in the elements named; other names are passed over.
fn load(id: u64, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(values) = arg(args, 0).as_object() else { return Ok(JsValue::undefined()) };
    let mut budget = Budget::new();
    for (key, value) in entries(&values, ctx)? {
        let key = key.to_std_string_escaped();
        // Reading a value may run the script's own code: the dialog isn't held meanwhile.
        let Some(Some(mut control)) = with(id, |d| d.spec.element_mut(&key).map(|e| e.control.clone())) else { continue };
        match &mut control {
            DialogControl::Label(text) | DialogControl::Edit { text, .. } => *text = budget.text(&value, ctx)?,
            DialogControl::Check(on) | DialogControl::Radio { on, .. } => *on = value.to_boolean(),
            DialogControl::List { items, multiple, .. } => {
                items.clear();
                if let Some(o) = value.as_object() {
                    read_items(&o, 0, &mut budget, items, ctx)?;
                }
                if !*multiple {
                    let first = items.iter().position(|i| i.selected);
                    for (at, item) in items.iter_mut().enumerate() {
                        item.selected = Some(at) == first;
                    }
                }
            }
            DialogControl::Group { .. } | DialogControl::Button | DialogControl::Gap => continue,
        }
        with(id, |d| {
            if let DialogControl::Radio { group, on: true } = &control {
                d.spec.choose_radio(&group.clone(), &key);
            }
            if let Some(e) = d.spec.element_mut(&key) {
                e.control = control;
            }
        });
    }
    Ok(JsValue::undefined())
}

/// The entries of a list from `at` on that are at `depth` or deeper, as `store` gives them: each one's place, counted from
/// 1, and negative when it isn't chosen.
fn store_items(items: &[DialogItem], at: &mut usize, depth: usize, ctx: &mut Context) -> JsResult<JsValue> {
    let o = JsObject::with_object_proto(ctx.intrinsics());
    while let Some(item) = items.get(*at).filter(|i| i.depth >= depth) {
        *at = at.saturating_add(1);
        let value = if item.group {
            store_items(items, at, depth.saturating_add(1), ctx)?
        } else {
            let place = *at as f64;
            JsValue::from(if item.selected { place } else { -place })
        };
        o.create_data_property_or_throw(JsString::from(item.label.as_str()), value, ctx)?;
    }
    Ok(o.into())
}

/// `dialog.store()`: the values of the elements with an `item_id`, in the form `load` takes.
fn store(id: u64, ctx: &mut Context) -> JsResult<JsValue> {
    let mut values = Vec::new();
    with(id, |d| {
        visit(&mut d.spec.elements, &mut |e| {
            if !e.id.is_empty() && !matches!(e.control, DialogControl::Group { .. } | DialogControl::Button | DialogControl::Gap) {
                values.push((e.id.clone(), e.control.clone()));
            }
        });
    });
    let o = JsObject::with_object_proto(ctx.intrinsics());
    for (key, control) in values {
        let value = match control {
            DialogControl::Label(text) | DialogControl::Edit { text, .. } => s(&text),
            DialogControl::Check(on) | DialogControl::Radio { on, .. } => on.into(),
            DialogControl::List { items, .. } => store_items(&items, &mut 0, 0, ctx)?,
            DialogControl::Group { .. } | DialogControl::Button | DialogControl::Gap => continue,
        };
        o.create_data_property_or_throw(JsString::from(key.as_str()), value, ctx)?;
    }
    Ok(o.into())
}

/// `dialog.enable({id: on, …})` and `dialog.visible({id: on, …})`: `set` for each element named.
fn switch(id: u64, args: &[JsValue], set: fn(&mut DialogElement, bool), ctx: &mut Context) -> JsResult<JsValue> {
    if let Some(o) = arg(args, 0).as_object() {
        for (key, on) in entries(&o, ctx)? {
            let on = on.to_boolean();
            with(id, |d| d.spec.element_mut(&key.to_std_string_escaped()).map(|e| set(e, on)));
        }
    }
    Ok(JsValue::undefined())
}

/// The object the monitor's functions get.
fn dialog_object(id: u64, ctx: &mut Context) -> JsObject {
    ObjectInitializer::new(ctx)
        .function(NativeFunction::from_copy_closure(move |_, args, ctx| load(id, args, ctx)), js_string!("load"), 1)
        .function(NativeFunction::from_copy_closure(move |_, _, ctx| store(id, ctx)), js_string!("store"), 0)
        .function(NativeFunction::from_copy_closure(move |_, args, ctx| switch(id, args, |e, on| e.enabled = on, ctx)), js_string!("enable"), 1)
        .function(NativeFunction::from_copy_closure(move |_, args, ctx| switch(id, args, |e, on| e.visible = on, ctx)), js_string!("visible"), 1)
        .function(
            NativeFunction::from_copy_closure(move |_, args, ctx| {
                let to = Budget::new().text(&arg(args, 0), ctx)?;
                with(id, |d| d.spec.focus = Some(to));
                Ok(JsValue::undefined())
            }),
            js_string!("focus"),
            1,
        )
        .function(
            NativeFunction::from_copy_closure(move |_, args, ctx| {
                let by = Budget::new().text(&arg(args, 0), ctx)?;
                with(id, |d| d.ended = Some(if by.is_empty() { "cancel".to_string() } else { by }));
                Ok(JsValue::undefined())
            }),
            js_string!("end"),
            1,
        )
        .property(js_string!("constructor"), JsValue::undefined(), Attribute::empty())
        .build()
}

/// Put the `values` of an answer in the dialog: only what a user could set there.
fn take_values(spec: &mut DialogSpec, values: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    use serde_json::Value;
    for (key, value) in values {
        let wrong = || format!("the answer to the script's dialog has no use for the value of {key}");
        let Some(e) = spec.element_mut(key).filter(|e| e.enabled && e.visible) else { continue };
        match (&mut e.control, value) {
            (DialogControl::Edit { readonly: true, .. }, _) => {}
            (DialogControl::Edit { text, .. }, Value::String(t)) if t.len() <= MAX_TEXT => *text = t.clone(),
            (DialogControl::Check(on), Value::Bool(v)) => *on = *v,
            (DialogControl::Radio { .. }, Value::Bool(false)) => {}
            (DialogControl::Radio { group, .. }, Value::Bool(true)) => {
                let group = group.clone();
                spec.choose_radio(&group, key);
            }
            (DialogControl::List { items, multiple, .. }, v) => {
                let picks = match v {
                    Value::Array(all) => all.as_slice(),
                    one => std::slice::from_ref(one),
                };
                let mut chosen = Vec::new();
                for pick in picks {
                    let at = match pick {
                        Value::String(label) => items.iter().position(|i| !i.group && i.label == *label),
                        other => other.as_u64().and_then(|n| usize::try_from(n).ok()),
                    };
                    chosen.push(at.filter(|at| items.get(*at).is_some_and(|i| !i.group)).ok_or_else(wrong)?);
                }
                if chosen.len() > 1 && !*multiple {
                    return Err(wrong());
                }
                for (at, item) in items.iter_mut().enumerate() {
                    item.selected = chosen.contains(&at);
                }
            }
            _ => return Err(wrong()),
        }
    }
    Ok(())
}

/// The monitor's function `name`, called with the dialog object; `None` when it has none.
fn call(monitor: &JsObject, name: &str, dialog: &JsObject, ctx: &mut Context) -> JsResult<Option<JsValue>> {
    let f = get(monitor, name, ctx)?;
    match f.as_callable() {
        Some(f) => f.call(&monitor.clone().into(), &[dialog.clone().into()], ctx).map(Some),
        None => Ok(None),
    }
}

/// How a dialog is shown: its answer, `None` when it was closed or nobody can be asked.
pub(crate) type Ask = fn(DialogSpec, &mut Context) -> JsResult<Option<String>>;

/// `app.execDialog(monitor)`: show the dialog until it closes; gives `ok`, `cancel`, `other` or what the script ended it with.
pub(crate) fn exec(args: &[JsValue], ask: Ask, ctx: &mut Context) -> JsResult<JsValue> {
    let first = arg(args, 0);
    let monitor = first.as_object().ok_or_else(|| error("execDialog needs the dialog's object"))?;
    // Given as named arguments.
    let monitor = match get(&monitor, "monitor", ctx)?.as_object() {
        Some(inner) if get(&monitor, "description", ctx)?.is_undefined() => inner,
        _ => monitor,
    };
    let spec = read_spec(&monitor, ctx)?;
    let id = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        if o.1.len() >= MAX_OPEN {
            return Err(error("too many dialogs are open"));
        }
        o.0 = o.0.wrapping_add(1);
        let id = o.0;
        o.1.push(Open { id, spec, ended: None });
        Ok(id)
    })?;
    let result = run(id, &monitor, ask, ctx);
    OPEN.with(|o| o.borrow_mut().1.retain(|d| d.id != id));
    result.map(|by| s(&by))
}

fn run(id: u64, monitor: &JsObject, ask: Ask, ctx: &mut Context) -> JsResult<String> {
    let dialog = dialog_object(id, ctx);
    let ended = || with(id, |d| d.ended.clone()).flatten();
    call(monitor, "initialize", &dialog, ctx)?;
    let mut by = ended();
    let mut rounds = 0;
    while by.is_none() {
        if rounds >= MAX_ROUNDS {
            return Err(error("the dialog was shown too many times"));
        }
        let spec = with(id, |d| {
            let mut spec = d.spec.clone();
            spec.again = rounds > 0;
            d.spec.focus = None;
            spec
        });
        let Some(spec) = spec else { break };
        rounds += 1;
        let Some(answer) = ask(spec, ctx)? else {
            by = Some("cancel".into());
            break;
        };
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or(serde_json::Value::String(answer));
        let action = answer.get("action").and_then(|a| a.as_str()).or_else(|| answer.as_str()).unwrap_or_default().to_string();
        if let Some(values) = answer.get("values").and_then(|v| v.as_object()) {
            with(id, |d| take_values(&mut d.spec, values)).unwrap_or(Ok(())).map_err(|e| error(&e))?;
        }
        match action.as_str() {
            "ok" => {
                // Only an answer of `false` keeps the dialog open.
                let valid = call(monitor, "validate", &dialog, ctx)?.is_none_or(|v| v.is_undefined() || v.to_boolean());
                if ended().is_none() && valid {
                    call(monitor, "commit", &dialog, ctx)?;
                    by = Some("ok".into());
                }
            }
            "cancel" => by = Some("cancel".into()),
            "other" => {
                if call(monitor, "other", &dialog, ctx)?.is_none() {
                    by = Some("other".into());
                }
            }
            element => {
                let usable = with(id, |d| d.spec.element_mut(element).is_some_and(|e| e.enabled && e.visible)).unwrap_or(false);
                if !usable {
                    return Err(error("the answer to the script's dialog names none of its elements"));
                }
                call(monitor, element, &dialog, ctx)?;
            }
        }
        by = ended().or(by);
    }
    call(monitor, "destroy", &dialog, ctx)?;
    Ok(by.unwrap_or_else(|| "cancel".into()))
}
