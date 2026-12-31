//! Operations on the design and write-back as minimal edits of the source; undo.
//!
//! Every front end produces [`Operation`](zap_protocol::op::Operation)s; this is the only place that turns them into text
//! (docs 12, "Operations: the one editing layer"; docs 11, "How the UI writes text").
//!
//! - [`apply`] computes the smallest edits of the calls, records and statements an operation names: comments and
//!   formatting of everything else stay. The result must parse without new syntax errors, a file that was as the
//!   formatter prints it stays so, and the design must have no new errors. [`check`] returns the edits and the
//!   diagnostics without refusing on those. Transactions ([`apply_transaction`]) merge several operations into one edit
//!   set ([`TextEdits::merge`]).
//! - [`Session`] applies transactions to a [`Project`] and keeps the journal: rebase, undo per participant, proposals.
//!
//! What an operation changes is found by its name in the design: a fact by its function and subject (its identity,
//! spec section 8.8) or the `let` that binds it, an item of a track by its `id`, a connection by its two ends. No
//! operation takes the number of a statement or of an argument. Facts go into the file of their facet
//! (`x.pcb.zap`, `x.sch.zap`), which is created when there is none, and the arguments of a call that the operation
//! does not speak about stay as they are.
//!
//! The edits are rough; `run` lets the formatter finish a file that was canonical before, so what the user sees is
//! what they would have typed.

mod apply;
mod bodies;
mod bulk;
mod catalog;
mod chain;
mod circuit;
pub mod codes;

mod context;
mod draft;
mod edits;
mod facts;
mod follow;
mod inside;
mod journal;
mod known;
mod module_layout;
mod names;
mod patched;
mod project;
mod renamed;
mod swap;
pub(crate) mod text;
mod tracks;
mod view;
mod visit;

use std::sync::Arc;

use zap_base::diag::{Diagnostic, Diagnostics, FileId, Severity, Span};
use zap_base::world::VPath;
use zap_build::Build;
use zap_lang::incr::KeyedProgram;
use zap_lang::query::codes::PATCH_NO_TARGET;
use zap_protocol::op::Operation;
use zap_protocol::rights::OpGroup;
use zap_syntax::format::{format, format_after};

use crate::merge;
use crate::ops::known::new_errors;
pub(crate) use view::ProjectView;

pub use apply::{CheckReport, apply, apply_transaction, check, check_transaction};
pub use catalog::{catalog, std_module};
pub use edits::{FileChange, FileEdit, TextEdits};
pub use journal::{Entry, KeptProposal, Outcome, ParticipantId, Session, Submission, Taken, Uncommitted};
pub use project::Project;

/// Findings about a design that is not finished yet. An operation may cause them: a part is added before it is
/// connected.
const UNFINISHED: [&str; 7] = [
    "assert.",
    "connect.port_unused",
    "connect.unmatched",
    "erc.",
    "field.",
    "moved.stale",
    "waive.",
];

/// What the layout and the drawing still say about a circuit that an operation changed; the user sees to it next.
const LEFT_BEHIND: [&str; 2] = ["layout.track_net", "sch.wire_net"];

/// A project as elaborated: what an operation reads and what its result is judged by.
struct State {
    build: Arc<Build>,
    program: Arc<KeyedProgram>,
    diagnostics: Diagnostics,
}

impl State {
    fn new(project: &Project) -> Result<State, Diagnostic> {
        let build = project.build().ok_or_else(|| {
            let message = format!("the root file `{}` does not exist", project.root());
            Diagnostic::error(codes::UNKNOWN_FILE, Span::DETACHED, message)
        })?;
        let program = Arc::clone(build.checked());
        let mut diagnostics = build.elaborated().diagnostics.clone();
        diagnostics.normalize();
        Ok(State {
            build,
            program,
            diagnostics,
        })
    }

    fn view<'a>(&'a self, project: &'a Project) -> ProjectView<'a> {
        ProjectView {
            project,
            checked: &self.program.checked,
            build: &self.build,
            design: self.build.design(),
            placements: &self.build.elaborated().placements,
        }
    }
}

/// Executes `ops` in order as one transaction; see [`crate::ops::check_transaction`].
pub(crate) fn run(project: &Project, ops: &[Operation]) -> Result<(CheckReport, Project), Diagnostic> {
    let before = State::new(project)?;
    let mut scratch = project.clone();
    let mut total = TextEdits::new();
    let mut last: Option<State> = None;
    let mut notes = Vec::new();
    for op in ops {
        let state = last.as_ref().unwrap_or(&before);
        let home = inside::home_of(&state.view(&scratch), op);
        let op = home.as_ref().unwrap_or(op);
        let (edits, said) = translate(&scratch, state, op)?;
        notes.extend(said);
        let edits = finished(&scratch, edits)?;
        total = total.merge(&edits, &|p| project.text(p))?;
        let mut next = scratch.with_edits(&edits)?;
        next.set_built(Some(Arc::clone(&state.build)));
        let result = State::new(&next)?;
        refuse_result((&scratch, state), op, (&next, &result))?;
        next.set_built(Some(Arc::clone(&result.build)));
        scratch = next;
        last = Some(result);
    }
    let after = last.map_or_else(|| before.diagnostics.clone(), |s| s.diagnostics);
    let mut new = new_errors(&before.diagnostics, project.world(), &after, scratch.world());
    let circuit = ops.iter().any(|op| op.group() == OpGroup::Circuit);
    new.retain(|d| {
        let code = d.code.as_str();
        !UNFINISHED.iter().any(|c| code.starts_with(c)) && !(circuit && LEFT_BEHIND.contains(&code))
    });
    let report = CheckReport {
        edits: total,
        diagnostics: after.into_vec(),
        new_errors: new,
        notes,
    };
    Ok((report, scratch))
}

/// [`patched::refuse_result`] of the project before and after `op`.
fn refuse_result(
    (old, before): (&Project, &State),
    op: &Operation,
    (new, after): (&Project, &State),
) -> Result<(), Diagnostic> {
    let (old, new) = (before.view(old), after.view(new));
    if matches!(op, Operation::MoveToModule { .. }) {
        module_layout::refuse_result(&old, &new)?;
    }
    if let Operation::SwapPins { instance, a, b } = op {
        swap::refuse_result(&old, &new, instance, [a, b])?;
    }
    let lost = |s: &State| s.diagnostics.iter().filter(|d| d.code == PATCH_NO_TARGET).count();
    patched::refuse_result(&old, op, &new, lost(after) > lost(before))
}
/// The rough edits of `op`, and its notes.
fn translate(
    project: &Project,
    state: &State,
    op: &Operation,
) -> Result<(TextEdits, Vec<Diagnostic>), Diagnostic> {
    let view = state.view(project);
    patched::refuse(&view, op)?;
    let mut draft = draft::Draft::new(&view);
    let of = |name: &Option<String>| view.module(name.as_deref());
    match op {
        Operation::SetArgument {
            instance,
            param,
            value_text,
        } => {
            circuit::set_argument(&mut draft, instance, param, value_text)?;
        }
        Operation::SetArguments {
            instances,
            param,
            value_text,
        } => bulk::set_arguments(&mut draft, instances, param, value_text)?,
        Operation::SetField {
            instance,
            field,
            value_text,
        } => {
            circuit::set_field(&mut draft, instance, field, value_text)?;
        }
        Operation::RenameDeclaration { path, new_name } => names::rename(&mut draft, path, new_name)?,
        Operation::AddInstance {
            component,
            name,
            args,
            in_component,
        } => {
            circuit::add_instance(&mut draft, &of(in_component)?, component, name, args)?;
        }
        Operation::AddImport { path, in_component } => {
            circuit::add_import(&mut draft, &of(in_component)?, path)?;
        }
        Operation::AddPort {
            name,
            type_text,
            net,
            in_component,
        } => {
            circuit::add_port(&mut draft, &of(in_component)?, name, type_text, *net)?;
        }
        Operation::AddAssert {
            condition,
            in_component,
        } => {
            circuit::add_assert(&mut draft, &of(in_component)?, condition)?;
        }
        Operation::SetSymbolStyle { style } => circuit::set_symbol_style(&mut draft, style)?,
        Operation::SetContext { fields, imports } => context::set_context(&mut draft, fields, imports)?,
        Operation::RemoveInstance { instance } => names::remove(&mut draft, instance)?,
        Operation::MoveToModule { instance } => module_layout::move_to_module(&mut draft, instance)?,
        Operation::SwapPins { instance, a, b } => swap::swap(&mut draft, instance, a, b)?,
        Operation::Connect { a, b, in_component } => circuit::connect(&mut draft, &of(in_component)?, a, b)?,
        Operation::Disconnect { a, b, in_component } => {
            circuit::disconnect(&mut draft, &of(in_component)?, a, b)?;
        }
        Operation::AddOverride {
            path,
            field,
            value_text,
        } => {
            circuit::add_override(&mut draft, path, field, value_text)?;
        }
        Operation::SetPlacement {
            instance,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked,
        } => {
            facts::place(
                &mut draft,
                instance,
                &facts::Pose::new((*x_nm, *y_nm), *rot_udeg, *side, *locked),
            )?;
        }
        Operation::OverridePlacement {
            path,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked,
        } => {
            let pose = facts::Pose::new((*x_nm, *y_nm), *rot_udeg, *side, *locked);
            facts::place_inside(&mut draft, path, &pose)?;
        }
        Operation::SetSymbolPlacement {
            instance,
            x_nm,
            y_nm,
            rot_udeg,
            mirror,
        } => {
            facts::place_symbol(&mut draft, instance, (*x_nm, *y_nm), *rot_udeg, *mirror)?;
        }
        Operation::AddNote { anchor, text } => facts::note(&mut draft, anchor, text)?,
        Operation::AddTodo {
            anchor,
            assignee,
            due,
            text,
        } => {
            facts::todo(&mut draft, anchor, assignee, due.as_deref(), text)?;
        }
        Operation::AddWaiver {
            code,
            anchor,
            reason,
            until,
        } => {
            facts::waive(&mut draft, code, anchor, reason, until.as_deref())?;
        }
        Operation::SetWire {
            in_component,
            a,
            b,
            via_nm,
        } => {
            facts::set_wire(&mut draft, &of(in_component)?, a, b, via_nm)?;
        }
        Operation::RemoveWire { in_component, a, b } => {
            facts::remove_wire(&mut draft, &of(in_component)?, a, b)?;
        }
        Operation::SetLabel {
            in_component,
            target,
            style,
        } => {
            facts::set_label(&mut draft, &of(in_component)?, target, style)?;
        }
        Operation::RemoveLabel { in_component, target } => {
            facts::remove_label(&mut draft, &of(in_component)?, target)?;
        }
        Operation::SetLayout {
            in_component,
            replace,
            statement,
        } => {
            let scope = of(in_component)?;
            facts::set_layout(&mut draft, &scope, replace.as_deref(), statement)?;
            follow::follow(&mut draft, &scope, op, statement)?;
        }
        Operation::RemoveLayout {
            in_component,
            statement,
        } => {
            facts::remove_layout(&mut draft, &of(in_component)?, statement)?;
        }
        Operation::AddTrack {
            in_component,
            name,
            from,
            to,
            vertices_nm,
            width_nm,
            layer,
            vias,
        } => {
            let track = tracks::NewTrack {
                name,
                ends: (from, to),
                vertices: vertices_nm,
                vias,
                width: *width_nm,
                layer: layer.as_deref(),
            };
            tracks::add(&mut draft, &of(in_component)?, &track)?;
        }
        Operation::SetTrackNode {
            in_component,
            track,
            node,
            x_nm,
            y_nm,
        } => {
            tracks::set_node(&mut draft, &of(in_component)?, track, node, (*x_nm, *y_nm))?;
        }
        Operation::AddTrackNode {
            in_component,
            track,
            after,
            node,
            x_nm,
            y_nm,
        } => {
            tracks::add_node(&mut draft, &of(in_component)?, track, after, node, (*x_nm, *y_nm))?;
        }
        Operation::SetTrackPath {
            in_component,
            track,
            after,
            before,
            items,
        } => {
            let stretch = (after.as_deref(), before.as_deref());
            tracks::set_path(&mut draft, &of(in_component)?, track, stretch, items)?;
        }
        Operation::SetFact {
            in_component,
            facet,
            statement,
        } => {
            facts::set_fact(&mut draft, &of(in_component)?, facet.as_deref(), statement)?;
        }
        Operation::SetFactArgument {
            in_component,
            fact,
            param,
            value_text,
        } => {
            facts::set_fact_argument(&mut draft, &of(in_component)?, fact, param, value_text.as_deref())?;
        }
        Operation::RemoveFact { in_component, fact } => {
            facts::remove_fact(&mut draft, &of(in_component)?, fact)?;
        }
        Operation::RemoveTrack { in_component, track } => {
            tracks::remove(&mut draft, &of(in_component)?, track)?;
        }
        Operation::SetModel {
            instance,
            path,
            at_nm,
            rot_udeg,
        } => {
            let stand = bodies::Stand {
                at: *at_nm,
                rot: *rot_udeg,
            };
            bodies::set_model(&mut draft, instance, path, &stand)?;
        }
    }
    let notes = std::mem::take(&mut draft.notes);
    let edits = draft.finish()?;
    patched::refuse_edits(&view, op, &edits)?;
    Ok((edits, notes))
}

/// `edits` with the formatter's hand in every file that was canonical before, and refused where they leave a new
/// syntax error.
fn finished(project: &Project, edits: TextEdits) -> Result<TextEdits, Diagnostic> {
    let mut out = TextEdits::new();
    for file in edits.files {
        match file.change {
            FileChange::Edit(edits) => {
                let old = project.text(&file.path).unwrap_or_default();
                let conflict = || {
                    let message = format!("the edits do not fit the text of `{}`", file.path);
                    Diagnostic::error(codes::EDIT_CONFLICT, Span::DETACHED, message)
                };
                let new = zap_base::diag::edits::apply(&old, &edits).ok_or_else(conflict)?;
                let is_canonical = project.is_canonical(&file.path, &old);
                let alone = match edits.as_slice() {
                    [edit] if is_canonical => format_after(&old, edit),
                    _ => None,
                };
                let formatted = alone.or_else(|| format(&new));
                // What can be formatted has no syntax errors.
                if formatted.is_none() {
                    check_syntax(&file.path, &old, &new)?;
                }
                match formatted {
                    Some(formatted) if is_canonical => {
                        if formatted == new {
                            out.push_edits(&file.path, edits)?;
                        } else {
                            out.push_edits(&file.path, merge::edits(&old, &formatted))?;
                        }
                        project.set_canonical(&file.path, formatted, true);
                    }
                    formatted => {
                        out.push_edits(&file.path, edits)?;
                        let is_canonical = formatted.as_ref() == Some(&new);
                        project.set_canonical(&file.path, new, is_canonical);
                    }
                }
            }
            FileChange::Create(text) => {
                check_syntax(&file.path, "", &text)?;
                out.push_create(&file.path, format(&text).unwrap_or(text))?;
            }
            // No operation deletes a file.
            FileChange::Delete(_) => {}
        }
    }
    Ok(out)
}

fn check_syntax(path: &VPath, old: &str, new: &str) -> Result<(), Diagnostic> {
    let errors = |text: &str| -> Vec<Diagnostic> {
        let parsed = zap_syntax::parse(FileId(0), text);
        let errors = parsed
            .diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error);
        errors.cloned().collect()
    };
    let after = errors(new);
    if after.len() <= errors(old).len() {
        return Ok(());
    }
    let first = after.first().map_or("", |d| d.message.as_str());
    let message = format!("the edit would leave a syntax error in `{path}`: {first}");
    Err(Diagnostic::error(codes::INVALID_RESULT, Span::DETACHED, message).with_path(path.to_string()))
}
