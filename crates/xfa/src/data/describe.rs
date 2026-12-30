//! The form's data description (XFA 3.3, "Data Description Grammar", pp. 989-1002): the packet's own account of which
//! nodes its data has, in which order, and which of them are always there.

use super::path::{record_path, resolve_ref};
use super::{DataPath, MAX_DEPTH, Template, XFA_DATA_NS};
use crate::model::{Node, Subform};

const DESCRIPTION_NS: &str = "http://ns.adobe.com/data-description/";

/// A node the description lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shape {
    pub(crate) name: String,
    /// It may be left out: `dd:minOccur="0"`, or one of a choice.
    pub(crate) optional: bool,
    /// What it holds, in order, each name once.
    pub(crate) children: Vec<Shape>,
}

impl Shape {
    pub(crate) fn child(&self, name: &str) -> Option<&Shape> {
        self.children.iter().find(|c| c.name == name)
    }

    /// Where `name` stands among the children: past the last for one that isn't listed.
    pub(crate) fn position(&self, name: &str) -> usize {
        self.children.iter().position(|c| c.name == name).unwrap_or(self.children.len())
    }

    /// The names on the way to each node below this one.
    pub(crate) fn paths(&self) -> std::collections::BTreeSet<Vec<String>> {
        fn walk(s: &Shape, path: &mut Vec<String>, out: &mut std::collections::BTreeSet<Vec<String>>) {
            for c in &s.children {
                path.push(c.name.clone());
                out.insert(path.clone());
                walk(c, path, out);
                path.pop();
            }
        }
        let mut out = Default::default();
        walk(self, &mut Vec::new(), &mut out);
        out
    }

    fn at(&self, path: &DataPath) -> Option<&Shape> {
        path.iter().try_fold(self, |s, (name, _)| s.child(name))
    }
}

/// The shape of the `xfa:data` element of the datasets element `datasets`, as its data descriptions give it.
pub(crate) fn described(datasets: crate::xml::Node) -> Option<Shape> {
    fn read(n: crate::xml::Node, optional: bool, into: &mut Vec<Shape>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let choice = n.attribute((DESCRIPTION_NS, "model")) == Some("choice");
        for c in n.children().filter(|c| c.is_element()) {
            let optional = optional || choice || c.attribute((DESCRIPTION_NS, "minOccur")) == Some("0");
            // A `dd:group` is no node of the data: what it holds sits where it does.
            if c.tag_name().namespace() == Some(DESCRIPTION_NS) {
                if c.tag_name().name() == "group" {
                    read(c, optional, into, depth + 1);
                }
                continue;
            }
            let name = c.tag_name().name();
            if into.iter().any(|s| s.name == name) {
                continue;
            }
            let mut children = Vec::new();
            read(c, false, &mut children, depth + 1);
            into.push(Shape { name: name.to_string(), optional, children });
        }
    }
    let mut data = Shape::default();
    for d in datasets.children().filter(|n| n.is_element() && n.tag_name().name() == "dataDescription") {
        if d.tag_name().namespace() == Some(DESCRIPTION_NS) {
            read(d, true, &mut data.children, 0);
        }
    }
    (!data.children.is_empty()).then_some(data)
}

/// [`described`], for the datasets packet of the XDP whose root is `xdp`.
pub(crate) fn described_data(xdp: crate::xml::Node) -> Option<Shape> {
    let datasets = |n: &crate::xml::Node| n.is_element() && n.tag_name().name() == "datasets" && n.tag_name().namespace() == Some(XFA_DATA_NS);
    described(xdp.children().find(datasets)?)
}

/// Mark the subforms that hold described data but are themselves no node of it ([`Subform::undescribed`]): one named
/// `company_id` with no `<bind>`, where the description lists only the `number` the field in it binds to.
pub(crate) fn mark_undescribed(tpl: &mut Template, data: &Shape) {
    struct At<'a> {
        data: &'a Shape,
        record: DataPath,
    }
    impl At<'_> {
        /// The data path of `sf` under `parent`, without instance numbers.
        fn path(&self, sf: &Subform, parent: &DataPath) -> DataPath {
            if let Some(r) = sf.common.data_ref.as_deref()
                && let Some(path) = resolve_ref(r, parent, Some(&self.record), 0)
            {
                return path;
            }
            let mut path = parent.clone();
            path.extend(sf.data_name().map(|n| (n.to_string(), 0)));
            path
        }
        /// Whether something in `nodes` binds to a node the description lists, from the data node at `parent`.
        fn holds_described(&self, nodes: &[Node], parent: &DataPath, depth: usize) -> bool {
            depth <= MAX_DEPTH
                && nodes.iter().any(|n| match n {
                    Node::Subform(sf) => {
                        let path = self.path(sf, parent);
                        (path != *parent && self.data.at(&path).is_some()) || self.holds_described(&sf.children, &path, depth + 1)
                    }
                    Node::Area(a) => self.holds_described(&a.children, parent, depth + 1),
                    Node::Field(f) if f.data_unbound => false,
                    Node::ExclGroup(g) if g.data_unbound => false,
                    Node::Field(_) | Node::ExclGroup(_) => {
                        let c = n.common();
                        let by_ref = c.data_ref.as_deref().and_then(|r| resolve_ref(r, parent, Some(&self.record), 0));
                        by_ref.map_or_else(
                            || c.name.as_deref().is_some_and(|name| self.data.at(parent).is_some_and(|s| s.child(name).is_some())),
                            |path| self.data.at(&path).is_some(),
                        )
                    }
                    Node::Draw(_) => false,
                })
        }
        fn mark(&self, nodes: &mut [Node], parent: &DataPath, depth: usize) {
            for n in nodes.iter_mut().filter(|_| depth <= MAX_DEPTH) {
                match n {
                    Node::Subform(sf) => {
                        let listed = self.data.at(parent).filter(|s| !s.children.is_empty());
                        if sf.common.data_ref.is_none()
                            && let Some(name) = sf.data_name()
                            && listed.is_some_and(|s| s.child(name).is_none())
                            && self.holds_described(&sf.children, parent, depth + 1)
                        {
                            sf.unbound = true;
                            sf.undescribed = true;
                        }
                        let path = self.path(sf, parent);
                        self.mark(&mut sf.children, &path, depth + 1);
                    }
                    Node::Area(a) => self.mark(&mut a.children, parent, depth + 1),
                    Node::Field(_) | Node::ExclGroup(_) | Node::Draw(_) => {}
                }
            }
        }
    }
    let Some(record) = record_path(tpl) else { return };
    // The description of another form's data says nothing of this one's.
    if data.at(&record).is_none() {
        return;
    }
    let at = At { data, record: record.clone() };
    at.mark(&mut tpl.root.children, &record, 1);
}
