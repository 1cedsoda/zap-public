use zap_base::world::{DependencyId, Root};

use super::{LinkProblem, ProjectLinks};

#[test]
fn a_project_has_its_shortest_name() {
    let id = DependencyId::new;
    let root = |directory: &str| Root::Dependency(id(directory));
    let link = |from: Root, name: &str, to: &str| ((from, name.to_owned()), Ok(root(to)));
    let links = ProjectLinks {
        dependencies: [
            link(Root::Project, "blocks", "../blocks"),
            link(Root::Project, "same", "../blocks"),
            link(Root::Project, "rf", "../rf"),
            link(root("../blocks"), "common", "../common"),
            link(root("../blocks"), "radio", "../rf"),
            link(root("../common"), "deep", "../deep"),
            ((Root::Project, "gone".to_owned()), Err(LinkProblem::NotFound)),
        ]
        .into(),
        ..ProjectLinks::default()
    };
    let names = links.names();
    let names: Vec<(&str, &str)> = names
        .iter()
        .map(|(id, name)| (id.as_str(), name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("../blocks", "blocks"),
            ("../common", "blocks/common"),
            ("../deep", "blocks/common/deep"),
            ("../rf", "rf"),
        ]
    );
}
