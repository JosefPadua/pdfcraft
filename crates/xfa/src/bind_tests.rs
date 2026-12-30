//! Explicit data binding (XFA 3.3, "The bind element", *The match property*, p. 176).
//!
//! - Subforms with `<bind match="none"/>` "will not bind to any node in the XFA Data DOM", and
//!   are "treated like a nameless subform by the data binding process" while scripts still
//!   reach them by name ("Transparent Nodes", p. 194). So what they hold binds in the
//!   enclosing data scope.
//! - Fields, exclusion groups and subforms with `<bind match="dataRef" ref="…"/>` bind to the
//!   data node the SOM expression `ref` names ("Explicit Data References", p. 199); a subform's
//!   children then bind by name under that node (p. 200).

use super::*;
use crate::layout::{Item, WidgetKind};
use crate::model::Template;

/// The widgets laid out on `page`, in order.
fn widgets(page: &Page) -> Vec<&Widget> {
    page.items.iter().filter_map(|i| if let Item::Widget(w) = i { Some(w.as_ref()) } else { None }).collect()
}

/// The value laid out in the field whose SOM ends with `tail`, on any page.
fn value_at(form: &Form, tail: &str) -> Option<String> {
    form.pages.iter().flat_map(|p| widgets(p)).find(|w| w.som.ends_with(tail)).and_then(|w| w.value.clone())
}

/// `data_path` of `som`, written `a[0].b[1]`.
fn path(tpl: &Template, som: &str) -> String {
    data_path(tpl, som).into_iter().map(|(n, i)| format!("{n}[{i}]")).collect::<Vec<_>>().join(".")
}

fn xdp(body: &str, data: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form" layout="tb">
 <pageSet><pageArea name="front"><contentArea x="0.5in" y="0.5in" w="7.5in" h="10in"/><medium short="8.5in" long="11in"/></pageArea></pageSet>
{body}
</subform>
</template>
<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form>{data}</form></xfa:data></xfa:datasets>
</xdp:xdp>"#
    )
}

const TEXT: &str = r#"w="2in" h="0.3in"><ui><textEdit/></ui>"#;

/// The case of #5483: section subforms marked `match="none"`, alone or inside a nameless
/// wrapper, with the answers flat under the form's own data group. Each field shows its answer,
/// and binds (so reads and writes) where the answer is.
#[test]
fn fields_in_a_match_none_subform_bind_in_the_enclosing_scope() {
    let body = format!(
        r#"<subform name="Section1" layout="tb"><bind match="none"/><field name="color" {TEXT}</field></subform>
<subform layout="tb"><subform name="Section2" layout="tb"><bind match="none"/><field name="pet" {TEXT}</field></subform></subform>
<subform name="Section3" layout="tb"><field name="town" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<color>Teal</color><pet>Biscuit</pet><Section3><town>Springfield</town></Section3>");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "Section1[0].color[0]").as_deref(), Some("Teal"));
    assert_eq!(value_at(&form, "Section2[0].pet[0]").as_deref(), Some("Biscuit"));
    assert_eq!(value_at(&form, "Section3[0].town[0]").as_deref(), Some("Springfield"), "a subform that binds still opens its own scope");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].Section1[0].color[0]"), "form[0].color[0]");
    assert_eq!(path(&tpl, "form[0].#subform[0].Section2[0].pet[0]"), "form[0].pet[0]");
    assert_eq!(path(&tpl, "form[0].Section3[0].town[0]"), "form[0].Section3[0].town[0]");
    // Spelled out with the other values the attribute takes, a subform binds as before.
    let once = xdp(&format!(r#"<subform name="Section1" layout="tb"><bind match="once"/><field name="color" {TEXT}</field></subform>"#), "");
    let (tpl, _) = parse(&once).unwrap();
    assert_eq!(path(&tpl, "form[0].Section1[0].color[0]"), "form[0].Section1[0].color[0]");
}

/// Designer keeps the name when a subform is copied, so copies are told apart by their SOM
/// index. The binding walk steps into the copy the index names: here only the second copy's
/// `wrap` is `match="none"`, so only its field binds without a `wrap` group.
#[test]
fn copies_of_a_match_none_subform_are_told_apart_by_their_index() {
    let body = format!(
        r#"<subform name="group" layout="tb"><bind match="none"/><subform name="wrap" layout="tb"><field name="x" {TEXT}</field></subform></subform>
<subform name="group" layout="tb"><bind match="none"/><subform name="wrap" layout="tb"><bind match="none"/><field name="y" {TEXT}</field></subform></subform>"#
    );
    let xml = xdp(&body, "<wrap><x>first</x></wrap><y>second</y>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].group[0].wrap[0].x[0]"), "form[0].wrap[0].x[0]");
    assert_eq!(path(&tpl, "form[0].group[1].wrap[0].y[0]"), "form[0].y[0]");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "group[0].wrap[0].x[0]").as_deref(), Some("first"));
    assert_eq!(value_at(&form, "group[1].wrap[0].y[0]").as_deref(), Some("second"));
}

/// A data group of the same name as a `match="none"` sibling doesn't belong to it: the data
/// index of a subform that binds counts only the same-named siblings that bind too.
#[test]
fn a_match_none_sibling_takes_no_data_index() {
    let body = format!(
        r#"<subform name="part" layout="tb"><bind match="none"/><field name="note" {TEXT}</field></subform>
<subform name="part" layout="tb"><field name="qty" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<note>n</note><part><qty>7</qty></part>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].part[1].qty[0]"), "form[0].part[0].qty[0]");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "part[0].note[0]").as_deref(), Some("n"));
    assert_eq!(value_at(&form, "part[1].qty[0]").as_deref(), Some("7"));
}

/// A repeating subform marked `match="none"` has no data group of its own to count, so it is
/// laid out as its `occur` says, as a nameless repeating subform is, however many groups of its
/// name the data holds.
#[test]
fn a_repeating_match_none_subform_takes_its_count_from_occur() {
    let body = format!(
        r#"<subform name="row" layout="tb"><bind match="none"/><occur min="1" max="-1" initial="2"/><field name="amount" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<row/><row/><row/><row/>");
    let form = layout_xml(&xml).unwrap();
    let rows = form.pages.iter().flat_map(|p| widgets(p)).filter(|w| w.som.ends_with(".amount[0]")).count();
    assert_eq!(rows, 2);
}

/// `<bind match="dataRef" ref="…"/>` on a field, an exclusion group or a subform binds it to
/// the node the reference names, whatever the object is called and wherever it sits: `$.` and a
/// bare name are relative to the parent's data node, `$record` is the form's record (the root
/// data group), `$data` the data itself, and `[n]` an index. A subform bound this way is the
/// data scope of its children, which bind by name under its node (XFA 3.3 pp. 199–200).
#[test]
fn explicit_data_references_bind_to_the_node_they_name() {
    let r#ref = |r: &str| format!(r#"<bind match="dataRef" ref="{r}"/>"#);
    let body = format!(
        r#"<subform name="page1" layout="tb"><bind match="none"/>
 <field name="a" {TEXT}{}</field>
 <field name="b" {TEXT}{}</field>
 <field name="c" {TEXT}{}</field>
 <field name="d" {TEXT}{}</field>
 <field name="e" {TEXT}{}</field>
 <subform name="anything" layout="tb">{}<field name="street" {TEXT}</field></subform>
 <exclGroup name="choice" layout="tb">{}
  <field name="yes" w="0.3in" h="0.3in"><ui><checkButton shape="round"/></ui><items><text>Y</text></items></field>
  <field name="no" w="0.3in" h="0.3in"><ui><checkButton shape="round"/></ui><items><text>N</text></items></field>
 </exclGroup>
</subform>"#,
        r#ref("$.person.surname"),
        r#ref("$record.person.first"),
        r#ref("$data.form.ids.id[1]"),
        r#ref("person.title"),
        r#ref("$.ids.id"),
        r#ref("$.person.address"),
        r#ref("$.person.agrees"),
    );
    let data = "<person><surname>Smith</surname><first>Ann</first><title>Dr</title><address><street>Main Rd</street></address><agrees>N</agrees></person>\
                <ids><id>A1</id><id>B2</id></ids>";
    let xml = xdp(&body, data);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].page1[0].a[0]"), "form[0].person[0].surname[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].b[0]"), "form[0].person[0].first[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].c[0]"), "form[0].ids[0].id[1]");
    assert_eq!(path(&tpl, "form[0].page1[0].d[0]"), "form[0].person[0].title[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].e[0]"), "form[0].ids[0].id[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].anything[0].street[0]"), "form[0].person[0].address[0].street[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].choice[0]"), "form[0].person[0].agrees[0]");
    let form = layout_xml(&xml).unwrap();
    for (tail, want) in [("a[0]", "Smith"), ("b[0]", "Ann"), ("c[0]", "B2"), ("d[0]", "Dr"), ("e[0]", "A1"), ("street[0]", "Main Rd")] {
        assert_eq!(value_at(&form, &format!(".{tail}")).as_deref(), Some(want), "{tail}");
    }
    let on: Vec<&str> = form
        .pages
        .iter()
        .flat_map(|p| widgets(p))
        .filter(|w| w.value.is_some())
        .filter_map(|w| match &w.kind {
            WidgetKind::Radio { on, .. } => Some(on.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(on, ["N"], "the group takes the value its reference names");
}

/// A reference this binding can't follow (another DOM, or `..`, which searches the data) leaves
/// the object to bind by name, so its value still has somewhere to go.
#[test]
fn a_reference_that_cant_be_followed_binds_by_name() {
    let body = format!(
        r#"<field name="x" {TEXT}<bind match="dataRef" ref="$form.other"/></field>
<field name="y" {TEXT}<bind match="dataRef" ref="$..y"/></field>"#
    );
    let (tpl, _) = parse(&xdp(&body, "")).unwrap();
    assert_eq!(path(&tpl, "form[0].x[0]"), "form[0].x[0]");
    assert_eq!(path(&tpl, "form[0].y[0]"), "form[0].y[0]");
}

/// Designer copies of a subform keep its name, so the copies are told apart by their SOM index
/// (`group[2]`), and each copy may hold different objects bound to different data nodes. The
/// binding walk has to step into the copy the index names, not the first one of that name.
#[test]
fn explicit_bindings_follow_the_index_of_same_named_siblings() {
    let body = format!(
        r#"<subform name="page1" layout="tb"><bind match="none"/>
  <subform name="group" layout="tb"><bind match="none"/>
   <field name="altId" {TEXT}<bind match="dataRef" ref="$.person.altId"/></field>
  </subform>
  <subform name="group" layout="tb"><bind match="none"/>
   <field name="other" {TEXT}<bind match="dataRef" ref="$.person.other"/></field>
  </subform>
  <subform name="group" layout="tb"><bind match="none"/>
   <field name="value" {TEXT}<bind match="dataRef" ref="$.person.surname"/></field>
  </subform>
  <subform name="row" layout="tb"><bind match="none"/>
   <field name="amount" {TEXT}<bind match="dataRef" ref="$.income.line[0].amount"/></field>
  </subform>
  <subform name="row" layout="tb"><bind match="none"/>
   <field name="amount" {TEXT}<bind match="dataRef" ref="$.income.line[1].amount"/></field>
  </subform>
  <subform name="row" layout="tb"><bind match="none"/>
   <field name="amount" {TEXT}<bind match="dataRef" ref="$.income.line[2].amount"/></field>
  </subform>
 </subform>"#
    );
    let xml = xdp(
        &body,
        "<person><altId/><other/><surname>Smith</surname></person><income><line><amount>100</amount></line><line><amount>200</amount></line></income>",
    );
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "group[2].value[0]").as_deref(), Some("Smith"), "a field in the third copy binds by its own ref");
    let amounts: Vec<Option<String>> =
        form.pages.iter().flat_map(|p| widgets(p)).filter(|w| w.som.ends_with(".amount[0]")).map(|w| w.value.clone()).collect();
    assert_eq!(amounts, [Some("100".to_string()), Some("200".to_string()), None], "each copied row reads its own line");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].page1[0].group[2].value[0]"), "form[0].person[0].surname[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].row[1].amount[0]"), "form[0].income[0].line[1].amount[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].row[2].amount[0]"), "form[0].income[0].line[2].amount[0]");
}

/// A field on a master page binds by its reference too, and `$record` there is still the
/// form's record, not the page area it is drawn on: every page shows the one value.
#[test]
fn a_master_page_field_binds_by_its_reference() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form" layout="tb">
 <pageSet><pageArea name="front"><contentArea x="0.5in" y="1in" w="7.5in" h="9in"/><medium short="8.5in" long="11in"/>
  <field name="code" x="0.5in" y="0.2in" {TEXT}<bind match="dataRef" ref="$record.office.code"/></field>
 </pageArea></pageSet>
 <field name="body" {TEXT}</field>
</subform>
</template>
<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form><office><code>K9</code></office></form></xfa:data></xfa:datasets>
</xdp:xdp>"#
    );
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "front[0].code[0]"), "form[0].office[0].code[0]");
    assert_eq!(path(&tpl, "front[1].code[0]"), "form[0].office[0].code[0]");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "code[0]").as_deref(), Some("K9"));
}

/// A `[*]` in a reference binds "one more instance of the object matching the `*`" (XFA 3.3,
/// "Explicit Data References", p. 199): objects whose reference reads the same, in the same
/// data scope, take the instances in turn, in the order the form holds them. Here three
/// copies of a row (not one repeating subform) read lines 0, 1 and 2; a reference that reads
/// differently counts on its own.
#[test]
fn copies_with_the_same_star_reference_take_its_instances_in_turn() {
    let row = |n: &str| {
        format!(
            r#"<subform name="row" layout="tb"><bind match="none"/><field name="amount{n}" {TEXT}<bind match="dataRef" ref="$.income.line[*].amount"/></field></subform>"#
        )
    };
    let body = format!(
        r#"<subform name="page1" layout="tb"><bind match="none"/>{}{}{}<field name="code" {TEXT}<bind match="dataRef" ref="$.codes.code[*]"/></field></subform>"#,
        row("A"),
        row("B"),
        row("C")
    );
    let data = "<income><line><amount>100</amount></line><line><amount>200</amount></line><line><amount>300</amount></line></income><codes><code>X</code></codes>";
    let xml = xdp(&body, data);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].page1[0].row[0].amountA[0]"), "form[0].income[0].line[0].amount[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].row[1].amountB[0]"), "form[0].income[0].line[1].amount[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].row[2].amountC[0]"), "form[0].income[0].line[2].amount[0]");
    assert_eq!(path(&tpl, "form[0].page1[0].code[0]"), "form[0].codes[0].code[0]");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "amountA[0]").as_deref(), Some("100"));
    assert_eq!(value_at(&form, "amountB[0]").as_deref(), Some("200"));
    assert_eq!(value_at(&form, "amountC[0]").as_deref(), Some("300"));
    assert_eq!(value_at(&form, "code[0]").as_deref(), Some("X"));
}

/// A repeating subform whose reference ends in `[*]` lays out one instance per node the
/// reference matches, instance `k` bound to the `k`-th; its fields bind by name under it.
#[test]
fn a_repeating_subform_bound_with_a_star_reference_repeats_with_the_data() {
    let body = format!(
        r#"<subform name="page1" layout="tb"><bind match="none"/>
 <subform name="item" layout="tb"><occur min="0" max="-1"/><bind match="dataRef" ref="$.income.line[*]"/><field name="amount" {TEXT}</field></subform>
</subform>"#
    );
    let data = "<income><line><amount>100</amount></line><line><amount>200</amount></line><line><amount>300</amount></line></income>";
    let xml = xdp(&body, data);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].page1[0].item[2].amount[0]"), "form[0].income[0].line[2].amount[0]");
    let form = layout_xml(&xml).unwrap();
    let amounts: Vec<Option<String>> =
        form.pages.iter().flat_map(|p| widgets(p)).filter(|w| w.som.ends_with(".amount[0]")).map(|w| w.value.clone()).collect();
    assert_eq!(amounts, [Some("100".to_string()), Some("200".to_string()), Some("300".to_string())]);
}

/// Objects take the instances of a `[*]` reference in turn only within one data scope: the
/// same reference in two repeated rows (each its own scope) starts again in each.
#[test]
fn star_references_count_within_their_data_scope() {
    let body = format!(
        r#"<subform name="row" layout="tb"><occur min="1" max="-1"/>
 <field name="first" {TEXT}<bind match="dataRef" ref="$.v[*]"/></field>
 <field name="second" {TEXT}<bind match="dataRef" ref="$.v[*]"/></field>
</subform>"#
    );
    let xml = xdp(&body, "<row><v>a</v><v>b</v></row><row><v>c</v><v>d</v></row>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].row[1].first[0]"), "form[0].row[1].v[0]");
    assert_eq!(path(&tpl, "form[0].row[1].second[0]"), "form[0].row[1].v[1]");
    let form = layout_xml(&xml).unwrap();
    let values: Vec<Option<String>> = form.pages.iter().flat_map(|p| widgets(p)).map(|w| w.value.clone()).collect();
    assert_eq!(values, ["a", "b", "c", "d"].map(|v| Some(v.to_string())));
}

/// What a `match="none"` subform holds is adopted by the enclosing data scope (XFA 3.3,
/// "Transparent Nodes", p. 193), so same-named objects from different `match="none"` subforms,
/// and from the instances of a repeating one, take successive data nodes instead of sharing one.
#[test]
fn same_named_fields_adopted_from_match_none_subforms_take_successive_nodes() {
    let body = format!(
        r#"<subform name="first" layout="tb"><bind match="none"/><field name="amount" {TEXT}</field></subform>
<subform name="second" layout="tb"><bind match="none"/><field name="amount" {TEXT}</field></subform>
<subform name="row" layout="tb"><bind match="none"/><occur min="1" max="-1" initial="2"/><field name="amount" {TEXT}</field></subform>
<field name="amount" {TEXT}</field>"#
    );
    let xml = xdp(&body, "<amount>1</amount><amount>2</amount><amount>3</amount><amount>4</amount><amount>5</amount>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].first[0].amount[0]"), "form[0].amount[0]");
    assert_eq!(path(&tpl, "form[0].second[0].amount[0]"), "form[0].amount[1]");
    assert_eq!(path(&tpl, "form[0].row[0].amount[0]"), "form[0].amount[2]");
    assert_eq!(path(&tpl, "form[0].row[1].amount[0]"), "form[0].amount[3]");
    assert_eq!(path(&tpl, "form[0].amount[0]"), "form[0].amount[4]");
    let form = layout_xml(&xml).unwrap();
    let values: Vec<Option<String>> = form.pages.iter().flat_map(|p| widgets(p)).map(|w| w.value.clone()).collect();
    assert_eq!(values, ["1", "2", "3", "4", "5"].map(|v| Some(v.to_string())));
}

/// The data index counts the siblings before an object by where they are, so a `match="none"`
/// sibling after a repeating subform doesn't shift that subform's instances.
#[test]
fn a_match_none_sibling_after_a_repeating_subform_leaves_its_instances_alone() {
    let body = format!(
        r#"<subform name="row" layout="tb"><occur min="1" max="-1"/><field name="qty" {TEXT}</field></subform>
<subform name="row" layout="tb"><bind match="none"/><field name="note" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<row><qty>a</qty></row><row><qty>b</qty></row><row><qty>c</qty></row>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].row[2].qty[0]"), "form[0].row[2].qty[0]");
}

/// A container bound by a `[*]` reference is the data scope of what it holds: the second such
/// container binds the second instance, and a `[*]` reference inside it counts from that
/// instance's own first node again.
#[test]
fn star_references_inside_star_bound_containers_count_in_their_own_instance() {
    let inner = |n: &str| {
        format!(
            r#"<subform name="{n}" layout="tb"><bind match="dataRef" ref="$.item[*]"/><field name="v{n}" {TEXT}<bind match="dataRef" ref="$.v[*]"/></field></subform>"#
        )
    };
    let xml = xdp(&format!("{}{}", inner("a"), inner("b")), "<item><v>a0</v><v>a1</v></item><item><v>b0</v><v>b1</v></item>");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].b[0].vb[0]"), "form[0].item[1].v[0]");
    let form = layout_xml(&xml).unwrap();
    assert_eq!(value_at(&form, "vb[0]").as_deref(), Some("b0"));
}

/// A signed index in a reference (`[+1]`) is relative to the object's own instance, which this
/// binding doesn't follow: the object binds by name rather than to an absolute instance.
#[test]
fn a_signed_index_in_a_reference_is_not_read_as_an_absolute_one() {
    let xml = xdp(&format!(r#"<field name="x" {TEXT}<bind match="dataRef" ref="$.line[+1].amount"/></field>"#), "");
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].x[0]"), "form[0].x[0]");
}

/// The root subform binds by its own reference too, and what it holds binds under that node.
#[test]
fn the_root_subform_binds_by_its_reference() {
    let xml = xdp(&format!(r#"<field name="x" {TEXT}</field>"#), "")
        .replace(r#"<subform name="form" layout="tb">"#, r#"<subform name="form" layout="tb"><bind match="dataRef" ref="$data.actual"/>"#);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].x[0]"), "actual[0].x[0]");
}

/// An object bound by a reference it follows takes no node named after it, so a same-named
/// object after it that binds by name takes the first such node.
#[test]
fn a_sibling_bound_by_its_reference_takes_no_data_index() {
    let body = format!(
        r#"<field name="x" {TEXT}<bind match="dataRef" ref="$.other"/></field>
<field name="x" {TEXT}</field>
<field name="x" {TEXT}<bind match="dataRef" ref="$form.elsewhere"/></field>
<field name="x" {TEXT}</field>"#
    );
    let (tpl, _) = parse(&xdp(&body, "")).unwrap();
    assert_eq!(path(&tpl, "form[0].x[1]"), "form[0].x[0]");
    // A reference that can't be followed binds by name, so it does take a node.
    assert_eq!(path(&tpl, "form[0].x[2]"), "form[0].x[1]");
    assert_eq!(path(&tpl, "form[0].x[3]"), "form[0].x[2]");
}

/// `[*]` numbering settles however deeply containers bound by `[*]` nest, up to the nesting
/// limit: here two chains of ten, each level bound by an absolute reference of its own, so the
/// second chain takes the second instance at every level.
#[test]
fn star_numbering_settles_through_deep_nesting() {
    let chain = |c: &str| {
        let mut s = format!(r#"<field name="v{c}" {TEXT}<bind match="dataRef" ref="$.v[*]"/></field>"#);
        for level in (0..10).rev() {
            s = format!(r#"<subform name="{c}{level}" layout="tb"><bind match="dataRef" ref="$data.l{level}[*]"/>{s}</subform>"#);
        }
        s
    };
    let xml = xdp(&format!("{}{}", chain("a"), chain("b")), "");
    let (tpl, _) = parse(&xml).unwrap();
    let som = format!("form[0].{}.vb[0]", (0..10).map(|l| format!("b{l}[0]")).collect::<Vec<_>>().join("."));
    // Each level binds by an absolute reference, so each settles in a pass of its own.
    let want = "l9[1].v[0]";
    assert_eq!(path(&tpl, &som), want);
}

/// Resolving a data path through `match="none"` sections looks at the siblings on the way, not
/// at everything they hold: scripts resolve one for each field they touch, and a form with
/// hundreds of such sections ran out of its script time when each lookup walked them all.
#[test]
fn data_paths_through_match_none_sections_dont_look_inside_them() {
    // The objects looked at to resolve the first four fields of each of 200 sections, each
    // holding `fields` fields two `match="none"` levels down, and the last path resolved.
    let looks = |fields: usize| {
        let section = |i: usize| {
            let fields: String = (0..fields).map(|f| format!(r#"<field name="f{f}" {TEXT}</field>"#)).collect();
            format!(
                r#"<subform name="s{i}" layout="tb"><bind match="none"/><subform name="mid" layout="tb"><bind match="none"/><subform name="inner" layout="tb"><bind match="none"/>{fields}</subform></subform></subform>"#
            )
        };
        let body: String = (0..200).map(section).collect();
        let (tpl, _) = parse(&xdp(&body, "")).unwrap();
        crate::data::ADOPTED_LOOKS.with(|n| n.set(0));
        let mut resolved = String::new();
        for i in 0..200 {
            for f in 0..4 {
                resolved = path(&tpl, &format!("form[0].s{i}[0].mid[0].inner[0].f{f}[0]"));
            }
        }
        (crate::data::ADOPTED_LOOKS.with(|n| n.get()), resolved)
    };
    let (few, few_path) = looks(4);
    let (many, many_path) = looks(40);
    assert_eq!(few_path, "form[0].f3[199]", "each section's field takes the next node of its name");
    assert_eq!(many_path, few_path);
    assert!(few > 0, "the sections before it are counted");
    assert_eq!(many, few, "what the sections hold isn't walked again for each path");
}

/// The root comes first in the form's order, so its own `[*]` reference takes the first
/// instance and an object inside it with the same reference takes the next.
#[test]
fn the_root_takes_the_first_instance_of_its_star_reference() {
    let xml =
        xdp(&format!(r#"<subform name="inner" layout="tb"><bind match="dataRef" ref="$data.item[*]"/><field name="x" {TEXT}</field></subform>"#), "")
            .replace(r#"<subform name="form" layout="tb">"#, r#"<subform name="form" layout="tb"><bind match="dataRef" ref="$data.item[*]"/>"#);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].inner[0].x[0]"), "item[1].x[0]");
}

/// `$record` is the root subform's data node: when the root binds by a reference, the node
/// that reference names, not a group named after the root.
#[test]
fn record_is_the_node_the_root_binds_to() {
    let xml = xdp(&format!(r#"<field name="x" {TEXT}<bind match="dataRef" ref="$record.code"/></field>"#), "")
        .replace(r#"<subform name="form" layout="tb">"#, r#"<subform name="form" layout="tb"><bind match="dataRef" ref="$data.actual"/>"#);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].x[0]"), "actual[0].code[0]");
}

/// Master-page objects with the same `[*]` reference take its instances in turn, as content
/// objects do.
#[test]
fn master_page_objects_take_the_instances_of_a_star_reference_in_turn() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form" layout="tb">
 <pageSet><pageArea name="front"><contentArea x="0.5in" y="1in" w="7.5in" h="9in"/><medium short="8.5in" long="11in"/>
  <field name="a" x="0.5in" y="0.2in" {TEXT}<bind match="dataRef" ref="$record.codes.code[*]"/></field>
  <field name="b" x="3in" y="0.2in" {TEXT}<bind match="dataRef" ref="$record.codes.code[*]"/></field>
 </pageArea></pageSet>
 <field name="body" {TEXT}</field>
</subform>
</template>
<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form><codes><code>K1</code><code>K2</code></codes></form></xfa:data></xfa:datasets>
</xdp:xdp>"#
    );
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "front[0].a[0]"), "form[0].codes[0].code[0]");
    assert_eq!(path(&tpl, "front[0].b[0]"), "form[0].codes[0].code[1]");
}

/// A repeating subform after a `match="none"` sibling that holds an object of its name starts
/// at the data node after that object's, and lays out only the instances the data has left.
#[test]
fn a_repeating_subform_after_an_adopted_namesake_counts_only_the_rest() {
    let body = format!(
        r#"<subform name="wrap" layout="tb"><bind match="none"/><subform name="row" layout="tb"><field name="qty" {TEXT}</field></subform></subform>
<subform name="row" layout="tb"><occur min="1" max="-1"/><field name="qty" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<row><qty>a</qty></row><row><qty>b</qty></row><row><qty>c</qty></row>");
    let form = layout_xml(&xml).unwrap();
    let values: Vec<Option<String>> = form.pages.iter().flat_map(|p| widgets(p)).map(|w| w.value.clone()).collect();
    assert_eq!(values, ["a", "b", "c"].map(|v| Some(v.to_string())), "no empty fourth row");
}

/// The root's own reference is resolved once: what the root holds binds under the node it
/// names, and `$record` is that same node, even when the reference starts from `$record`.
#[test]
fn a_root_reference_from_record_is_resolved_once() {
    let body = format!(r#"<field name="x" {TEXT}</field><field name="y" {TEXT}<bind match="dataRef" ref="$record.code"/></field>"#);
    let xml = xdp(&body, "")
        .replace(r#"<subform name="form" layout="tb">"#, r#"<subform name="form" layout="tb"><bind match="dataRef" ref="$record.actual"/>"#);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].x[0]"), "form[0].actual[0].x[0]");
    assert_eq!(path(&tpl, "form[0].y[0]"), "form[0].actual[0].code[0]");
}

/// The root's own `[*]` reference counts against the nodes it matches before the root binds:
/// a child whose absolute reference matches the same nodes takes the next instance.
#[test]
fn a_root_star_reference_from_record_takes_the_first_instance() {
    let body =
        format!(r#"<subform name="inner" layout="tb"><bind match="dataRef" ref="$data.form.row[*]"/><field name="x" {TEXT}</field></subform>"#);
    let xml = xdp(&body, "")
        .replace(r#"<subform name="form" layout="tb">"#, r#"<subform name="form" layout="tb"><bind match="dataRef" ref="$record.row[*]"/>"#);
    let (tpl, _) = parse(&xml).unwrap();
    assert_eq!(path(&tpl, "form[0].inner[0].x[0]"), "form[0].row[1].x[0]");
}

/// A repeating subform bound by a reference that names one node (no `[*]`) has that one node:
/// one instance when the data has it, however many groups the data holds of the subform's name.
#[test]
fn a_repeating_subform_bound_to_one_node_lays_out_once() {
    let body = format!(
        r#"<subform name="row" layout="tb"><occur min="0" max="-1"/><bind match="dataRef" ref="$record.actual[0]"/><field name="qty" {TEXT}</field></subform>"#
    );
    let xml = xdp(&body, "<row/><row/><row/><actual><qty>7</qty></actual>");
    let form = layout_xml(&xml).unwrap();
    let values: Vec<Option<String>> = form.pages.iter().flat_map(|p| widgets(p)).map(|w| w.value.clone()).collect();
    assert_eq!(values, [Some("7".to_string())]);
}

/// Two same-named repeating siblings that are copies of each other are still two objects: the
/// second counts its data from its own first node, as it does when something tells them apart.
#[test]
fn identical_repeating_siblings_count_their_data_apart() {
    let values = |second_id: &str| {
        let row = |id: &str| format!(r#"<subform name="row" layout="tb"{id}><occur min="1" max="-1"/><field name="qty" {TEXT}</field></subform>"#);
        let xml = xdp(&format!("{}{}", row(""), row(second_id)), "<row><qty>a</qty></row><row><qty>b</qty></row><row><qty>c</qty></row>");
        let form = layout_xml(&xml).unwrap();
        form.pages.iter().flat_map(|p| widgets(p)).map(|w| (w.som.clone(), w.value.clone())).collect::<Vec<_>>()
    };
    assert_eq!(values(""), values(r#" id="second""#));
}

/// A refresh in a template with explicit bindings finds the fields bound to each data node once
/// for the live form, not by resolving every field's data path again for each value a script
/// sets: later refreshes cost less than the first, and still give the field its new value.
#[test]
fn refreshes_through_explicit_bindings_find_the_bound_fields_once() {
    let xml = |answer: &str| {
        let fields: String = (0..100).map(|f| format!(r#"<field name="f{f}" {TEXT}</field>"#)).collect();
        xdp(&format!(r#"<subform name="s" layout="tb"><bind match="none"/>{fields}</subform>"#), &format!("<f5>{answer}</f5>"))
    };
    let (tpl, _) = parse(&xml("old")).unwrap();
    assert!(tpl.explicit_binds);
    let mut live = crate::script::form_tree(&tpl, parse_datasets(&xml("old")).as_ref(), &Default::default());
    let data = parse_datasets(&xml("new"));
    let lookups = |live: &mut crate::script::LiveForm, fields: std::ops::Range<usize>| {
        crate::data::DATA_PATHS.with(|n| n.set(0));
        for f in fields {
            crate::script::refresh_value(live, &tpl, data.as_ref(), &format!("form[0].s[0].f{f}[0]")).unwrap();
        }
        crate::data::DATA_PATHS.with(|n| n.get())
    };
    let first = lookups(&mut live, 0..1);
    let later = lookups(&mut live, 1..11);
    assert!(later < first, "ten later refreshes took {later} lookups, the first {first}");
    let shown = live.root.children.iter().flat_map(|s| &s.children).find(|c| c.som == "form[0].s[0].f5[0]").map(|c| c.value.clone());
    assert_eq!(shown.as_deref(), Some("new"));
}

/// A table marked `match="none"` whose two same-named rows are `match="none"` too, each cell
/// bound by an indexed reference to its own entry, beside a field bound by name: every cell
/// shows its own entry's value, in its own row (the shape of a sample on #7499 whose cells all
/// opened blank).
#[test]
fn indexed_references_in_match_none_table_rows_fill_each_row() {
    let row = |i: usize| {
        format!(
            r#"<subform name="row" layout="row"><bind match="none"/><field name="item" {TEXT}<bind match="dataRef" ref="$record.inventory.entry[{i}].label"/></field><field name="quantity" {TEXT}<bind match="dataRef" ref="$record.inventory.entry[{i}].count"/></field></subform>"#
        )
    };
    let body = format!(
        r#"<field name="control" {TEXT}</field>
<subform name="table" layout="table" columnWidths="2in 2in"><bind match="none"/><subform name="header" layout="row"><bind match="none"/><draw w="2in" h="0.3in"><value><text>Item</text></value></draw></subform>{}{}</subform>"#,
        row(0),
        row(1)
    );
    let data = "<control>shown</control><inventory><entry><label>Copper</label><count>17</count></entry><entry><label>Marble</label><count>29</count></entry></inventory>";
    let form = layout_xml(&xdp(&body, data)).unwrap();
    let at = |tail: &str| value_at(&form, tail);
    assert_eq!(at("form[0].control[0]").as_deref(), Some("shown"));
    assert_eq!([at("row[0].item[0]"), at("row[0].quantity[0]")], [Some("Copper".to_string()), Some("17".to_string())]);
    assert_eq!([at("row[1].item[0]"), at("row[1].quantity[0]")], [Some("Marble".to_string()), Some("29".to_string())]);
}

/// What a refresh found holds for the tree it found it in: once the tree's shape changes, the
/// next refresh asks for a rebuild instead of giving the value to whatever field is now where
/// the bound one was.
#[test]
fn a_refresh_after_the_tree_changed_shape_asks_for_a_rebuild() {
    let xml = |answer: &str| {
        xdp(
            &format!(r#"<subform name="s" layout="tb"><bind match="none"/><field name="a" {TEXT}</field><field name="b" {TEXT}</field></subform>"#),
            &format!("<b>{answer}</b>"),
        )
    };
    let (tpl, _) = parse(&xml("old")).unwrap();
    let mut live = crate::script::form_tree(&tpl, parse_datasets(&xml("old")).as_ref(), &Default::default());
    let data = parse_datasets(&xml("new"));
    assert_eq!(crate::script::refresh_value(&mut live, &tpl, data.as_ref(), "form[0].s[0].b[0]"), Some(true));
    let section = live.root.children.iter_mut().find(|c| c.som == "form[0].s[0]").unwrap();
    section.children.reverse();
    assert_eq!(crate::script::refresh_value(&mut live, &tpl, data.as_ref(), "form[0].s[0].b[0]"), None);
    let a = live.root.children.iter().flat_map(|s| &s.children).find(|c| c.som == "form[0].s[0].a[0]").map(|c| c.value.clone());
    assert_eq!(a.as_deref(), Some(""), "a keeps its own value");
}

/// Inside a container bound to one instance of a `[*]` reference, the same reference going on
/// past the `*` names that instance: the form's author means "this party's delivery details".
/// Here a party is either a person or a company (alternatives, each with its own delivery
/// subform bound to `$record.parties.party[*].delivery`), and the data holds one party, a
/// company. Taking the instances in turn would bind the company's delivery details to a third
/// party that doesn't exist, and writing them there would add two parties to the data.
#[test]
fn a_star_reference_inside_its_own_instance_names_that_instance() {
    let delivery = format!(
        r#"<subform name="delivery" layout="tb"><bind match="dataRef" ref="$record.parties.party[*].delivery"/><field name="box" {TEXT}<bind match="dataRef" ref="$.box"/></field></subform>"#
    );
    let alternative = |name: &str| {
        format!(
            r#"<subform name="{name}" layout="tb"><occur min="0" max="1"/><bind match="dataRef" ref="$.{name}"/><field name="title" {TEXT}<bind match="dataRef" ref="$.title"/></field>{delivery}</subform>"#
        )
    };
    let body = format!(
        r#"<subform name="party" layout="tb"><occur min="0" max="10"/><bind match="dataRef" ref="$.parties.party[*]"/>{}{}{}</subform>"#,
        alternative("person"),
        alternative("soleTrader"),
        alternative("company")
    );
    let data = "<parties><party><company><title>Example Ltd</title></company><delivery><box>abc123</box></delivery></party></parties>";
    let xml = xdp(&body, data);
    let (tpl, _) = parse(&xml).unwrap();
    for alt in ["person", "soleTrader", "company"] {
        assert_eq!(path(&tpl, &format!("form[0].party[0].{alt}[0].delivery[0].box[0]")), "form[0].parties[0].party[0].delivery[0].box[0]", "{alt}");
    }
    let form = layout_xml(&xml).unwrap();
    let parties: std::collections::BTreeSet<String> =
        form.pages.iter().flat_map(|p| widgets(p)).filter_map(|w| w.som.split(".party[").nth(1).map(|s| s[..1].to_string())).collect();
    assert_eq!(parties.into_iter().collect::<Vec<_>>(), ["0"], "one party, as the data holds");
    assert_eq!(value_at(&form, "company[0].delivery[0].box[0]").as_deref(), Some("abc123"));
    assert_eq!(value_at(&form, "company[0].title[0]").as_deref(), Some("Example Ltd"));
}

/// An optional subform bound by an explicit reference has no instance when a filled-in record
/// leaves its node out (a merge with data makes `min`, here none): of a party's alternatives
/// only the one the data holds is laid out, and an optional section nobody filled in (a
/// representative) is left out with it. A blank party, whose scope holds no data, keeps one of
/// each to be filled in.
#[test]
fn optional_subforms_a_filled_in_record_leaves_out_have_no_instance() {
    let alternative = |name: &str| {
        format!(
            r#"<subform name="{name}" layout="tb"><occur min="0" max="1"/><bind match="dataRef" ref="$.{name}"/><field name="title" {TEXT}<bind match="dataRef" ref="$.title"/></field></subform>"#
        )
    };
    let body = format!(
        r#"<subform name="party" layout="tb"><occur min="0" max="10"/><bind match="dataRef" ref="$.parties.party[*]"/>{}{}{}</subform>"#,
        alternative("person"),
        alternative("company"),
        alternative("representative")
    );
    let shown = |data: &str| -> Vec<String> {
        let form = layout_xml(&xdp(&body, data)).unwrap();
        let mut names: Vec<String> = form
            .pages
            .iter()
            .flat_map(|p| widgets(p))
            .filter_map(|w| w.som.split('.').nth(2).map(|s| s.split('[').next().unwrap_or(s).to_string()))
            .collect();
        names.dedup();
        names
    };
    assert_eq!(shown("<parties><party><company><title>Example Ltd</title></company></party></parties>"), ["company"]);
    assert_eq!(shown(""), ["person", "company", "representative"], "a blank form keeps every alternative to fill in");
}

/// The sections shown of a party whose data scope holds `data`: a person or a company, each
/// with an optional branch office, an optional representative inside a transparent container,
/// and the party's own number.
fn party_sections(data: &str) -> Vec<String> {
    let section = |name: &str, inner: &str| {
        format!(
            r#"<subform name="{name}" layout="tb"><occur min="0" max="1"/><bind match="dataRef" ref="$.{name}"/><field name="title" {TEXT}<bind match="dataRef" ref="$.title"/></field>{inner}</subform>"#
        )
    };
    let body = format!(
        r#"<subform name="party" layout="tb"><occur min="0" max="10"/><bind match="dataRef" ref="$.parties.party[*]"/><subform name="file" layout="tb"><occur min="0" max="-1"/><bind match="dataRef" ref="$.files.file[*]"/><field name="name" {TEXT}<bind match="dataRef" ref="$.name"/></field></subform><field name="number" {TEXT}<bind match="dataRef" ref="$.number"/></field><subform name="total" layout="tb"><bind match="dataRef" ref="$.total"/><field name="currency" {TEXT}<bind match="dataRef" ref="$.currency"/></field></subform>{}{}<subform name="agent" layout="tb"><bind match="none"/>{}</subform></subform>"#,
        section("person", ""),
        section("company", &section("branch", "")),
        section("representative", "")
    );
    let form = layout_xml(&xdp(&body, &format!("<parties><party>{data}</party></parties>"))).unwrap();
    let mut out: Vec<String> = Vec::new();
    for w in form.pages.iter().flat_map(|p| widgets(p)).filter(|w| w.som.ends_with(".title[0]")) {
        out.extend(w.som.split('.').rev().nth(1).map(|s| s.trim_end_matches("[0]").to_string()));
    }
    out
}

/// Defaults a blank form's data holds (a party's number, the currency of a section that is
/// always there) don't make it a filled-in record: every optional section stays to be filled in.
#[test]
fn defaults_in_a_blank_record_leave_every_optional_section_to_be_filled_in() {
    let all = ["person", "company", "branch", "representative"];
    assert_eq!(party_sections(""), all);
    assert_eq!(party_sections("<number>A</number>"), all);
    assert_eq!(party_sections("<number>A</number><total><currency>CZK</currency></total>"), all);
    assert_eq!(
        party_sections("<number>A</number><person/><files><file><name/></file></files><total><currency>CZK</currency></total>"),
        all,
        "an empty section says nothing"
    );
}

/// A value in one optional section makes the record filled in, for the sections next to it
/// (also through a transparent container) and the ones inside it.
#[test]
fn a_filled_in_section_leaves_out_the_ones_its_record_lacks() {
    assert_eq!(party_sections("<number>A</number><person><title>Jana</title></person>"), ["person"]);
    assert_eq!(party_sections("<company><title>Example Ltd</title></company>"), ["company"]);
    assert_eq!(party_sections("<company><title>Example Ltd</title><branch><title>Brno</title></branch></company>"), ["company", "branch"]);
    assert!(
        party_sections("<number>A</number><files><file><name>invoice.pdf</name></file></files>").is_empty(),
        "a row of a repeating section counts"
    );
    assert_eq!(party_sections("<representative><title>Eva</title></representative>"), ["representative"]);
}

/// The fields shown of a form whose scripts switch between a person (bound to `$.person`), a company (`$.company`) and
/// an address that binds to none, with `counts` as scripts left them.
fn switched_fields(data: &str, counts: &[(&str, usize)]) -> Vec<String> {
    let field = |name: &str| format!(r#"<field name="{name}" {TEXT}</field>"#);
    let section = |name: &str, bind: &str| {
        format!(r#"<subform name="{name}" layout="tb"><occur min="0"/><bind {bind}/>{}</subform>"#, field(&format!("{name}_title")))
    };
    let body = format!(
        r#"<field name="kind" {TEXT}<event activity="change"><script contentType="application/x-javascript">_person.addInstance(); _company.removeInstance(0); this.parent._address.addInstance();</script></event></field>{}{}{}{}"#,
        section("person", r#"match="dataRef" ref="$.person""#),
        section("company", r#"match="dataRef" ref="$.company""#),
        section("address", r#"match="none""#),
        section("extra", r#"match="none""#),
    );
    let xdp = xdp(&body, data);
    let (mut tpl, _) = crate::parse(&xdp).unwrap();
    tpl.counts = counts.iter().map(|(som, n)| (som.to_string(), *n)).collect();
    let form = crate::layout(&tpl, crate::parse_datasets(&xdp).as_ref()).unwrap();
    form.pages.iter().flat_map(|p| widgets(p)).filter_map(|w| w.som.rsplit('.').next().map(|s| s.trim_end_matches("[0]").to_string())).collect()
}

/// A section the form's scripts add and take away is there when the data holds it or a script left it there, and not before;
/// one no script names stays to be filled in, since nothing could add it.
#[test]
fn a_section_scripts_add_is_shown_once_the_data_or_a_script_has_it() {
    assert_eq!(switched_fields("", &[]), ["kind", "extra_title"]);
    assert_eq!(switched_fields("<person/>", &[]), ["kind", "person_title", "extra_title"]);
    assert_eq!(switched_fields("<company><company_title>X</company_title></company>", &[]), ["kind", "company_title", "extra_title"]);
    assert_eq!(switched_fields("<address_title/>", &[]), ["kind", "address_title", "extra_title"], "its field's data node says it is there");
    assert_eq!(switched_fields("", &[("form[0].address", 1)]), ["kind", "address_title", "extra_title"]);
    assert_eq!(switched_fields("<address_title>X</address_title>", &[("form[0].address", 0)]), ["kind", "extra_title"]);
}

/// A field that binds to nothing is kept apart from the data, whether or not something binds to a node of its name.
#[test]
fn a_field_that_binds_to_nothing_is_kept_apart_from_the_data() {
    let check = |name: &str| format!(r#"<field name="{name}" {TEXT}<bind match="none"/></field>"#);
    let body = format!(
        r#"{}{}<subform name="claim_part" layout="tb"><occur min="0"/><bind match="dataRef" ref="$.claim"/><field name="amount" {TEXT}</field></subform>"#,
        check("claim"),
        check("other")
    );
    let (tpl, _) = crate::parse(&xdp(&body, "")).unwrap();
    let path = |som: &str| crate::data_path(&tpl, som);
    assert!(crate::is_kept_apart(&path("form[0].claim[0]")));
    assert!(crate::is_kept_apart(&path("form[0].other[0]")));
    assert_eq!(path("form[0].claim_part[0].amount[0]"), [("form".to_string(), 0), ("claim".to_string(), 0), ("amount".to_string(), 0)]);
    let ov = crate::Overrides { values: [("form[0].claim[0]".to_string(), "1".to_string())].into(), ..Default::default() };
    let data = crate::with_kept_apart(&tpl, None, &ov).unwrap();
    assert_eq!(data.value_at(&path("form[0].claim[0]")).as_deref(), Some("1"));
    assert_eq!(data.value_at(&path("form[0].claim_part[0]")), None, "the section's own node is not there");
}

/// Two objects kept apart are told apart by the containers they are in, exclusion groups among them, and one in a row goes
/// with its row.
#[test]
fn objects_kept_apart_do_not_share_a_value() {
    let holder = |name: &str| {
        format!(
            r#"<subform name="{name}"><bind match="none"/><field name="note" {TEXT}<bind match="none"/></field><exclGroup name="pick"><bind match="none"/><field name="a" w="1in" h="0.2in"><ui><checkButton/></ui><items><text>1</text></items></field></exclGroup></subform>"#
        )
    };
    let body = format!(
        r#"{}{}<subform name="row"><occur min="2" max="-1"/><field name="note" {TEXT}<bind match="none"/></field></subform>"#,
        holder("left"),
        holder("right")
    );
    let (tpl, _) = crate::parse(&xdp(&body, "")).unwrap();
    let paths = ["left[0].note[0]", "right[0].note[0]", "left[0].pick[0]", "right[0].pick[0]", "row[0].note[0]", "row[1].note[0]"]
        .map(|som| crate::data_path(&tpl, &format!("form[0].{som}")));
    assert!(paths.iter().all(crate::is_kept_apart), "{paths:?}");
    assert_eq!(paths.iter().collect::<std::collections::HashSet<_>>().len(), paths.len(), "{paths:?}");
    assert_eq!(paths[5][..2], [("form".to_string(), 0), ("row".to_string(), 1)]);
}

/// The reference of a field on a page area starts from the record: the page area is no node of the data.
#[test]
fn a_page_areas_reference_starts_from_the_record() {
    let page = format!(
        r#"<pageSet><pageArea name="front"><contentArea x="0.5in" y="0.5in" w="7.5in" h="10in"/><medium short="8.5in" long="11in"/><subform name="foot"><bind match="dataRef" ref="$.meta"/><field name="version" {TEXT}<bind match="dataRef" ref="$.release"/></field></subform><field name="plain" {TEXT}</field></pageArea></pageSet>"#
    );
    let xml = format!(
        r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/"><template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb">{page}<field name="a" {TEXT}</field></subform></template></xdp:xdp>"#
    );
    let (tpl, _) = crate::parse(&xml).unwrap();
    let path = |som: &str| crate::data_path(&tpl, som).iter().map(|(n, i)| format!("{n}[{i}]")).collect::<Vec<_>>().join(".");
    assert_eq!(path("front[0].foot[0].version[0]"), "form[0].meta[0].release[0]");
    assert_eq!(path("front[0].plain[0]"), "front[0].plain[0]", "a field without a reference stays under its page area");
}

/// A form with a data description, for the tests below: `company_id` is no node of its data, `sent` may be left out.
fn described(data: &str) -> String {
    let body = format!(
        r#"<subform name="party"><bind match="dataRef" ref="$.party"/><subform name="company_id"><field name="number" {TEXT}<bind match="dataRef" ref="$.number"/></field></subform><field name="city" {TEXT}</field></subform><subform name="unlisted"><field name="x" {TEXT}</field></subform>"#
    );
    let description = r#"<dd:dataDescription xmlns:dd="http://ns.adobe.com/data-description/" dd:name="form"><form><version/><party><name/><dd:group dd:model="choice"><person/><company/></dd:group><city/><number/><sent dd:minOccur="0"/></party><end/></form></dd:dataDescription>"#;
    let datasets =
        format!(r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data>{data}</xfa:data>{description}</xfa:datasets>"#);
    let xml = xdp(&body, "");
    format!("{}{datasets}</xdp:xdp>", &xml[..xml.find("<xfa:datasets").unwrap()])
}

/// A subform the form's data description doesn't list, around data it does, is no node of the data. One around nothing it
/// lists keeps its own.
#[test]
fn a_subform_the_data_description_leaves_out_is_no_node_of_the_data() {
    let (tpl, _) = crate::parse(&described("<form/>")).unwrap();
    let path = |som: &str| crate::data_path(&tpl, som).iter().map(|(n, i)| format!("{n}[{i}]")).collect::<Vec<_>>().join(".");
    assert_eq!(path("form[0].party[0].company_id[0].number[0]"), "form[0].party[0].number[0]");
    assert_eq!(path("form[0].party[0].city[0]"), "form[0].party[0].city[0]");
    assert_eq!(path("form[0].unlisted[0].x[0]"), "form[0].unlisted[0].x[0]");
    // PdfCraft wrote the number under the subform's name before: it is found there, unless the data has one in its place.
    let old = r#"<form><party><company_id><number>123</number></company_id></party></form>"#;
    let both = r#"<form><party><company_id><number>123</number></company_id><number>456</number></party></form>"#;
    for (data, found) in [(old, Some("123")), (both, None)] {
        let xml = described(data);
        let (tpl, _) = crate::parse(&xml).unwrap();
        let data = crate::parse_datasets(&xml).unwrap();
        let moved = crate::values_by_name(&tpl, &data, false);
        assert_eq!(moved.first().map(|m| m.text.as_str()), found, "{moved:?}");
    }
}

/// Every row's value written by name is found, each for its own row. What another program put under the name of a field that
/// binds to nothing is no value of the form; what PdfCraft put there is.
#[test]
fn values_written_by_name_are_found_in_every_row() {
    let body = format!(
        r#"<subform name="party"><occur min="1" max="-1"/><bind match="dataRef" ref="$.party[*]"/><subform name="company_id"><field name="number" {TEXT}<bind match="dataRef" ref="$.number"/></field></subform></subform><field name="note" {TEXT}<bind match="none"/></field>"#
    );
    let description = r#"<dd:dataDescription xmlns:dd="http://ns.adobe.com/data-description/" dd:name="form"><form><party dd:maxOccur="-1"><number/></party></form></dd:dataDescription>"#;
    let party = |n: u32| format!("<party><company_id><number>{n}</number></company_id></party>");
    let datasets = format!(
        r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form>{}{}<note>kept</note></form></xfa:data>{description}</xfa:datasets>"#,
        party(1),
        party(2)
    );
    let xml = xdp(&body, "");
    let xml = format!("{}{datasets}</xdp:xdp>", &xml[..xml.find("<xfa:datasets").unwrap()]);
    let (tpl, _) = crate::parse(&xml).unwrap();
    let data = crate::parse_datasets(&xml).unwrap();
    let found = |ours: bool| crate::values_by_name(&tpl, &data, ours).into_iter().map(|m| (m.som, m.text)).collect::<Vec<_>>();
    let number = |row: usize, text: &str| (format!("form[0].party[{row}].company_id[0].number[0]"), text.to_string());
    let rows = vec![number(0, "1"), number(1, "2")];
    assert_eq!(found(false), rows);
    assert_eq!(found(true), [rows, vec![("form[0].note[0]".to_string(), "kept".to_string())]].concat());
}

/// What an earlier version left at the old names goes once its value is where the field binds, with the groups that
/// leaves empty: another viewer binds the field to the old group while it is there. Values the data has nowhere else and
/// the nodes objects bind to stay.
#[test]
fn old_nodes_are_taken_out_once_their_values_moved() {
    let left = |data: &str| {
        let xml = described(data);
        let (tpl, _) = crate::parse(&xml).unwrap();
        let mut data = crate::parse_datasets(&xml).unwrap();
        let moved = crate::values_by_name(&tpl, &data, true);
        for m in &moved {
            data.apply(&crate::DataOp::Value { path: crate::data_path(&tpl, &m.som), text: m.text.clone() });
            data.apply(&crate::DataOp::Value { path: m.from.clone(), text: String::new() });
        }
        let emptied: Vec<_> = moved.into_iter().map(|m| m.from).collect();
        for path in crate::leftover_nodes(&tpl, &data, &emptied) {
            data.apply(&crate::DataOp::Remove(path));
        }
        let at = |path: &[&str]| data.value_at(&path.iter().map(|n| (n.to_string(), 0)).collect::<Vec<_>>());
        (at(&["form", "party", "number"]), at(&["form", "party", "company_id"]).is_some(), at(&["form", "party", "company_id", "number"]))
    };
    let some = |v: &str| Some(v.to_string());
    let party = |inner: &str| format!("<form><party>{inner}</party></form>");
    assert_eq!(left(&party("<company_id><number>123</number></company_id>")), (some("123"), false, None), "moved");
    assert_eq!(left(&party("<company_id><number/></company_id><number>123</number>")), (some("123"), false, None), "emptied before");
    assert_eq!(left(&party("<company_id><number>123</number></company_id><number>123</number>")), (some("123"), false, None), "twice");
    let other = left(&party("<company_id><number>1</number></company_id><number>2</number>"));
    assert_eq!(other, (some("2"), true, some("1")), "another value stays");
    let more = left(&party("<company_id><number>1</number><extra>x</extra></company_id>"));
    assert_eq!(more, (some("1"), true, None), "a group with something else in it stays");
}

/// A node the data description lists stays, emptied, though the field of its name binds to nothing.
#[test]
fn described_nodes_are_not_taken_out() {
    let body = format!(r#"<field name="note" {TEXT}<bind match="none"/></field><field name="extra" {TEXT}<bind match="none"/></field>"#);
    let datasets = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form><note/><extra/></form></xfa:data><dd:dataDescription xmlns:dd="http://ns.adobe.com/data-description/" dd:name="form"><form><note/></form></dd:dataDescription></xfa:datasets>"#;
    let xml = xdp(&body, "");
    let xml = format!("{}{datasets}</xdp:xdp>", &xml[..xml.find("<xfa:datasets").unwrap()]);
    let (tpl, _) = crate::parse(&xml).unwrap();
    let data = crate::parse_datasets(&xml).unwrap();
    assert_eq!(crate::leftover_nodes(&tpl, &data, &[]), [vec![("form".to_string(), 0), ("extra".to_string(), 0)]]);
}

/// New nodes are written in the order the data description gives, with those a new group always has.
#[test]
fn new_data_follows_the_data_description() {
    let write = |data: &str, wants: &[(&[&str], &str)]| {
        let mut doc = pdfcraft_cos::Document::open(crate::fixtures::shell(&described(data)).into()).unwrap();
        let ops: Vec<crate::DataOp> = wants
            .iter()
            .map(|(path, text)| crate::DataOp::Value { path: path.iter().map(|n| (n.to_string(), 0)).collect(), text: text.to_string() })
            .collect();
        crate::write_data_ops(&mut doc, &ops, None).unwrap();
        let xdp = crate::read_packets(&doc).unwrap().unwrap().xdp;
        let from = xdp.find("<xfa:data>").unwrap() + "<xfa:data>".len();
        xdp[from..xdp.find("</xfa:data>").unwrap()].to_string()
    };
    let number: (&[&str], &str) = (&["form", "party", "number"], "123");
    let version: (&[&str], &str) = (&["form", "version"], "1.0");
    assert_eq!(
        write("<form><end>z</end></form>", &[number, version]),
        "<form><version>1.0</version><party><name></name><city></city><number>123</number></party><end>z</end></form>",
        "neither the choice nor what may be left out is added"
    );
    assert_eq!(
        write("<form><party><number>1</number></party></form>", &[(&["form", "party", "city"], "Brno")]),
        "<form><party><city>Brno</city><number>1</number></party></form>"
    );
}

/// A list as long as a country's towns keeps them all, the saved values with them.
#[test]
fn a_choice_list_of_several_thousand_items_is_kept_whole() {
    let items = |save: &str, p: &str| format!("<items{save}>{}</items>", (0..5341).map(|i| format!("<text>{p}{i}</text>")).collect::<String>());
    let body = format!(r#"<field name="town" w="2in" h="0.3in"><ui><choiceList/></ui>{}{}</field>"#, items("", "Town "), items(r#" save="1""#, "t"));
    let (tpl, warnings) = crate::parse(&xdp(&body, "")).unwrap();
    let Some(crate::model::Node::Field(f)) = tpl.root.children.first() else { panic!("no field") };
    assert_eq!((f.items.len(), f.item_values.len()), (5341, 5341), "{warnings:?}");
    assert_eq!((f.items[5340].as_str(), f.item_values[5340].as_str()), ("Town 5340", "t5340"));
}

/// What is kept by SOM path follows the removal of an instance before it.
#[test]
fn overrides_follow_a_removed_instance() {
    let mut ov = crate::Overrides::default();
    for i in 0..3 {
        ov.presence.insert(format!("f[0].row[{i}].a[0]"), format!("p{i}"));
    }
    ov.counts.insert("f[0].row[2].part".into(), 1);
    ov.values.insert("f[0].rows[1].b[0]".into(), "kept".into());
    ov.instance_removed("f[0].row", 1);
    let presence: Vec<(&str, &str)> = ov.presence.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(presence, [("f[0].row[0].a[0]", "p0"), ("f[0].row[1].a[0]", "p2")]);
    assert_eq!(ov.counts.keys().collect::<Vec<_>>(), ["f[0].row[1].part"]);
    assert!(ov.values.contains_key("f[0].rows[1].b[0]"), "another subform whose name starts alike");
}

/// XML Schema has an element marked `xsi:nil="true"` hold nothing, so one given a value loses the
/// mark, one that already held a value with it too, and one left empty keeps it.
#[test]
fn a_node_given_a_value_is_no_longer_marked_as_none() {
    use crate::data::write_data_value;
    let data = r#"<form1><page1 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:o="urn:other"><signed note="a xsi:nil='true' b" xsi:nil = 'true' o:nil="true"/><held xsi:nil="1">5</held><sent xsi:nil="true"/><group xsi:nil="true"/></page1></form1>"#;
    let mut doc = Document::open(std::sync::Arc::new(crate::fixtures::static_shell(data))).unwrap();
    let mut put = |name: &str, text: &str| {
        let path = [("form1", 0), ("page1", 0)].into_iter().chain(name.split('.').map(|n| (n, 0))).map(|(n, i)| (n.to_string(), i)).collect();
        let written = write_data_value(&mut doc, &path, text).unwrap();
        assert!(written.warnings.is_empty(), "{:?}", written.warnings);
        crate::read_packets(&doc).unwrap().unwrap().xdp
    };
    let xdp = put("sent", "");
    assert!(xdp.contains(r#"<sent xsi:nil="true"/>"#), "{xdp}");
    put("signed", "2026-12-31");
    put("held", "5");
    let xdp = put("group.new", "x");
    assert!(xdp.contains(r#"<signed note="a xsi:nil='true' b" o:nil="true">2026-12-31</signed>"#), "{xdp}");
    assert!(xdp.contains("<held>5</held>"), "{xdp}");
    assert!(xdp.contains("<group><new>x</new></group>"), "{xdp}");
    assert!(xdp.contains(r#"<sent xsi:nil="true"/>"#), "{xdp}");
}

/// Files an earlier version saved hold values still marked `xsi:nil`; the next save of any value cleans them up.
#[test]
fn a_save_takes_the_mark_off_every_node_with_content() {
    use crate::data::write_data_value;
    let data = r#"<form1 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><name>Ann</name><signed xsi:nil="true">2026-12-31</signed><group xsi:nil="true"><in>x</in></group><sent xsi:nil="true"/><gone xsi:nil="true">y</gone></form1>"#;
    let mut doc = Document::open(std::sync::Arc::new(crate::fixtures::static_shell(data))).unwrap();
    let mut put = |name: &str, text: &str| {
        let written = write_data_value(&mut doc, &vec![("form1".to_string(), 0), (name.to_string(), 0)], text).unwrap();
        assert!(written.warnings.is_empty(), "{:?}", written.warnings);
        crate::read_packets(&doc).unwrap().unwrap().xdp
    };
    assert!(put("name", "Ann").contains(r#"<signed xsi:nil="true">"#), "a save that changes nothing leaves the data as it was");
    let xdp = put("gone", "");
    assert!(xdp.contains("<signed>2026-12-31</signed>") && xdp.contains("<group><in>x</in></group>"), "{xdp}");
    assert!(xdp.contains(r#"<sent xsi:nil="true"/>"#), "{xdp}");
    assert!(xdp.contains(r#"<gone xsi:nil="true""#), "an emptied node may stay marked: {xdp}");
}
