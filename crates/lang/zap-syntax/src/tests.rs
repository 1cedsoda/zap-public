use zap_base::diag::FileId;

use super::{NodePtr, SyntaxKind, parse};

#[test]
fn node_ptr_finds_every_node_again() {
    let text = "let x = 1\nmodule M() {\n  port a: Net\n  connect a, x\n}\n";
    let parsed = parse(FileId(1), text);
    assert!(parsed.diagnostics().is_empty(), "{:#?}", parsed.diagnostics());
    let root = parsed.syntax();
    for node in root.descendants() {
        let ptr = NodePtr::new(&node);
        let found = ptr.to_node(&root).unwrap();
        assert_eq!(
            (found.kind(), found.text_range()),
            (node.kind(), node.text_range())
        );
    }
}

#[test]
fn node_ptr_outside_the_tree_is_none() {
    let root = parse(FileId(1), "let x = 1\n").syntax();
    let kind = SyntaxKind::SOURCE_FILE;
    for (start, end) in [(8, 400), (9, 8), (8, 9)] {
        assert_eq!(NodePtr { kind, start, end }.to_node(&root), None);
    }
}
