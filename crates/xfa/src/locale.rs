//! The number looks of a form's languages (XFA 3.3, `localeSet`), given to the decimal fields that name no picture of
//! their own: they show their number as their language writes it.

use std::collections::BTreeMap;

use pdfcraft_model::number_look::NumberLook;

use crate::model::{Field, Node, Subform, Template, Ui};
use crate::xml::Node as XmlNode;

/// Most languages read, and the longest name of one.
const MAX_LOCALES: usize = 256;
pub(crate) const MAX_NAME: usize = 32;
/// Deepest the template is walked.
const MAX_DEPTH: usize = 256;

fn named<'a>(n: XmlNode<'a>, list: &str, item: &str, name: &str) -> Option<&'a str> {
    let children = |n: XmlNode<'a>, tag: &str| {
        let tag = tag.to_string();
        n.children().filter(move |c| c.is_element() && c.tag_name().name() == tag)
    };
    children(n, list).next().and_then(|l| children(l, item).find(|c| c.attribute("name") == Some(name))).and_then(|c| c.text())
}

fn symbol(locale: XmlNode, name: &str) -> Option<char> {
    let mut chars = named(locale, "numberSymbols", "numberSymbol", name)?.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn look(locale: XmlNode) -> Option<NumberLook> {
    let pattern = named(locale, "numberPatterns", "numberPattern", "numeric")?;
    NumberLook::new(pattern, symbol(locale, "decimal")?, symbol(locale, "grouping")?, symbol(locale, "minus").unwrap_or('-'))
}

/// Give each decimal field of `tpl` the look of its language, which it takes from the nearest container that names one.
/// `root` is the XDP the form came in.
pub(crate) fn mark_numbers(tpl: &mut Template, root: XmlNode) {
    let Some(set) = root.children().find(|n| n.is_element() && n.tag_name().name() == "localeSet") else { return };
    let looks: BTreeMap<&str, NumberLook> = set
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "locale")
        .take(MAX_LOCALES)
        .filter_map(|n| Some((n.attribute("name")?, look(n)?)))
        .collect();
    if !looks.is_empty() {
        subform(&mut tpl.root, &looks, None, 0);
    }
}

fn subform(s: &mut Subform, looks: &BTreeMap<&str, NumberLook>, outer: Option<&str>, depth: usize) {
    let own = s.locale.clone();
    let locale = own.as_deref().or(outer);
    for area in s.page_set.iter_mut().flat_map(|p| &mut p.areas) {
        nodes(&mut area.items, looks, locale, depth + 1);
    }
    nodes(&mut s.children, looks, locale, depth + 1);
}

fn nodes(list: &mut [Node], looks: &BTreeMap<&str, NumberLook>, locale: Option<&str>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for n in list {
        match n {
            Node::Subform(s) => subform(s, looks, locale, depth),
            Node::Area(a) => nodes(&mut a.children, looks, locale, depth + 1),
            Node::Field(f) => field(f, looks, locale),
            Node::ExclGroup(_) | Node::Draw(_) => {}
        }
    }
}

fn field(f: &mut Field, looks: &BTreeMap<&str, NumberLook>, locale: Option<&str>) {
    if f.ui == Ui::NumericEdit && f.decimal && f.comb.is_none() && f.display_picture.is_none() {
        f.number_look = f.locale.as_deref().or(locale).and_then(|l| looks.get(l)).cloned();
    }
}
