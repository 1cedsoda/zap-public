//! Binding roles to the layers of a stackup for one side (`docs/07-layout.typ`, "Binding").

use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, Span};
use zap_model::Path;

use crate::layers::{BoardRole, LayerKind, Rel, Role, Side, SideKind, Stackup, codes};

#[cfg(test)]
mod tests;

/// What a role is bound to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    /// A layer of the stackup, by index (top to bottom).
    Physical(usize),
    /// A drawing layer of one side that every board has without it being in the stackup (courtyard, fab,
    /// assembly, glue).
    Drawing(SideKind, Side),
    /// A whole-board layer (outline, drills, route, v-score, dimensions, notes).
    Board(BoardRole),
    /// The board's layer for a custom role the stackup declares.
    Custom(String),
}

/// The roles a part on one side sees, bound to targets. Standard roles are derived from the stackup and the
/// side; explicit bindings (`on { rf: L4 }`) override them and survive [`Binding::for_child`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    side: Side,
    roles: BTreeMap<Role, Vec<Target>>,
    explicit: BTreeMap<Role, Vec<Target>>,
}

/// One role a component asks for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoleRequest {
    pub role: Role,
    /// An optional role that does not exist drops its geometry (reported) instead of being an error.
    pub optional: bool,
}

impl RoleRequest {
    pub fn required(role: Role) -> RoleRequest {
        RoleRequest {
            role,
            optional: false,
        }
    }

    pub fn optional(role: Role) -> RoleRequest {
        RoleRequest { role, optional: true }
    }
}

/// The outcome of [`Binding::require`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    pub targets: BTreeMap<Role, Vec<Target>>,
    /// Optional roles that do not exist; their geometry is dropped.
    pub dropped: Vec<Role>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Binding {
    /// The standard roles for a part mounted on `side`: `Near`/`Far` and `Inner(i)` from the copper layers
    /// counted from that side, per-side roles from the outer layers of each side, board roles and the
    /// stackup's custom roles. A role the stackup cannot supply (paste on a board without paste, `Far` on a
    /// one-layer board) is absent.
    pub fn standard(stackup: &Stackup, side: Side) -> Binding {
        let mut roles: BTreeMap<Role, Vec<Target>> = BTreeMap::new();
        let mut copper = stackup.copper();
        if side == Side::Bottom {
            copper.reverse();
        }
        if let Some(near) = copper.first() {
            roles.insert(Role::Near, vec![Target::Physical(*near)]);
        }
        if copper.len() >= 2
            && let Some(far) = copper.last()
        {
            roles.insert(Role::Far, vec![Target::Physical(*far)]);
        }
        for (i, index) in copper.iter().enumerate().skip(1) {
            if i + 1 < copper.len() {
                let i = u32::try_from(i).unwrap_or(u32::MAX);
                roles.insert(Role::Inner(i), vec![Target::Physical(*index)]);
            }
        }
        if !copper.is_empty() {
            let mut all = stackup.copper();
            all.sort_unstable();
            roles.insert(Role::AllCopper, all.into_iter().map(Target::Physical).collect());
        }
        for kind in SideKind::ALL.into_iter().filter(|k| *k != SideKind::Copper) {
            for rel in [Rel::Near, Rel::Far] {
                let physical_side = rel.on(side);
                let target = match kind.physical() {
                    Some(layer_kind) => stackup.outer(layer_kind, physical_side).map(Target::Physical),
                    None => Some(Target::Drawing(kind, physical_side)),
                };
                if let Some(target) = target {
                    roles.insert(Role::side(kind, rel), vec![target]);
                }
            }
        }
        for board in BoardRole::ALL {
            roles.insert(Role::Board(board), vec![Target::Board(board)]);
        }
        for name in stackup.custom_roles() {
            roles.insert(Role::Custom(name.clone()), vec![Target::Custom(name.clone())]);
        }
        Binding {
            side,
            roles,
            explicit: BTreeMap::new(),
        }
    }

    pub fn side(&self) -> Side {
        self.side
    }

    /// Geometry of a part bound here is mirrored (seen from the top): parts on the bottom.
    pub fn mirror(&self) -> bool {
        self.side.is_bottom()
    }

    /// The targets of a role, explicit bindings first; `None` if the role is not bound.
    pub fn get(&self, role: &Role) -> Option<&[Target]> {
        self.explicit
            .get(role)
            .or_else(|| self.roles.get(role))
            .map(Vec::as_slice)
    }

    /// The single physical layer a role is bound to, if it is bound to exactly one.
    pub fn physical(&self, role: &Role) -> Option<usize> {
        match self.get(role)? {
            [Target::Physical(i)] => Some(*i),
            _ => None,
        }
    }

    /// Binds `role` explicitly, overriding the standard binding. Every physical target must be a layer of
    /// `stackup`, and a copper role (`Near`, `Inner(i)`, ...) must be bound to copper layers; otherwise
    /// nothing is bound and the mistake is returned as a diagnostic at `at` (`layers.unknown_layer`,
    /// `layers.wrong_kind`), instead of travelling into exports as a layer that silently disappears.
    pub fn bind(
        &mut self,
        stackup: &Stackup,
        role: Role,
        targets: Vec<Target>,
        at: Span,
    ) -> Result<(), Diagnostic> {
        for target in &targets {
            let Target::Physical(index) = target else { continue };
            let Some(layer) = stackup.layer(*index) else {
                return Err(Diagnostic::error(
                    codes::UNKNOWN_LAYER,
                    at,
                    format!(
                        "`{role}` is bound to layer {index}, but stackup `{}` has {} layers",
                        stackup.name,
                        stackup.layers().len()
                    ),
                ));
            };
            if role.is_copper() && layer.kind != LayerKind::Copper {
                return Err(Diagnostic::error(
                    codes::WRONG_KIND,
                    at,
                    format!(
                        "the copper role `{role}` is bound to `{}`, a {} layer",
                        layer.name,
                        layer.kind.name()
                    ),
                ));
            }
        }
        self.explicit.insert(role, targets);
        Ok(())
    }

    /// [`Binding::bind`] by layer names, as the source writes it (`on { rf: L4 }`): an unknown name is a
    /// `layers.unknown_layer` diagnostic at `at`.
    pub fn bind_named(
        &mut self,
        stackup: &Stackup,
        role: Role,
        layers: &[&str],
        at: Span,
    ) -> Result<(), Diagnostic> {
        let mut targets = Vec::with_capacity(layers.len());
        for name in layers {
            let Some(index) = stackup.index_of(name) else {
                return Err(Diagnostic::error(
                    codes::UNKNOWN_LAYER,
                    at,
                    format!(
                        "`{role}` is bound to `{name}`, which stackup `{}` does not have",
                        stackup.name
                    ),
                ));
            };
            targets.push(Target::Physical(index));
        }
        self.bind(stackup, role, targets, at)
    }

    /// Every bound role with its targets, in role order.
    pub fn roles(&self) -> BTreeMap<Role, Vec<Target>> {
        let mut out = self.roles.clone();
        out.extend(self.explicit.iter().map(|(r, t)| (r.clone(), t.clone())));
        out
    }

    /// The binding of a nested block mounted on `relative` (its own top is this binding's side): standard
    /// roles are rebound for the composed side, explicit bindings pass down unchanged.
    pub fn for_child(&self, stackup: &Stackup, relative: Side) -> Binding {
        let mut child = Binding::standard(stackup, self.side.compose(relative));
        child.explicit = self.explicit.clone();
        child
    }

    /// Binds the roles an instance asks for. A missing required role is a `layers.missing_role` error at the
    /// instance; a missing optional one is dropped with a `layers.optional_dropped` warning. Requests are
    /// handled in role order, so the result does not depend on the order of `requests`.
    pub fn require(&self, stackup: &Stackup, requests: &[RoleRequest], instance: &Path) -> Bound {
        let mut sorted: Vec<&RoleRequest> = requests.iter().collect();
        sorted.sort();
        sorted.dedup_by(|a, b| a.role == b.role);
        let mut bound = Bound::default();
        for request in sorted {
            if let Some(targets) = self.get(&request.role) {
                bound.targets.insert(request.role.clone(), targets.to_vec());
                continue;
            }
            let why = missing_reason(stackup, &request.role, self.side);
            if request.optional {
                bound.dropped.push(request.role.clone());
                bound.diagnostics.push(
                    Diagnostic::warning(
                        codes::OPTIONAL_DROPPED,
                        Span::DETACHED,
                        format!(
                            "`{instance}` asks for the optional layer role `{}`, which stackup `{}` does not have; its geometry is dropped",
                            request.role, stackup.name
                        ),
                    )
                    .with_path(instance.to_string())
                    .with_hint(why),
                );
            } else {
                bound.diagnostics.push(
                    Diagnostic::error(
                        codes::MISSING_ROLE,
                        Span::DETACHED,
                        format!(
                            "`{instance}` needs the layer role `{}`, which stackup `{}` does not have",
                            request.role, stackup.name
                        ),
                    )
                    .with_path(instance.to_string())
                    .with_hint(why)
                    .with_hint("add the layer to the stackup, bind the role explicitly, or mark it optional"),
                );
            }
        }
        bound
    }
}

fn missing_reason(stackup: &Stackup, role: &Role, side: Side) -> String {
    let copper = stackup.copper_count();
    match role {
        Role::Near | Role::AllCopper => "the stackup has no copper layer".to_owned(),
        Role::Far => format!("the stackup has {copper} copper layer(s), so there is no far side copper"),
        Role::Inner(i) if copper < 3 => {
            format!("`Inner({i})` does not exist: the stackup has {copper} copper layer(s) and no inner ones")
        }
        Role::Inner(i) => format!(
            "`Inner({i})` does not exist: the stackup has {copper} copper layers, so `Inner(i)` exists for 1 <= i <= {}",
            copper - 2
        ),
        Role::PerSide(kind, rel) => match kind.physical() {
            Some(_) => format!(
                "there is no {} layer on the {} side",
                kind.name().to_lowercase(),
                rel.on(side).name()
            ),
            None => format!("`{role}` is a drawing role and always exists"),
        },
        Role::Board(_) => format!("`{role}` is a board role and always exists"),
        Role::Custom(name) => format!("the stackup declares no layer for the custom role `{name}`"),
    }
}
