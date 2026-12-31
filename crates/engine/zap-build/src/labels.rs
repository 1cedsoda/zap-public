//! Whose designators a view shows ([`Shown`]): those of either role of the build, or those another context gives the same
//! module, such as a board with the numbers it has in a production run on a panel. Looking changes nothing: the board is
//! laid out, checked and pinned with its printed designators whatever a view shows.

use std::borrow::Cow;

use zap_geom::board::{Board, SilkCache, place_legends};
use zap_model::{Designators, Path};

use crate::designate::Role;
use crate::{Build, BuildOptions};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub role: Role,
    /// The context whose designators they are; the one the build is made in by default.
    pub context: Option<String>,
    /// Which instance in that context the build is looked at as, where it has several; the first by default.
    pub place: Option<Path>,
}

/// The designators a view shows, by the paths of the build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    /// Without the parts the other context does not have.
    pub texts: Designators,
    /// What the build itself gives each role.
    pub print: Designators,
    pub assembly: Designators,
    /// Where the other context has what is built, in path order.
    pub places: Vec<Path>,
    /// The one of `places` the texts are those of.
    pub place: Option<Path>,
}

/// Why there is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLabels {
    UnknownContext,
    /// The other context does not elaborate.
    Broken,
    /// Neither root is part of the other design.
    Unrelated,
}

/// Its file and name.
type Module = (String, String);

impl Build {
    /// The designators `shown` asks for. Another context is built for them.
    pub fn labels(&self, shown: &Shown) -> Result<Labels, NoLabels> {
        let numbering = self.designators();
        let own = Labels {
            texts: numbering.of(shown.role).clone(),
            print: numbering.print.clone(),
            assembly: numbering.assembly.clone(),
            ..Labels::default()
        };
        let Some(name) = shown
            .context
            .as_ref()
            .filter(|c| self.context_name().as_ref() != Some(c))
        else {
            return Ok(own);
        };
        if !self.context_names().contains(name) {
            return Err(NoLabels::UnknownContext);
        }
        let options = BuildOptions {
            context: Some(name.clone()),
            module: None,
            solve: Default::default(),
            ..self.options().clone()
        };
        let other = Build::new(self.files().clone(), self.root(), options);
        if !other.elaborated().elaborated {
            return Err(NoLabels::Broken);
        }
        self.labels_of(&other, shown, own)
    }

    fn labels_of(&self, other: &Build, shown: &Shown, own: Labels) -> Result<Labels, NoLabels> {
        let design = &self.elaborated().design;
        let numbers = other.designators().of(shown.role);
        let mut texts = Designators::default();
        let mut take = |here: &Path, there: &Path| {
            for (path, text) in numbers.iter() {
                if let Some(path) = path.below(there).map(|below| here.join(&below))
                    && design.instance(&path).is_some()
                {
                    texts.insert(path, text.to_owned());
                }
            }
        };
        let (mine, theirs) = (self.modules_at(), other.modules_at());
        let of_root = |all: &[(Path, Module)]| all.iter().find(|(p, _)| p.is_root()).map(|(_, m)| m.clone());
        let at = |all: &[(Path, Module)], module: Option<Module>| -> Vec<Path> {
            let found = all.iter().filter(|(_, m)| Some(m) == module.as_ref());
            found.map(|(p, _)| p.clone()).collect()
        };
        let places = at(&theirs, of_root(&mine));
        if let Some(first) = places.first() {
            let wanted = shown.place.as_ref().filter(|p| places.contains(p));
            let place = wanted.unwrap_or(first).clone();
            take(&Path::root(), &place);
            return Ok(Labels {
                texts,
                places,
                place: Some(place),
                ..own
            });
        }
        // The other context builds a part of this design: a board of the panel by itself.
        let copies = at(&mine, of_root(&theirs));
        if copies.is_empty() {
            return Err(NoLabels::Unrelated);
        }
        for copy in &copies {
            take(copy, &Path::root());
        }
        Ok(Labels { texts, ..own })
    }

    /// The module at each path of the design, in path order.
    fn modules_at(&self) -> Vec<(Path, Module)> {
        let program = &self.checked().checked.program;
        let instances = self.design().map_or(&[][..], |d| &d.instances).iter();
        let mut out: Vec<(Path, Module)> = instances
            .filter_map(|i| {
                let def = program.def(i.fragment.module);
                let file = program.file(def.file).path.to_string();
                Some((Path::parse(&i.path.to_string())?, (file, def.name.clone())))
            })
            .collect();
        out.sort();
        out
    }

    /// `board`, laid out from this build, with the designators of `labels` beside its parts.
    pub fn labelled<'b>(&self, board: &'b Board, labels: &Labels) -> Cow<'b, Board> {
        if labels.texts == labels.print {
            return Cow::Borrowed(board);
        }
        let (design, setup) = (&self.elaborated().design, self.setup());
        let mut out = board.clone();
        out.legends = {
            let cache = &mut SilkCache::default();
            place_legends(
                design,
                board,
                &setup.footprints,
                &labels.texts,
                &setup.legend,
                cache,
            )
            .0
        };
        Cow::Owned(out)
    }
}
