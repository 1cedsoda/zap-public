//! Where a part is used: the designs of the project and of the projects it depends on, in every context each of them can be
//! built in.

use std::collections::BTreeSet;

use zap_base::world::{Root, VPath};
use zap_lang::project::Manifest;
use zap_model::Path;
use zap_solvers::parts::PartId;
use zap_solvers::supply::mpn_matches;

use crate::{Build, BuildOptions};

/// A design that has the part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Design {
    /// The dependency it belongs to, as findings name it (`../shared`); `None` for the project itself.
    pub project: Option<String>,
    /// `None` for the unnamed context.
    pub context: Option<String>,
    /// The module at its root.
    pub root: String,
    pub uses: Vec<Use>,
}

/// One instance of the part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub path: String,
    /// The component the design is built with there.
    pub component: String,
    /// The number it is bought by.
    pub part: Option<String>,
    pub fitted: bool,
}

/// Where a part is used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WhereUsed {
    pub designs: Vec<Design>,
    /// The designs nobody could look into, because they have errors: `../shared (Proto)`.
    pub unread: Vec<String>,
}

impl Build {
    /// The designs that have `part`: a component by its name (`Ap2112k33`), or a manufacturer's number, whether the source
    /// names it or the lock chose it.
    pub fn where_used(&self, part: &str) -> WhereUsed {
        let mut out = WhereUsed::default();
        self.uses_in_contexts(None, part, &mut out);
        let links = &self.options().links;
        let roots: BTreeSet<&Root> = links
            .dependencies
            .values()
            .filter_map(|l| l.as_ref().ok())
            .collect();
        for root in roots {
            let name = match root {
                Root::Project => continue,
                Root::Dependency(id) => id.to_string(),
                Root::Package(spec) => spec.to_string(),
            };
            let world = self.world();
            let manifest = VPath::new("zap.toml")
                .ok()
                .and_then(|path| world.resolve(root, &path).ok())
                .and_then(|file| Some(Manifest::parse(file, world.source(file).ok()?.text()).0));
            let main = manifest.as_ref().map_or("src/main.zap", |m| m.main());
            // A package of parts alone has no main file, and so no design.
            let main = VPath::new(main)
                .ok()
                .and_then(|path| world.resolve(root, &path).ok());
            let Some(main) = main else { continue };
            let options = BuildOptions {
                context: None,
                module: None,
                ..self.options().clone()
            };
            let build = Build::new(self.files().clone(), main, options);
            build.uses_in_contexts(Some(&name), part, &mut out);
        }
        out
    }

    fn uses_in_contexts(&self, project: Option<&str>, part: &str, out: &mut WhereUsed) {
        let names = self.context_names();
        let contexts: Vec<Option<String>> = match names.is_empty() {
            true => vec![None],
            false => names.into_iter().map(Some).collect(),
        };
        for context in contexts {
            let options = BuildOptions {
                context: context.clone(),
                module: None,
                ..self.options().clone()
            };
            let build = Build::new(self.files().clone(), self.root(), options);
            if !build.elaborated().elaborated {
                let wrong = build.elaborated().diagnostics.iter().any(|d| d.is_error());
                if wrong {
                    let project = project.unwrap_or("this project");
                    out.unread.push(match &context {
                        Some(context) => format!("{project} ({context})"),
                        None => project.to_owned(),
                    });
                }
                continue;
            }
            let uses = build.uses_of(part);
            if uses.is_empty() {
                continue;
            }
            let root = build.elaborated().design.instance(&Path::root());
            out.designs.push(Design {
                project: project.map(str::to_owned),
                context,
                root: root.map_or_else(String::new, |i| short(i.type_name())),
                uses,
            });
        }
    }

    fn uses_of(&self, part: &str) -> Vec<Use> {
        let design = &self.elaborated().design;
        let named = &self.as_written().elaborated().design;
        let part = part.trim();
        let is_component = |name: &str| name == part || short(name) == part;
        let is_number = |mpn: &str| !mpn.is_empty() && mpn_matches(part, mpn);
        let mut out = Vec::new();
        for (path, instance) in design.instances() {
            if path.is_root() {
                continue;
            }
            let written = named.instance(path);
            let bought = self.bought(path);
            let is_it = is_component(instance.type_name())
                || written.is_some_and(|i| is_component(i.type_name()))
                || bought.as_ref().is_some_and(|b| is_number(&b.mpn))
                || PartId::of(named, path).is_some_and(|p| is_number(&p.mpn));
            if is_it {
                out.push(Use {
                    path: path.to_string(),
                    component: short(instance.type_name()),
                    part: bought.map(|b| b.to_string()),
                    fitted: design.is_fitted(path),
                });
            }
        }
        out
    }
}

/// `Resistor` of `std::passive::Resistor`.
fn short(name: &str) -> String {
    name.rsplit("::").next().unwrap_or(name).to_owned()
}
