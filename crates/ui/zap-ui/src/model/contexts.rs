//! What the selectors of the status bar offer (docs 19, "Viewing a submodule in a context"): the context the session
//! builds, which occurrence of a module in it is shown, and whose designators the canvases show.

use zap_protocol::context::{ContextList, ModuleInfo};
use zap_protocol::{DesignatorChoice, DesignatorRole, ModuleName};

/// Where a module can be looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The sheet of the instance at this design path.
    Instance(String),
    /// On its own, as the root of a build without a context.
    Alone(ModuleName),
}

/// One entry of the instance selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub place: Place,
}

/// The module whose code is in `file`; a facet file (`bar.pcb.zap`) belongs to the module of `bar.zap`.
pub fn of_file<'a>(list: &'a ContextList, file: &str) -> Option<&'a ModuleInfo> {
    let (dir, name) = file
        .rsplit_once('/')
        .map_or(("", file), |(dir, name)| (dir, name));
    let stem = name.split('.').next()?;
    let main = match dir {
        "" => format!("{stem}.zap"),
        dir => format!("{dir}/{stem}.zap"),
    };
    list.modules.iter().find(|m| m.module.file == main)
}

/// The module whose instance the sheet `sheet` draws.
pub fn of_sheet<'a>(list: &'a ContextList, sheet: &str) -> Option<&'a ModuleInfo> {
    list.modules
        .iter()
        .find(|m| m.instances.iter().any(|path| path == sheet))
}

/// The places `module` can be looked at, and which of them is shown. Nothing to choose is an empty list: one occurrence.
pub fn choices(list: &ContextList, module: &ModuleInfo, sheet: &str) -> (Vec<Choice>, Option<usize>) {
    let name = &module.module.name;
    let alone = list.module.as_ref() == Some(&module.module);
    if alone || module.instances.is_empty() {
        let own = Choice {
            label: t!("place-alone", name = name).into(),
            place: Place::Alone(module.module.clone()),
        };
        return (vec![own], alone.then_some(0));
    }
    if module.instances.len() < 2 {
        return (Vec::new(), None);
    }
    let shown = module.instances.iter().position(|path| path == sheet);
    let all = module.instances.iter().map(|path| Choice {
        label: match path.as_str() {
            "" => name.clone(),
            path => format!("{name} {path}"),
        },
        place: Place::Instance(path.clone()),
    });
    (all.collect(), shown)
}

/// Where a module is shown first: where it is shown already, else its first occurrence in path order.
pub fn first_place(list: &ContextList, module: &ModuleInfo, sheet: &str) -> Place {
    if list.module.as_ref() == Some(&module.module) {
        return Place::Instance(String::new());
    }
    match module.instances.iter().find(|path| *path == sheet) {
        Some(shown) => Place::Instance(shown.clone()),
        None => match module.instances.first() {
            Some(first) => Place::Instance(first.clone()),
            None => Place::Alone(module.module.clone()),
        },
    }
}

/// The context after the one in force, in the order of the project.
pub fn next_context(list: &ContextList) -> Option<&String> {
    let at = list
        .context
        .as_ref()
        .and_then(|now| list.contexts.iter().position(|c| c == now));
    let next = at.map_or(0, |i| (i + 1) % list.contexts.len().max(1));
    list.contexts.get(next)
}

/// One entry of the designator selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers {
    pub label: String,
    pub choice: DesignatorChoice,
}

/// The designators there are to look at, and which are shown: both roles of the context in force where they differ, and
/// those of every other context, for each copy of the board once its context is chosen. A single entry is no choice.
pub fn numbers(list: &ContextList) -> (Vec<Numbers>, Option<usize>) {
    let now = &list.designators;
    let mut out = Vec::new();
    let mut add = |context: Option<&String>, role, place: Option<&String>| {
        let label = match (context, role) {
            (None, DesignatorRole::Print) => t!("designators-print"),
            (None, DesignatorRole::Assembly) => t!("designators-assembly"),
            (Some(c), DesignatorRole::Print) => t!("designators-print-of", context = c),
            (Some(c), DesignatorRole::Assembly) => t!("designators-assembly-of", context = c),
        };
        out.push(Numbers {
            label: place.map_or_else(|| label.to_string(), |p| format!("{label}, {p}")),
            choice: DesignatorChoice {
                role,
                context: context.cloned(),
                place: place.cloned(),
            },
        });
    };
    const ROLES: [DesignatorRole; 2] = [DesignatorRole::Print, DesignatorRole::Assembly];
    for role in ROLES {
        let is_shown = now.context.is_none() && now.role == role;
        if role == DesignatorRole::Print || list.renumbers || is_shown {
            add(None, role, None);
        }
    }
    let others = list.contexts.iter().filter(|c| list.context.as_ref() != Some(c));
    let mut several = false;
    for context in others {
        let is_shown = now.context.as_ref() == Some(context);
        several |= is_shown && list.designator_places.len() > 1;
        for role in ROLES {
            match list.designator_places.as_slice() {
                places @ [_, _, ..] if is_shown => {
                    for place in places {
                        add(Some(context), role, Some(place));
                    }
                }
                _ => add(Some(context), role, None),
            }
        }
    }
    if out.len() < 2 {
        return (Vec::new(), None);
    }
    let shown = out.iter().position(|n| {
        let c = &n.choice;
        c.role == now.role && c.context == now.context && (!several || c.place == now.place)
    });
    (out, shown)
}

/// What the command `view.designators` asks for: what it does not name stays, and naming nothing is the other role.
pub fn switched(
    list: &ContextList,
    role: Option<&str>,
    context: Option<&str>,
    place: Option<&str>,
) -> DesignatorChoice {
    let now = &list.designators;
    let role = match (role, now.role) {
        (Some("print"), _) => DesignatorRole::Print,
        (Some(_), _) => DesignatorRole::Assembly,
        (None, role) if context.is_some() || place.is_some() => role,
        (None, DesignatorRole::Print) => DesignatorRole::Assembly,
        (None, DesignatorRole::Assembly) => DesignatorRole::Print,
    };
    let other = context.is_some_and(|c| now.context.as_deref() != Some(c));
    DesignatorChoice {
        role,
        context: context.map(str::to_owned).or_else(|| now.context.clone()),
        place: place
            .map(str::to_owned)
            .or_else(|| now.place.clone().filter(|_| !other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(file: &str, name: &str, instances: &[&str]) -> ModuleInfo {
        ModuleInfo {
            module: ModuleName {
                file: file.to_owned(),
                name: name.to_owned(),
            },
            instances: instances.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn list() -> ContextList {
        ContextList {
            contexts: ["Default", "Proto"].map(str::to_owned).to_vec(),
            context: Some("Proto".to_owned()),
            modules: vec![
                module("src/main.zap", "Main", &[""]),
                module("src/psu.zap", "Psu", &["aux.psu", "psu"]),
                module("src/spare.zap", "Spare", &[]),
            ],
            ..ContextList::default()
        }
    }

    #[test]
    fn a_module_is_found_by_its_files_and_its_sheets() {
        let list = list();
        let name = |m: Option<&ModuleInfo>| m.map(|m| m.module.name.clone());
        assert_eq!(name(of_file(&list, "src/psu.zap")).as_deref(), Some("Psu"));
        assert_eq!(name(of_file(&list, "src/psu.pcb.zap")).as_deref(), Some("Psu"));
        assert_eq!(name(of_file(&list, "src/contexts.zap")), None);
        assert_eq!(name(of_sheet(&list, "aux.psu")).as_deref(), Some("Psu"));
        assert_eq!(name(of_sheet(&list, "")).as_deref(), Some("Main"));
    }

    #[test]
    fn only_several_occurrences_or_none_are_a_choice() {
        let mut list = list();
        let [main, psu, spare] = <[ModuleInfo; 3]>::try_from(list.modules.clone()).unwrap();
        assert_eq!(choices(&list, &main, ""), (Vec::new(), None));
        let (all, shown) = choices(&list, &psu, "psu");
        let labels: Vec<&str> = all.iter().map(|c| c.label.as_str()).collect();
        assert_eq!((labels, shown), (vec!["Psu aux.psu", "Psu psu"], Some(1)));
        assert_eq!(
            first_place(&list, &psu, ""),
            Place::Instance("aux.psu".to_owned())
        );
        assert_eq!(first_place(&list, &psu, "psu"), Place::Instance("psu".to_owned()));

        let alone = Place::Alone(spare.module.clone());
        assert_eq!(first_place(&list, &spare, ""), alone);
        assert_eq!(choices(&list, &spare, "").1, None);
        list.module = Some(spare.module.clone());
        assert_eq!(choices(&list, &spare, "").1, Some(0));
    }

    #[test]
    fn the_designators_of_every_context_are_a_choice() {
        let mut list = list();
        let labels =
            |list: &ContextList| -> Vec<String> { numbers(list).0.into_iter().map(|n| n.label).collect() };
        let other = ["Designators: printed", "Default: printed", "Default: assembly"];
        assert_eq!(labels(&list), other);
        assert_eq!(numbers(&list).1, Some(0));
        list.renumbers = true;
        assert_eq!(labels(&list)[1], "Designators: assembly");
        list.renumbers = false;
        list.designators = switched(&list, Some("assembly"), Some("Default"), None);
        list.designator_places = ["board[0]", "board[1]"].map(str::to_owned).to_vec();
        list.designators.place = Some("board[1]".to_owned());
        let (all, shown) = numbers(&list);
        assert_eq!(all[shown.unwrap()].label, "Default: assembly, board[1]");
        assert_eq!(all.len(), 5);
        // A project with one context whose roles agree has nothing to choose.
        list.contexts = vec!["Proto".to_owned()];
        list.designators = DesignatorChoice::default();
        assert_eq!(numbers(&list), (Vec::new(), None));
    }

    #[test]
    fn switching_designators_keeps_what_is_not_named() {
        let mut list = list();
        let role = |choice: &DesignatorChoice| choice.role;
        assert_eq!(role(&switched(&list, None, None, None)), DesignatorRole::Assembly);
        list.designators = DesignatorChoice {
            role: DesignatorRole::Assembly,
            context: Some("Default".to_owned()),
            place: Some("board[1]".to_owned()),
        };
        let back = switched(&list, None, None, None);
        let want = DesignatorChoice {
            role: DesignatorRole::Print,
            ..list.designators.clone()
        };
        assert_eq!(back, want);
        let copy = switched(&list, None, None, Some("board[0]"));
        assert_eq!(
            (copy.role, copy.place.as_deref()),
            (DesignatorRole::Assembly, Some("board[0]"))
        );
        assert_eq!(switched(&list, None, Some("Proto"), None).place, None);
    }

    #[test]
    fn the_next_context_goes_round() {
        let mut list = list();
        assert_eq!(next_context(&list).map(String::as_str), Some("Default"));
        list.context = None;
        assert_eq!(next_context(&list).map(String::as_str), Some("Default"));
        list.contexts.clear();
        assert_eq!(next_context(&list), None);
    }
}
