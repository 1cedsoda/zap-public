//! Taking back statements about fields and parameters, so that a design is carried over an edit instead of being built
//! again. The structure (instances, objects, links) stays; who changes that builds a new design.

use std::sync::{Arc, OnceLock};

use zap_base::diag::Span;

use super::{Design, Link, LinkSet, Node, PathMap};
use crate::Path;
use crate::field::Field;

impl Design {
    /// The field at `path` as it was declared, without a statement, a nominal or a default.
    pub fn reopen_field(&mut self, path: &Path) {
        if let Some(field) = self.fields.get_mut(path) {
            *field = Arc::new(Field::new(field.top().clone()));
        }
        self.nominals.remove(path);
    }

    /// Takes back [`Design::declare_field`].
    pub fn remove_field(&mut self, path: &Path) {
        if self.fields.remove(path).is_some() {
            self.taken.remove(path);
        }
        self.nominals.remove(path);
    }

    /// Takes back [`Design::record_param`].
    pub fn forget_param(&mut self, instance: &Path, name: &str) {
        // Looking first keeps the node shared with the design this one was cloned from.
        let has = |i: &super::Instance| i.params.contains_key(name);
        if self.instances.get(instance).is_some_and(has)
            && let Some(target) = self.instances.get_mut(instance)
        {
            target.params.remove(name);
        }
    }

    /// The design with every place where `to` says it is now; `None` once it says of one that it is nowhere. `to` must
    /// keep the order of places: which of two statements counts goes by it.
    #[must_use]
    pub fn at_places(&self, to: &dyn Fn(Span) -> Option<Span>) -> Option<Design> {
        let mut out = self.clone();
        // The names of the nets hold no places, what is wrong with them does.
        if out.netlist.get().is_some_and(|n| !n.diagnostics().is_empty()) {
            out.netlist = OnceLock::new();
        }
        let moves = |span: Span| to(span).map(|now| now != span);
        move_in(
            &mut out.instances,
            |i| moves(i.span),
            |i| {
                i.span = to(i.span)?;
                Some(())
            },
        )?;
        move_in(
            &mut out.collections,
            |(.., span)| moves(*span),
            |(.., span)| {
                *span = to(*span)?;
                Some(())
            },
        )?;
        move_in(
            &mut out.objects,
            |o| moves(o.span),
            |o| {
                o.span = to(o.span)?;
                Some(())
            },
        )?;
        let of_node = |node: &Node| Some(moves(node.span)? | node.nc.map_or(Some(false), moves)?);
        move_in(&mut out.nodes, of_node, |node| {
            node.span = to(node.span)?;
            if let Some(span) = &mut node.nc {
                *span = to(*span)?;
            }
            Some(())
        })?;
        // A place that is gone is noticed by `move_places`.
        let of_field = |field: &Arc<Field>| Some(field.places().any(|span| to(span) != Some(span)));
        move_in(&mut out.fields, of_field, |field| {
            Arc::make_mut(field).move_places(to)
        })?;
        for links in [&mut out.connections, &mut out.net_links, &mut out.field_links] {
            move_links(links, to)?;
        }
        Some(out)
    }
}

/// Changes the values that `moves` holds for moved, and leaves the rest shared with the map this one was cloned from.
/// `None` once one of the two says that a place is gone.
fn move_in<T: Clone>(
    map: &mut PathMap<T>,
    moves: impl Fn(&T) -> Option<bool>,
    change: impl Fn(&mut T) -> Option<()>,
) -> Option<()> {
    let mut paths = Vec::new();
    for (path, value) in map.iter() {
        if moves(value)? {
            paths.push(path.clone());
        }
    }
    for path in paths {
        if let Some(value) = map.get_mut(&path) {
            change(value)?;
        }
    }
    Some(())
}

fn move_links(links: &mut LinkSet, to: &dyn Fn(Span) -> Option<Span>) -> Option<()> {
    let mut moved = Vec::new();
    for link in links.iter() {
        let span = to(link.span)?;
        if span != link.span {
            moved.push(Link { span, ..link.clone() });
        }
    }
    for link in moved {
        // Links compare by their ends: `insert` alone would keep the old one.
        links.remove(&link);
        links.insert(link);
    }
    Some(())
}
