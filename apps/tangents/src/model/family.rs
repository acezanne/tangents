//! Families of project versions (see `project::Lineage`): the projects that share a family id,
//! laid out as the tree of who was made from whom, for the projects browser. Built from the
//! tangents files the list has read already: no other file is read.

use crate::model::project::ProjectFile;
use std::collections::HashMap;

/// A family as the browser shows it: its members in tree order (a parent before its versions,
/// versions oldest first), each with its depth and its parent's place in that order.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub id: String,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub depth: usize,
    /// The parent's index in `nodes` (None: a root, or its parent is gone).
    pub parent: Option<usize>,
}

impl Family {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }
}

/// The families of `projects` (most recently changed first, as listed), by family id. Every
/// project is in one, alone or not.
pub fn families<'a>(projects: impl IntoIterator<Item = &'a ProjectFile>) -> HashMap<String, Family> {
    let mut members: HashMap<String, Vec<&ProjectFile>> = HashMap::new();
    for p in projects {
        members.entry(p.family().to_string()).or_default().push(p);
    }
    members.into_iter().map(|(id, ms)| (id.clone(), Family { id, nodes: tree(&ms) })).collect()
}

/// The members in tree order. A member whose parent is not among them (deleted) is a root.
fn tree<'a>(ms: &[&'a ProjectFile]) -> Vec<Node> {
    let ids: Vec<&str> = ms.iter().map(|m| m.id.as_str()).collect();
    let parent_of = |m: &'a ProjectFile| -> Option<&'a str> { m.lineage.as_ref().map(|l| l.parent.as_str()).filter(|p| ids.contains(p)) };
    let born = |m: &ProjectFile| (m.lineage.as_ref().map_or(m.created, |l| l.forked), m.id.clone());
    let mut kids: HashMap<Option<&str>, Vec<&'a ProjectFile>> = HashMap::new();
    for m in ms {
        kids.entry(parent_of(m)).or_default().push(*m);
    }
    for list in kids.values_mut() {
        list.sort_by_key(|m| born(m));
    }
    let mut out = Vec::with_capacity(ms.len());
    // Depth first, without recursion (a family is small, but a chain may be long).
    let mut stack: Vec<(&'a ProjectFile, usize, Option<usize>)> =
        kids.get(&None).map(|r| r.iter().rev().map(|m| (*m, 0, None)).collect()).unwrap_or_default();
    while let Some((m, depth, parent)) = stack.pop() {
        let at = out.len();
        out.push(Node { id: m.id.clone(), depth, parent });
        if let Some(list) = kids.get(&Some(m.id.as_str())) {
            stack.extend(list.iter().rev().map(|k| (*k, depth + 1, Some(at))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::Lineage;

    fn p(id: &str, parent: Option<(&str, &str)>, forked: i64) -> ProjectFile {
        let mut m = ProjectFile::new(id.into(), forked);
        m.name = id.into();
        m.lineage = parent.map(|(parent, family)| Lineage {
            family: family.into(),
            parent: parent.into(),
            parent_name: parent.into(),
            forked,
            parent_step: None,
            base: None,
        });
        m
    }

    #[test]
    fn a_family_is_laid_out_as_its_tree_and_singles_stand_alone() {
        // root ── a ── c
        //      └─ b
        // and a chain x ── y ── z, and a single.
        let list = [
            p("c", Some(("a", "root")), 30),
            p("root", None, 1),
            p("b", Some(("root", "root")), 20),
            p("a", Some(("root", "root")), 10),
            p("z", Some(("y", "x")), 3),
            p("y", Some(("x", "x")), 2),
            p("x", None, 1),
            p("alone", None, 5),
        ];
        let f = families(list.iter());
        assert_eq!(f.len(), 3);
        let root = &f["root"];
        let order: Vec<(&str, usize, Option<usize>)> = root.nodes.iter().map(|n| (n.id.as_str(), n.depth, n.parent)).collect();
        assert_eq!(order, [("root", 0, None), ("a", 1, Some(0)), ("c", 2, Some(1)), ("b", 1, Some(0))]);
        let chain: Vec<usize> = f["x"].nodes.iter().map(|n| n.depth).collect();
        assert_eq!(chain, [0, 1, 2]);
        assert_eq!(f["alone"].len(), 1);
    }

    #[test]
    fn a_version_whose_parent_is_gone_becomes_a_root_of_its_family() {
        let list = [p("a", Some(("gone", "gone")), 10), p("b", Some(("a", "gone")), 20), p("c", Some(("gone", "gone")), 30)];
        let f = families(list.iter());
        let order: Vec<(&str, usize)> = f["gone"].nodes.iter().map(|n| (n.id.as_str(), n.depth)).collect();
        assert_eq!(order, [("a", 0), ("b", 1), ("c", 0)]);
    }
}
