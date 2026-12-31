use std::collections::BTreeSet;

use gpui::SharedString;

use crate::kit::IconName;
use crate::theme::Severity;

/// A short coloured sign at the end of a row (a file that changed), with the words for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeMark {
    pub sign: SharedString,
    pub name: SharedString,
    pub tone: Severity,
}

impl TreeMark {
    pub fn new(sign: impl Into<SharedString>, name: impl Into<SharedString>, tone: Severity) -> TreeMark {
        TreeMark {
            sign: sign.into(),
            name: name.into(),
            tone,
        }
    }
}

/// A node of a tree (a hierarchy, nets, layers). `id` must be unique in the tree; it is what selection and
/// expansion refer to, so it survives re-ordering and filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub id: SharedString,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub icon: Option<IconName>,
    pub mark: Option<TreeMark>,
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> TreeNode {
        TreeNode {
            id: id.into(),
            label: label.into(),
            detail: None,
            icon: None,
            mark: None,
            children: Vec::new(),
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> TreeNode {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> TreeNode {
        self.icon = Some(icon);
        self
    }

    pub fn mark(mut self, mark: Option<TreeMark>) -> TreeNode {
        self.mark = mark;
        self
    }

    pub fn child(mut self, child: TreeNode) -> TreeNode {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = TreeNode>) -> TreeNode {
        self.children.extend(children);
        self
    }
}

/// One visible row of a flattened tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatRow {
    pub id: SharedString,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub icon: Option<IconName>,
    pub mark: Option<TreeMark>,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    /// Index of the parent's row in the flattened list.
    pub parent: Option<usize>,
}

/// A tree and which of its nodes are expanded. Flattening yields the visible rows in display order, which
/// a virtualized list then draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeModel {
    roots: Vec<TreeNode>,
    expanded: BTreeSet<SharedString>,
}

impl TreeModel {
    pub fn new(roots: Vec<TreeNode>) -> TreeModel {
        TreeModel {
            roots,
            expanded: BTreeSet::new(),
        }
    }

    pub fn roots(&self) -> &[TreeNode] {
        &self.roots
    }

    /// Replaces the nodes, keeping the expansion of ids that still exist.
    pub fn set_roots(&mut self, roots: Vec<TreeNode>) {
        self.roots = roots;
        let mut ids = BTreeSet::new();
        collect_ids(&self.roots, &mut ids);
        self.expanded.retain(|id| ids.contains(id));
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    pub fn set_expanded(&mut self, id: impl Into<SharedString>, expanded: bool) {
        let id = id.into();
        if expanded {
            self.expanded.insert(id);
        } else {
            self.expanded.remove(&id);
        }
    }

    pub fn toggle(&mut self, id: &str) {
        let expanded = self.is_expanded(id);
        self.set_expanded(SharedString::from(id.to_owned()), !expanded);
    }

    /// Expands every node with children.
    pub fn expand_all(&mut self) {
        let mut ids = BTreeSet::new();
        collect_parent_ids(&self.roots, &mut ids);
        self.expanded = ids;
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// The visible rows: every root, and the children of expanded nodes, depth first.
    pub fn flatten(&self) -> Vec<FlatRow> {
        let mut rows = Vec::new();
        self.flatten_into(&self.roots, 0, None, &mut rows);
        rows
    }

    fn flatten_into(&self, nodes: &[TreeNode], depth: usize, parent: Option<usize>, rows: &mut Vec<FlatRow>) {
        for node in nodes {
            let expanded = !node.children.is_empty() && self.expanded.contains(&node.id);
            let index = rows.len();
            rows.push(FlatRow {
                id: node.id.clone(),
                label: node.label.clone(),
                detail: node.detail.clone(),
                icon: node.icon,
                mark: node.mark.clone(),
                depth,
                has_children: !node.children.is_empty(),
                expanded,
                parent,
            });
            if expanded {
                self.flatten_into(&node.children, depth + 1, Some(index), rows);
            }
        }
    }

    /// Expands the ancestors of `id` so its row becomes visible. Returns whether the node exists.
    pub fn reveal(&mut self, id: &str) -> bool {
        let mut path = Vec::new();
        if !find_path(&self.roots, id, &mut path) {
            return false;
        }
        path.pop();
        for ancestor in path {
            self.expanded.insert(ancestor);
        }
        true
    }
}

fn collect_ids(nodes: &[TreeNode], ids: &mut BTreeSet<SharedString>) {
    for node in nodes {
        ids.insert(node.id.clone());
        collect_ids(&node.children, ids);
    }
}

fn collect_parent_ids(nodes: &[TreeNode], ids: &mut BTreeSet<SharedString>) {
    for node in nodes {
        if !node.children.is_empty() {
            ids.insert(node.id.clone());
            collect_parent_ids(&node.children, ids);
        }
    }
}

fn find_path(nodes: &[TreeNode], id: &str, path: &mut Vec<SharedString>) -> bool {
    for node in nodes {
        path.push(node.id.clone());
        if node.id.as_ref() == id || find_path(&node.children, id, path) {
            return true;
        }
        path.pop();
    }
    false
}
