use super::*;

#[test]
fn merge_create_then_edit_is_create() {
    let path = VPath::new("a.pcb.zap").unwrap();
    let mut a = TextEdits::new();
    let before = "place(a, at: (0mm, 0mm))\n";
    a.push_create(&path, before.to_owned()).unwrap();
    let mut b = TextEdits::new();
    let edit = TextEdit {
        start: 25,
        end: 25,
        insert: "place(b, at: (5mm, 0mm))\n".to_owned(),
    };
    b.push_edits(&path, vec![edit]).unwrap();
    let merged = a.merge(&b, &|_| None).unwrap();
    assert_eq!(
        merged.file(&path),
        Some(&FileChange::Create(
            "place(a, at: (0mm, 0mm))\nplace(b, at: (5mm, 0mm))\n".to_owned()
        ))
    );
}
