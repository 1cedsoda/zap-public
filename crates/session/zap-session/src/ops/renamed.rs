//! Operations against a state in which some names were others: they mean the objects, not the names.
//!
//! Followed are the paths of objects and the component an operation is about. What an operation says as text of the
//! language (a pin, a statement, a value, a fact) stays: with an old name in it, it is refused as before.

use zap_protocol::op::{ObjectPath, Operation};

use crate::merge::rename::Rename;

/// `ops`, made before `renames`, with the names of now.
pub(super) fn follow(ops: &[Operation], renames: &[Rename]) -> Vec<Operation> {
    let mut ops = ops.to_vec();
    for op in &mut ops {
        match op {
            Operation::SetArgument { instance: path, .. }
            | Operation::SetField { instance: path, .. }
            | Operation::RenameDeclaration { path, .. }
            | Operation::RemoveInstance { instance: path }
            | Operation::MoveToModule { instance: path }
            | Operation::SwapPins { instance: path, .. }
            | Operation::SetPlacement { instance: path, .. }
            | Operation::SetSymbolPlacement { instance: path, .. }
            | Operation::AddOverride { path, .. }
            | Operation::OverridePlacement { path, .. }
            | Operation::AddNote { anchor: path, .. }
            | Operation::AddTodo { anchor: path, .. }
            | Operation::AddWaiver { anchor: path, .. }
            | Operation::SetModel { instance: path, .. } => follow_path(path, renames),
            Operation::AddInstance { in_component, .. }
            | Operation::AddImport { in_component, .. }
            | Operation::AddPort { in_component, .. }
            | Operation::AddAssert { in_component, .. }
            | Operation::Connect { in_component, .. }
            | Operation::Disconnect { in_component, .. }
            | Operation::AddTrack { in_component, .. }
            | Operation::SetTrackNode { in_component, .. }
            | Operation::AddTrackNode { in_component, .. }
            | Operation::SetFact { in_component, .. }
            | Operation::SetFactArgument { in_component, .. }
            | Operation::RemoveFact { in_component, .. }
            | Operation::SetTrackPath { in_component, .. }
            | Operation::RemoveTrack { in_component, .. }
            | Operation::SetWire { in_component, .. }
            | Operation::RemoveWire { in_component, .. }
            | Operation::SetLabel { in_component, .. }
            | Operation::RemoveLabel { in_component, .. }
            | Operation::SetLayout { in_component, .. }
            | Operation::RemoveLayout { in_component, .. } => {
                if let Some(new) = in_component.as_deref().and_then(|name| now(None, name, renames)) {
                    *in_component = Some(new.to_owned());
                }
            }
            // Its paths go from the root through instances: which component declares a name is not in them.
            Operation::SetArguments { .. }
            | Operation::SetSymbolStyle { .. }
            | Operation::SetContext { .. } => {}
        }
    }
    ops
}

/// What `name` of the component `scope`, or of the top level, is called now, if it was renamed.
fn now<'r>(scope: Option<&str>, name: &str, renames: &'r [Rename]) -> Option<&'r str> {
    let renamed = |r: &&Rename| r.scope.as_deref() == scope && r.old == name;
    renames.iter().find(renamed).map(|r| r.new.as_str())
}

/// The first name is one of the top level, the second one that the first declares, maybe with an index (`led[2]`).
fn follow_path(path: &mut ObjectPath, renames: &[Rename]) {
    // Renames name their scope as it was.
    let scope = path.first().map(str::to_owned);
    for (at, segment) in path.segments.iter_mut().take(2).enumerate() {
        let scope = scope.as_deref().filter(|_| at == 1);
        let (name, index) = segment.split_at(segment.find('[').unwrap_or(segment.len()));
        if let Some(new) = now(scope, name, renames) {
            *segment = format!("{new}{index}");
        }
    }
}
