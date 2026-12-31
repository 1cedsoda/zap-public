use zap_base::world::{IdeWorld, MemoryWorld, Root, VPath, World};

use super::ProjectWorld;

fn base() -> MemoryWorld {
    MemoryWorld::builder()
        .file("src/main.zap", "component Main {}\n")
        .file("std/units.zap", "// the project's own copy\n")
        .build()
        .unwrap()
}

fn resolve(world: &dyn World, path: &str) -> Option<zap_base::diag::FileId> {
    world.resolve(&Root::Project, &VPath::new(path).unwrap()).ok()
}

#[test]
fn std_is_mounted_over_the_base() {
    let world = ProjectWorld::new(base(), vec![("units.zap".to_owned(), "dim Length\n".to_owned())]);
    let units = resolve(&world, "std/units.zap").unwrap();
    assert!(world.is_std(units));
    assert_eq!(world.source(units).unwrap().text(), "dim Length\n");
    assert_eq!(world.path(units).unwrap().to_string(), "std/units.zap");
    assert_eq!(resolve(&world, "std/net.zap"), None);

    let main = resolve(&world, "src/main.zap").unwrap();
    assert!(!world.is_std(main));
    assert_ne!(main, units);
    assert_eq!(world.source(main).unwrap().text(), "component Main {}\n");
    assert_eq!(world.source(main).unwrap().id(), main);
    let base_main = ProjectWorld::<MemoryWorld>::to_base(main).unwrap();
    assert_eq!(ProjectWorld::<MemoryWorld>::from_base(base_main), Some(main));
    assert_eq!(ProjectWorld::<MemoryWorld>::to_base(units), None);
}

#[test]
fn files_list_hides_the_base_std() {
    let world = ProjectWorld::new(base(), vec![("net.zap".to_owned(), String::new())]);
    let paths: Vec<String> = world
        .files()
        .unwrap()
        .into_iter()
        .map(|id| world.path(id).unwrap().to_string())
        .collect();
    assert_eq!(paths, ["src/main.zap", "std/net.zap"]);
}

#[test]
fn unmounted_shows_the_base_std() {
    let world = ProjectWorld::unmounted(base());
    let units = resolve(&world, "std/units.zap").unwrap();
    assert!(!world.is_std(units));
    assert_eq!(world.source(units).unwrap().text(), "// the project's own copy\n");
}
