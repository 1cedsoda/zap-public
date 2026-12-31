use super::model::{TreeModel, TreeNode};

fn sample() -> TreeModel {
    TreeModel::new(vec![
        TreeNode::new("top", "top").children([
            TreeNode::new("top/psu", "psu").children([
                TreeNode::new("top/psu/U1", "U1"),
                TreeNode::new("top/psu/C1", "C1"),
            ]),
            TreeNode::new("top/R1", "R1"),
        ]),
        TreeNode::new("lib", "lib"),
    ])
}

fn labels(model: &TreeModel) -> Vec<String> {
    model
        .flatten()
        .iter()
        .map(|r| format!("{}{}", "  ".repeat(r.depth), r.label))
        .collect()
}

#[test]
fn collapsed_tree_shows_only_roots() {
    let model = sample();
    assert_eq!(labels(&model), vec!["top", "lib"]);
    let rows = model.flatten();
    assert!(rows[0].has_children && !rows[0].expanded);
    assert!(!rows[1].has_children);
}

#[test]
fn expanding_shows_children_depth_first() {
    let mut model = sample();
    model.toggle("top");
    assert_eq!(labels(&model), vec!["top", "  psu", "  R1", "lib"]);
    model.toggle("top/psu");
    assert_eq!(
        labels(&model),
        vec!["top", "  psu", "    U1", "    C1", "  R1", "lib"]
    );
    let rows = model.flatten();
    assert_eq!(rows[2].parent, Some(1));
    assert_eq!(rows[1].parent, Some(0));
    assert_eq!(rows[0].parent, None);
}

#[test]
fn collapsing_a_parent_hides_expanded_descendants_but_remembers_them() {
    let mut model = sample();
    model.expand_all();
    assert_eq!(model.flatten().len(), 6);
    model.toggle("top");
    assert_eq!(labels(&model), vec!["top", "lib"]);
    model.toggle("top");
    assert_eq!(model.flatten().len(), 6, "psu is still expanded");
}

#[test]
fn reveal_expands_ancestors() {
    let mut model = sample();
    assert!(model.reveal("top/psu/C1"));
    assert!(model.flatten().iter().any(|r| r.id.as_ref() == "top/psu/C1"));
    assert!(
        !model.is_expanded("top/psu/C1"),
        "the node itself stays as it was"
    );
    assert!(!model.reveal("nope"));
}

#[test]
fn set_roots_drops_expansion_of_removed_nodes() {
    let mut model = sample();
    model.expand_all();
    model.set_roots(vec![
        TreeNode::new("top", "top").child(TreeNode::new("top/R1", "R1")),
    ]);
    assert!(model.is_expanded("top"));
    assert!(!model.is_expanded("top/psu"));
}
