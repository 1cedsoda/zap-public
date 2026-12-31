//! The trees of the left dock: the project's files, and the design (instances by hierarchy, nets).

use std::collections::{BTreeMap, BTreeSet};

use crate::kit::{IconName, TreeNode, natural_cmp};
use zap_client::Replica;
use zap_protocol::scene::PickKind;
use zap_protocol::{DependencyFile, MarkState};

use super::vcs;

/// Row id prefixes; [`super::Selected::from_row_id`] reads them back.
pub const INSTANCE: &str = "inst:";
pub const NET: &str = "net:";
pub const FILE: &str = "file:";
pub const DIR: &str = "dir:";
pub const INSTANCES_GROUP: &str = "group:instances";
pub const NETS_GROUP: &str = "group:nets";
pub const DEPENDENCIES_GROUP: &str = "group:dependencies";
/// `dependency:blocks`; the folders in it are `dependency:blocks:src`.
const DEPENDENCY: &str = "dependency:";

/// The project files as a tree of folders (first, by name) and files, each with the mark of its state in Git; a
/// folder has one for what is in it.
pub fn file_tree<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    states: &BTreeMap<&str, &MarkState>,
) -> Vec<TreeNode> {
    let mut root = Dir::default();
    for path in paths {
        root.add(path, path);
    }
    root.nodes(DIR, "", states)
}

/// The files of the projects this one depends on, below the name each has under `[dependencies]`; `None` without any.
/// A row stands for the path the file is opened with.
pub fn dependency_tree(files: &BTreeMap<String, DependencyFile>) -> Option<TreeNode> {
    let mut projects: BTreeMap<&str, Dir<'_>> = BTreeMap::new();
    for (path, file) in files {
        projects.entry(&file.name).or_default().add(&file.path, path);
    }
    if projects.is_empty() {
        return None;
    }
    let count = projects.len();
    let nodes = projects.into_iter().map(|(name, files)| {
        let id = format!("{DEPENDENCY}{name}");
        let children = files.nodes(&format!("{id}:"), "", &BTreeMap::new());
        TreeNode::new(id, name.to_owned())
            .icon(IconName::Library)
            .children(children)
    });
    let group = TreeNode::new(DEPENDENCIES_GROUP, t!("tree-dependencies")).icon(IconName::Library);
    Some(group.detail(count.to_string()).children(nodes))
}

/// A folder of a file tree.
#[derive(Default)]
struct Dir<'a> {
    dirs: BTreeMap<&'a str, Dir<'a>>,
    /// The path each file is opened with, by its name.
    files: BTreeMap<&'a str, &'a str>,
}

impl<'a> Dir<'a> {
    fn add(&mut self, shown: &'a str, opened: &'a str) {
        let (folders, name) = shown.rsplit_once('/').unwrap_or(("", shown));
        let mut dir = self;
        for folder in folders.split('/').filter(|f| !f.is_empty()) {
            dir = dir.dirs.entry(folder).or_default();
        }
        dir.files.insert(name, opened);
    }

    /// The rows of what is in this folder, whose path is `at`; `dirs` stands before the paths in the ids of folders.
    fn nodes(&self, dirs: &str, at: &str, states: &BTreeMap<&str, &MarkState>) -> Vec<TreeNode> {
        let folders = self.dirs.iter().map(|(name, sub)| {
            let path = match at {
                "" => (*name).to_owned(),
                at => format!("{at}/{name}"),
            };
            let within = format!("{path}/");
            let inside = states.iter().filter(|(p, _)| p.starts_with(&within));
            TreeNode::new(format!("{dirs}{path}"), (*name).to_owned())
                .icon(IconName::Folder)
                .mark(vcs::folder_mark(inside.map(|(_, state)| *state)))
                .children(sub.nodes(dirs, &path, states))
        });
        let files = self.files.iter().map(|(name, opened)| {
            TreeNode::new(format!("{FILE}{opened}"), (*name).to_owned())
                .icon(IconName::File)
                .mark(states.get(opened).map(|state| vcs::mark(state)))
        });
        folders.chain(files).collect()
    }
}
/// The design path split into its instance segments (`psu.r[2]` → `psu`, `r[2]`).
pub fn segments(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, c) in path.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '.' if depth == 0 => {
                out.push(&path[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&path[start..]);
    out
}

/// The instance paths and net names every subscribed scene can pick, sorted naturally.
pub fn design_names(replica: &Replica) -> (Vec<String>, Vec<String>) {
    let mut instances = BTreeSet::new();
    let mut nets = BTreeSet::new();
    // The image of a file names nets of the design it was made from, which may be an older one.
    let design = replica
        .scenes
        .values()
        .filter(|s| !matches!(s.view, zap_protocol::ViewKey::File { .. }));
    for scene in design {
        for (_, pick) in &scene.picks {
            match pick.kind {
                PickKind::Instance if !pick.name.is_empty() => {
                    instances.insert(pick.name.clone());
                }
                PickKind::Net if !pick.name.is_empty() => {
                    nets.insert(pick.name.clone());
                }
                _ => {}
            }
        }
    }
    let mut instances: Vec<String> = instances.into_iter().collect();
    let mut nets: Vec<String> = nets.into_iter().collect();
    instances.sort_by(|a, b| natural_cmp(a, b));
    nets.sort_by(|a, b| natural_cmp(a, b));
    (instances, nets)
}

/// Two roots: t!("tree-instances") (the hierarchy; a parent that is not itself pickable still gets a row) and
/// t!("tree-nets").
pub fn design_tree(replica: &Replica) -> Vec<TreeNode> {
    let (instances, nets) = design_names(replica);
    #[derive(Default)]
    struct Node {
        children: Vec<(String, Node)>,
    }
    let mut root = Node::default();
    for path in &instances {
        let mut node = &mut root;
        for segment in segments(path) {
            let index = match node.children.iter().position(|(s, _)| s == segment) {
                Some(index) => index,
                None => {
                    node.children.push((segment.to_owned(), Node::default()));
                    node.children.len() - 1
                }
            };
            node = &mut node.children[index].1;
        }
    }
    fn build(children: &[(String, Node)], prefix: &str) -> Vec<TreeNode> {
        children
            .iter()
            .map(|(segment, node)| {
                let path = if prefix.is_empty() {
                    segment.clone()
                } else {
                    format!("{prefix}.{segment}")
                };
                let mut row = TreeNode::new(format!("{INSTANCE}{path}"), segment.clone()).icon(
                    if node.children.is_empty() {
                        IconName::Cpu
                    } else {
                        IconName::ListTree
                    },
                );
                if !node.children.is_empty() {
                    row = row.detail(node.children.len().to_string());
                }
                row.children(build(&node.children, &path))
            })
            .collect()
    }
    let instance_rows = build(&root.children, "");
    let net_rows: Vec<TreeNode> = nets
        .iter()
        .map(|net| TreeNode::new(format!("{NET}{net}"), net.clone()).icon(IconName::Cable))
        .collect();
    vec![
        TreeNode::new(INSTANCES_GROUP, t!("tree-instances"))
            .icon(IconName::Cpu)
            .detail(instances.len().to_string())
            .children(instance_rows),
        TreeNode::new(NETS_GROUP, t!("tree-nets"))
            .icon(IconName::Cable)
            .detail(nets.len().to_string())
            .children(net_rows),
    ]
}
