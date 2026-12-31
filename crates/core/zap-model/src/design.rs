use core::cmp::Ordering;
use core::hash::{Hash, Hasher};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use crate::field::{Field, FieldError, Narrowing, Origin, Prefer, ReplaceKind, ValueSet};
use zap_base::diag::Span;

use crate::fast::{FastSet, FxHasher};

/// A persistent map by path (structural sharing: cloning a design is cheap, and two designs share every
/// node one of them has not changed). Iterated in path order like a `BTreeMap`.
pub type PathMap<V> = imbl::OrdMap<Path, V>;
/// A persistent set of links, in link order.
pub type LinkSet = imbl::OrdSet<Link>;
/// The `taken` index: a persistent hash map, never iterated.
type TakenMap = imbl::GenericHashMap<
    Path,
    Taken,
    core::hash::BuildHasherDefault<FxHasher>,
    imbl::shared_ptr::DefaultSharedPtr,
>;
use crate::{ComponentDef, FieldDecl, InterfaceDef, Key, ModelError, Moves, Path, PortType, Segment, Value};

mod edit;
#[cfg(test)]
mod tests;

/// What a leaf net of the design is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    /// A port of a part: a physical pin.
    Pin,
    /// A port of a hierarchical instance (or of the top component): a named net inside that instance.
    Port,
    /// A net declared in a component body (`net vref`).
    Net,
}

/// One leaf net: a single `Net` reached by expanding ports and declarations down to nets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    /// The instance whose body declares the name (the top component is the root path).
    pub scope: Path,
    /// Declared an alias: may join another named net of its scope without a finding, and does not name it.
    pub alias: bool,
    /// Marked `nc`, with where (the smallest span when marked more than once).
    pub nc: Option<Span>,
    pub span: Span,
}

/// A declared port, net, interface or collection, before expansion into leaf nets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub ty: PortType,
    pub kind: NodeKind,
    pub scope: Path,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub def: String,
    pub span: Span,
    /// Parameter values as written, in plain form.
    pub params: BTreeMap<String, Value>,
}

impl Instance {
    /// The name of the component as its source declares it. A module whose arguments change its ports is several
    /// components of the model, `LedBar` and `LedBar#2`; only looking a component up needs the difference.
    pub fn type_name(&self) -> &str {
        self.def.split_once('#').map_or(&self.def, |(name, _)| name)
    }
}

/// A symmetric pair of paths; `a <= b` always, so the same connection written either way is one link.
/// Equality, order and hash look at the pair only: `span` says where the link is written (the smallest
/// span when it is written more than than once), it is not part of its identity.
#[derive(Clone, Debug)]
pub struct Link {
    pub a: Path,
    pub b: Path,
    pub span: Span,
}
impl Link {
    pub fn new(a: Path, b: Path, span: Span) -> Link {
        if a <= b {
            Link { a, b, span }
        } else {
            Link { a: b, b: a, span }
        }
    }
    fn pair(&self) -> (&Path, &Path) {
        (&self.a, &self.b)
    }
}

impl PartialEq for Link {
    fn eq(&self, other: &Link) -> bool {
        self.pair() == other.pair()
    }
}
impl Eq for Link {}
impl PartialOrd for Link {
    fn partial_cmp(&self, other: &Link) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Link {
    fn cmp(&self, other: &Link) -> Ordering {
        self.pair().cmp(&other.pair())
    }
}
impl Hash for Link {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.pair().hash(state);
    }
}

/// Inserts `link`, keeping the smaller span when the pair is already there, so the span does not depend
/// on the order of the statements.
pub(crate) fn insert_link(set: &mut LinkSet, link: Link) {
    if set.get(&link).is_none_or(|old| link.span < old.span) {
        // Links compare by their ends: `insert` alone would keep the old one.
        set.remove(&link);
        set.insert(link);
    }
}

/// A collection of instances (`let led: [Led; n]`, `let chan: {Ch: Channel}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Collection {
    Array(u32),
    Keyed(Vec<Key>),
}

impl Collection {
    fn segments(&self) -> Vec<Segment> {
        match self {
            Collection::Array(len) => (0..*len).map(Segment::Index).collect(),
            Collection::Keyed(keys) => keys.iter().cloned().map(Segment::Key).collect(),
        }
    }
}

/// The elaborated design as plain data, built statement by statement. Every map is ordered by path, and
/// connections are stored as sets, so every result is independent of the order of the builder calls.
#[derive(Clone, Default)]
pub struct Design {
    interfaces: BTreeMap<String, InterfaceDef>,
    components: BTreeMap<String, ComponentDef>,
    instances: PathMap<Instance>,
    collections: PathMap<(String, Collection, Span)>,
    objects: PathMap<Object>,
    nodes: PathMap<Node>,
    /// Shared with the designs cloned until a statement changes them.
    fields: PathMap<Arc<Field>>,
    /// The nominal of a field (spec section 6), in SI units: no part of its set, kept for display, the BOM
    /// value and the nominal simulation run.
    nominals: PathMap<zap_base::num::Bound>,
    connections: LinkSet,
    net_links: LinkSet,
    field_links: LinkSet,
    /// What every path that names an instance, collection, object or field names: the keys of those four
    /// maps.
    taken: TakenMap,
    /// The `moved old -> new` statements, absolute: what paths written before a rename now name.
    moves: Moves,
    /// Parts that sit on no board: a bought enclosure.
    off_board: BTreeSet<Path>,
    /// The parts that are drawn, laid out and checked but not fitted.
    left_out: BTreeSet<Path>,
    /// [`Design::netlist`] once somebody asked. It follows from `nodes` and `net_links` alone: whoever changes those
    /// empties it. Clones share it until then.
    pub(crate) netlist: OnceLock<Arc<crate::Netlist>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Taken {
    Instance,
    Collection,
    Object,
    Field,
}
impl core::fmt::Debug for Design {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Design")
            .field("interfaces", &self.interfaces)
            .field("components", &self.components)
            .field("instances", &self.instances)
            .field("collections", &self.collections)
            .field("objects", &self.objects)
            .field("nodes", &self.nodes)
            .field("fields", &self.fields)
            .field("nominals", &self.nominals)
            .field("connections", &self.connections)
            .field("net_links", &self.net_links)
            .field("field_links", &self.field_links)
            .field("moves", &self.moves)
            .finish()
    }
}

/// Everything one builder call adds, collected and checked before anything is inserted, so a call that
/// fails leaves the design unchanged.
#[derive(Default)]
struct Staged {
    paths: FastSet<Path>,
    instances: Vec<(Path, Instance)>,
    objects: Vec<(Path, Object)>,
    nodes: Vec<(Path, Node)>,
    fields: Vec<(Path, Field)>,
}
fn field_error(error: FieldError) -> ModelError {
    ModelError::field_statement(error)
}

fn mismatch(a: &Path, b: &Path) -> ModelError {
    ModelError::shape_mismatch(a.to_string(), b.to_string())
}

fn segments_of(ty: &PortType) -> Vec<Segment> {
    match ty {
        PortType::Array { len, .. } => (0..*len).map(Segment::Index).collect(),
        PortType::Keyed { keys, .. } => keys.iter().cloned().map(Segment::Key).collect(),
        PortType::Net | PortType::Interface(_) => Vec::new(),
    }
}

impl Design {
    pub fn new() -> Design {
        Design::default()
    }

    /// Whether `path` is a part that the board carries. Every other part is only bought.
    pub fn is_on_board(&self, path: &Path) -> bool {
        let part = self.instance(path).and_then(|i| self.component(&i.def));
        part.is_some_and(|def| def.part) && !self.off_board.contains(path)
    }

    /// Takes a part off the board.
    pub fn take_off_board(&mut self, path: Path) {
        self.off_board.insert(path);
    }

    /// The `moved old -> new` statements of the design, absolute.
    pub fn moves(&self) -> &Moves {
        &self.moves
    }

    /// Records the design's moves (the elaborator's, once the instance tree is complete).
    pub fn set_moves(&mut self, moves: Moves) {
        self.moves = moves;
    }

    /// Marks the instance at `path` as not fitted: it keeps its nets, its place and its designator, and is absent from
    /// everything that buys, places or simulates parts.
    pub fn leave_out(&mut self, path: Path) {
        self.left_out.insert(path);
    }

    /// Whether the part at `path` is put on the board.
    pub fn is_fitted(&self, path: &Path) -> bool {
        !self.left_out.contains(path)
    }
    /// `path` as it is called now: followed through a move when it names nothing in the design and a move
    /// covers it, else unchanged.
    pub fn current_path(&self, path: &Path) -> Path {
        if self.instance(path).is_some() {
            return path.clone();
        }
        self.moves.follow(path).map_or_else(|| path.clone(), |(_, p)| p)
    }

    // Definitions.

    /// Interfaces used by members must be defined first, which also rules out recursive interfaces.
    pub fn define_interface(&mut self, def: InterfaceDef) -> Result<(), ModelError> {
        def.check()?;
        if self.interfaces.contains_key(&def.name) {
            return Err(ModelError::duplicate_definition(def.name.clone()));
        }
        for ty in def.members.values() {
            self.check_type(ty)?;
        }
        self.interfaces.insert(def.name.clone(), def);
        Ok(())
    }

    pub fn define_component(&mut self, def: ComponentDef) -> Result<(), ModelError> {
        def.check()?;
        if self.components.contains_key(&def.name) {
            return Err(ModelError::duplicate_definition(def.name.clone()));
        }
        for ty in def.ports.values() {
            self.check_type(ty)?;
        }
        self.components.insert(def.name.clone(), def);
        Ok(())
    }

    fn check_type(&self, ty: &PortType) -> Result<(), ModelError> {
        match ty {
            PortType::Net => Ok(()),
            PortType::Interface(name) if self.interfaces.contains_key(name) => Ok(()),
            PortType::Interface(name) => Err(ModelError::unknown_interface(name.clone())),
            PortType::Array { elem, .. } | PortType::Keyed { elem, .. } => self.check_type(elem),
        }
    }

    pub fn interface(&self, name: &str) -> Option<&InterfaceDef> {
        self.interfaces.get(name)
    }
    pub fn component(&self, name: &str) -> Option<&ComponentDef> {
        self.components.get(name)
    }

    // Instances and declarations.

    /// Creates an instance of `def` at `path` with its ports, parameters and fields. The top component is
    /// instantiated at the root path; every other instance needs its enclosing instance first. On an error
    /// nothing is added.
    pub fn instantiate(&mut self, path: Path, def: &str, span: Span) -> Result<(), ModelError> {
        let mut staged = Staged::default();
        self.stage_instance(&mut staged, path, def, span)?;
        self.commit(staged);
        Ok(())
    }

    /// Instances `led[0]` to `led[n-1]`.
    pub fn instantiate_array(
        &mut self,
        path: Path,
        def: &str,
        len: u32,
        span: Span,
    ) -> Result<(), ModelError> {
        self.instantiate_collection(path, def, Collection::Array(len), span)
    }

    /// One instance per key, iterated in key order.
    pub fn instantiate_keyed(
        &mut self,
        path: Path,
        def: &str,
        keys: impl IntoIterator<Item = Key>,
        span: Span,
    ) -> Result<(), ModelError> {
        let mut keys: Vec<Key> = keys.into_iter().collect();
        keys.sort();
        keys.dedup();
        self.instantiate_collection(path, def, Collection::Keyed(keys), span)
    }

    fn instantiate_collection(
        &mut self,
        path: Path,
        def: &str,
        collection: Collection,
        span: Span,
    ) -> Result<(), ModelError> {
        self.check_collection(&path, def)?;
        let mut staged = Staged::default();
        for segment in collection.segments() {
            self.stage_instance(&mut staged, path.with(segment), def, span)?;
        }
        self.taken.insert(path.clone(), Taken::Collection);
        self.collections.insert(path, (def.to_owned(), collection, span));
        self.commit(staged);
        Ok(())
    }

    /// Registers an instance collection without its elements; the caller instantiates every element
    /// (`path[i]`, `path[key]`) with [`Design::instantiate`], each possibly with its own definition (when
    /// port shapes depend on per-element arguments). `def` names the component for display.
    /// A projection through the collection (`r.a` for every `r[i].a`) needs every element to give the
    /// projected object the same shape; [`Design::shape`] reports the first that differs.
    pub fn declare_collection(
        &mut self,
        path: Path,
        def: &str,
        collection: Collection,
        span: Span,
    ) -> Result<(), ModelError> {
        self.check_collection(&path, def)?;
        self.taken.insert(path.clone(), Taken::Collection);
        self.collections.insert(path, (def.to_owned(), collection, span));
        Ok(())
    }

    /// A net, interface or collection declared in the body of the instance that contains `path`.
    pub fn declare_net(&mut self, path: Path, ty: PortType, span: Span) -> Result<(), ModelError> {
        self.check_type(&ty)?;
        self.check_new(&path)?;
        let scope = path
            .scope()
            .ok_or_else(|| ModelError::missing_scope(path.to_string()))?;
        let mut staged = Staged::default();
        self.stage_object(&mut staged, path, &ty, NodeKind::Net, &scope, span)?;
        self.commit(staged);
        Ok(())
    }

    /// A field on a net, an interface or an instance (`field emc_zone: EmcZone on Net`).
    pub fn declare_field(&mut self, path: Path, decl: &FieldDecl) -> Result<(), ModelError> {
        let Some((_, owner)) = path.segments().split_last() else {
            return Err(ModelError::unknown_object(path.to_string()));
        };
        if !matches!(self.taken.get(owner), Some(Taken::Object | Taken::Instance)) {
            return Err(ModelError::unknown_object(
                Path::from_segments(owner.to_vec()).to_string(),
            ));
        }
        if self.taken.contains_key(&path) {
            return Err(ModelError::duplicate_path(path.to_string()));
        }
        let mut field = Field::new(decl.top.clone());
        if let Some(default) = &decl.default {
            field
                .must(default.clone(), Origin::default_at(decl.span))
                .map_err(field_error)?;
        }

        self.taken.insert(path.clone(), Taken::Field);
        self.fields.insert(path, Arc::new(field));
        Ok(())
    }

    fn taken(&self, path: &Path) -> bool {
        self.taken.contains_key(path)
    }

    /// Whether `path` names anything: an instance, a collection, an object, a field, a port, pin or net.
    pub fn names(&self, path: &Path) -> bool {
        path.is_root() || self.taken(path) || self.nodes.contains_key(path)
    }

    fn check_new(&self, path: &Path) -> Result<(), ModelError> {
        if self.taken(path) {
            return Err(ModelError::duplicate_path(path.to_string()));
        }
        if let Some(scope) = path.scope_segments()
            && !self.instances.contains_key(scope)
        {
            return Err(ModelError::missing_scope(path.to_string()));
        }
        Ok(())
    }

    fn check_collection(&self, path: &Path, def: &str) -> Result<(), ModelError> {
        if !self.components.contains_key(def) {
            return Err(ModelError::unknown_component(def.to_owned()));
        }
        self.check_new(path)
    }

    /// Reserves `path` for this call: free in the design and not staged twice.
    fn claim(&self, staged: &mut Staged, path: &Path) -> Result<(), ModelError> {
        if self.taken(path) || !staged.paths.insert(path.clone()) {
            return Err(ModelError::duplicate_path(path.to_string()));
        }
        Ok(())
    }

    fn commit(&mut self, staged: Staged) {
        self.netlist = OnceLock::new();
        self.taken
            .extend(staged.instances.iter().map(|(p, _)| (p.clone(), Taken::Instance)));
        self.taken
            .extend(staged.objects.iter().map(|(p, _)| (p.clone(), Taken::Object)));
        self.taken
            .extend(staged.fields.iter().map(|(p, _)| (p.clone(), Taken::Field)));
        self.instances.extend(staged.instances);
        self.objects.extend(staged.objects);
        self.nodes.extend(staged.nodes);
        self.fields
            .extend(staged.fields.into_iter().map(|(p, f)| (p, Arc::new(f))));
    }

    /// Stages an instance of `def` at `path` with its ports, parameters and fields.
    fn stage_instance(
        &self,
        staged: &mut Staged,
        path: Path,
        def: &str,
        span: Span,
    ) -> Result<(), ModelError> {
        let component = self
            .components
            .get(def)
            .ok_or_else(|| ModelError::unknown_component(def.to_owned()))?;
        self.check_new(&path)?;
        self.claim(staged, &path)?;
        let kind = if component.part {
            NodeKind::Pin
        } else {
            NodeKind::Port
        };
        for (name, ty) in &component.ports {
            self.stage_object(staged, path.child(name), ty, kind, &path, span)?;
        }
        for (name, decl) in component.params.iter().chain(component.fields.iter()) {
            self.stage_field(staged, path.child(name), decl)?;
        }
        staged.instances.push((
            path,
            Instance {
                def: def.to_owned(),
                span,
                params: BTreeMap::new(),
            },
        ));
        Ok(())
    }

    fn stage_object(
        &self,
        staged: &mut Staged,
        path: Path,
        ty: &PortType,
        kind: NodeKind,
        scope: &Path,
        span: Span,
    ) -> Result<(), ModelError> {
        self.claim(staged, &path)?;
        match ty {
            PortType::Net => staged.nodes.push((
                path.clone(),
                Node {
                    kind,
                    scope: scope.clone(),
                    alias: false,
                    nc: None,
                    span,
                },
            )),
            PortType::Interface(name) => {
                let def = self
                    .interfaces
                    .get(name)
                    .ok_or_else(|| ModelError::unknown_interface(name.clone()))?;
                for (member, member_ty) in &def.members {
                    self.stage_object(staged, path.child(member), member_ty, kind, scope, span)?;
                }
                for (field, decl) in &def.fields {
                    self.stage_field(staged, path.child(field), decl)?;
                }
            }
            PortType::Array { elem, .. } | PortType::Keyed { elem, .. } => {
                for segment in segments_of(ty) {
                    self.stage_object(staged, path.with(segment), elem, kind, scope, span)?;
                }
            }
        }
        staged.objects.push((
            path,
            Object {
                ty: ty.clone(),
                kind,
                scope: scope.clone(),
                span,
            },
        ));
        Ok(())
    }

    fn stage_field(&self, staged: &mut Staged, path: Path, decl: &FieldDecl) -> Result<(), ModelError> {
        self.claim(staged, &path)?;
        let mut field = Field::new(decl.top.clone());
        if let Some(default) = &decl.default {
            field
                .must(default.clone(), Origin::default_at(decl.span))
                .map_err(field_error)?;
        }
        staged.fields.push((path, field));
        Ok(())
    }

    // Statements.

    /// Narrows a field by intersection (`voltage: 4.5V .. 5.5V`).
    pub fn must(&mut self, field: &Path, set: ValueSet, origin: Origin) -> Result<Narrowing, ModelError> {
        let target = self
            .fields
            .get_mut(field)
            .ok_or_else(|| ModelError::unknown_field(field.to_string()))?;
        Arc::make_mut(target).must(set, origin).map_err(field_error)
    }

    /// `override`, a transform or `waive`: sets the field to `set`, keeping the statements it supersedes in
    /// the field's record (the only statement that does not narrow).
    pub fn replace(
        &mut self,
        field: &Path,
        kind: ReplaceKind,
        set: ValueSet,
        origin: Origin,
    ) -> Result<(), ModelError> {
        let target = self
            .fields
            .get_mut(field)
            .ok_or_else(|| ModelError::unknown_field(field.to_string()))?;
        Arc::make_mut(target)
            .replace(kind, set, origin)
            .map_err(field_error)
    }

    /// Adds a preference to a field; `depth` orders statements by scope (the innermost wins).
    pub fn prefer(
        &mut self,
        field: &Path,
        prefer: Prefer,
        origin: Origin,
        depth: u32,
    ) -> Result<(), ModelError> {
        let target = self
            .fields
            .get_mut(field)
            .ok_or_else(|| ModelError::unknown_field(field.to_string()))?;
        Arc::make_mut(target).prefer(prefer, origin, depth);
        Ok(())
    }

    /// Records the value of a parameter that is not a field (a discrete parameter: `Int`, `Bool`, an enum
    /// or struct value), as written in plain form.
    pub fn record_param(&mut self, instance: &Path, name: &str, value: Value) -> Result<(), ModelError> {
        let target = self
            .instances
            .get_mut(instance)
            .ok_or_else(|| ModelError::unknown_instance(instance.to_string()))?;
        target.params.insert(name.to_owned(), value);
        Ok(())
    }

    /// Records a parameter value of an instance and narrows the parameter field by its set.
    pub fn set_param(
        &mut self,
        instance: &Path,
        name: &str,
        value: Value,
        origin: Origin,
    ) -> Result<(), ModelError> {
        let def = &self
            .instances
            .get(instance)
            .ok_or_else(|| ModelError::unknown_instance(instance.to_string()))?
            .def;
        let is_param = self
            .components
            .get(def)
            .is_some_and(|c| c.params.contains_key(name));
        let field = instance.child(name);
        if !is_param {
            return Err(ModelError::unknown_field(field.to_string()));
        }
        if let Some(set) = value.to_set() {
            self.must(&field, set, origin)?;
        }
        if let Some(target) = self.instances.get_mut(instance) {
            target.params.insert(name.to_owned(), value);
        }
        Ok(())
    }

    /// `a ~ b`: symmetric. Nets join; interfaces of one kind connect member by member and unify their
    /// fields; collections of one shape connect element by element; a single object connects to every
    /// element of a collection. Paths may project through instance collections (`r.a` for every `r[i].a`).
    pub fn connect(&mut self, a: Path, b: Path, span: Span) -> Result<(), ModelError> {
        let mut nets = Vec::new();
        let mut fields = Vec::new();
        self.expand(&a, &b, &mut nets, &mut fields)?;
        self.netlist = OnceLock::new();
        insert_link(&mut self.connections, Link::new(a, b, span));
        for (x, y) in nets {
            insert_link(&mut self.net_links, Link::new(x, y, span));
        }
        for (x, y) in fields {
            insert_link(&mut self.field_links, Link::new(x, y, span));
        }
        Ok(())
    }

    /// Removes the connection `a ~ b` as written (either order); `false` if there is none. The expanded
    /// net and field links are derived again from the remaining connections; on an error nothing changes.
    pub fn disconnect(&mut self, a: &Path, b: &Path) -> Result<bool, ModelError> {
        let probe = Link::new(a.clone(), b.clone(), Span::DETACHED);
        if !self.connections.contains(&probe) {
            return Ok(false);
        }
        let mut net_links = LinkSet::new();
        let mut field_links = LinkSet::new();
        for link in self.connections.iter().filter(|link| **link != probe) {
            let mut nets = Vec::new();
            let mut fields = Vec::new();
            self.expand(&link.a, &link.b, &mut nets, &mut fields)?;
            for (x, y) in nets {
                insert_link(&mut net_links, Link::new(x, y, link.span));
            }
            for (x, y) in fields {
                insert_link(&mut field_links, Link::new(x, y, link.span));
            }
        }

        self.connections.remove(&probe);
        self.netlist = OnceLock::new();
        self.net_links = net_links;
        self.field_links = field_links;
        Ok(true)
    }

    /// Marks every leaf net under `path` as an alias.
    pub fn alias(&mut self, path: &Path) -> Result<(), ModelError> {
        self.netlist = OnceLock::new();
        for leaf in self.leaves(path)? {
            if let Some(node) = self.nodes.get_mut(&leaf) {
                node.alias = true;
            }
        }
        Ok(())
    }

    /// The leaf-net pairs `a ~ b` joins: by member for interfaces, by element for collections, a single
    /// object with every element of a collection. Errors as [`Design::connect`] does when the shapes do not
    /// fit (different interfaces, lengths or key sets).
    pub fn leaf_pairs(&self, a: &Path, b: &Path) -> Result<Vec<(Path, Path)>, ModelError> {
        let mut nets = Vec::new();
        let mut fields = Vec::new();
        self.expand(a, b, &mut nets, &mut fields)?;
        Ok(nets)
    }

    /// `port x = nc`: every leaf net under `path` is deliberately unconnected.
    pub fn nc(&mut self, path: &Path, span: Span) -> Result<(), ModelError> {
        self.netlist = OnceLock::new();
        for leaf in self.leaves(path)? {
            if let Some(node) = self.nodes.get_mut(&leaf) {
                node.nc = Some(node.nc.map_or(span, |old| old.min(span)));
            }
        }
        Ok(())
    }

    fn expand(
        &self,
        a: &Path,
        b: &Path,
        nets: &mut Vec<(Path, Path)>,
        fields: &mut Vec<(Path, Path)>,
    ) -> Result<(), ModelError> {
        let left = self.shape(a)?;
        let right = self.shape(b)?;
        match (&left, &right) {
            (PortType::Net, PortType::Net) => nets.push((a.clone(), b.clone())),
            (PortType::Interface(x), PortType::Interface(y)) => {
                if x != y {
                    return Err(mismatch(a, b));
                }
                let def = self
                    .interfaces
                    .get(x)
                    .ok_or_else(|| ModelError::unknown_interface(x.clone()))?;
                for member in def.members.keys() {
                    self.expand(&a.child(member), &b.child(member), nets, fields)?;
                }
                for field in def.fields.keys() {
                    fields.push((a.child(field), b.child(field)));
                }
            }
            (PortType::Array { len: n, .. }, PortType::Array { len: m, .. }) if n == m => {
                for segment in segments_of(&left) {
                    self.expand(
                        &self.element(a, segment.clone()),
                        &self.element(b, segment),
                        nets,
                        fields,
                    )?;
                }
            }
            (PortType::Keyed { keys: k, .. }, PortType::Keyed { keys: l, .. }) if k == l => {
                for segment in segments_of(&left) {
                    self.expand(
                        &self.element(a, segment.clone()),
                        &self.element(b, segment),
                        nets,
                        fields,
                    )?;
                }
            }
            (x, y) if x.is_collection() && !y.is_collection() => {
                for segment in segments_of(&left) {
                    self.expand(&self.element(a, segment), b, nets, fields)?;
                }
            }
            (x, y) if !x.is_collection() && y.is_collection() => {
                for segment in segments_of(&right) {
                    self.expand(a, &self.element(b, segment), nets, fields)?;
                }
            }
            _ => return Err(mismatch(a, b)),
        }
        Ok(())
    }

    /// The longest proper prefix of `path` that is an instance collection, and the rest.
    fn split_collection(&self, path: &Path) -> Option<(Path, Path)> {
        let segments = path.segments();
        (0..segments.len()).rev().find_map(|k| {
            let prefix = Path::from_segments(segments[..k].to_vec());
            // A projection names a member after the collection (`r.a`, `u.ch.in_p`), not a selector.
            let projects = matches!(segments.get(k), Some(Segment::Name(_)));
            let collection = self.collections.contains_key(&prefix)
                || (projects && self.objects.get(&prefix).is_some_and(|o| o.ty.is_collection()));
            collection.then(|| (prefix, Path::from_segments(segments[k..].to_vec())))
        })
    }

    /// The selectors of the instance collection or the collection object at `path`.
    fn collection_at(&self, path: &Path) -> Option<Collection> {
        if let Some((_, collection, _)) = self.collections.get(path) {
            return Some(collection.clone());
        }
        match &self.objects.get(path)?.ty {
            PortType::Array { len, .. } => Some(Collection::Array(*len)),
            PortType::Keyed { keys, .. } => Some(Collection::Keyed(keys.clone())),
            PortType::Net | PortType::Interface(_) => None,
        }
    }

    /// The element `segment` of the collection at `path`, also when `path` projects through instances.
    fn element(&self, path: &Path, segment: Segment) -> Path {
        if self.objects.contains_key(path) {
            return path.with(segment);
        }
        match self.split_collection(path) {
            Some((collection, rest)) => collection.with(segment).join(&rest),
            None => path.with(segment),
        }
    }

    /// The type of the object at `path`; a projection through an instance collection or a collection of
    /// interface values (`u.ch.in_p` for every `u.ch[i].in_p`) is a collection.
    pub fn shape(&self, path: &Path) -> Result<PortType, ModelError> {
        if let Some(object) = self.objects.get(path) {
            return Ok(object.ty.clone());
        }
        let Some((prefix, rest)) = self.split_collection(path) else {
            return Err(ModelError::unknown_object(path.to_string()));
        };
        let Some(collection) = self.collection_at(&prefix) else {
            return Err(ModelError::unknown_object(path.to_string()));
        };
        // Every element must have the same shape (elements may have their own definitions). An empty
        // collection has no element to take the type from; nothing expands through it, so `Net` stands in.
        let mut elems = collection
            .segments()
            .into_iter()
            .map(|segment| prefix.with(segment).join(&rest));
        let elem = match elems.next() {
            None => PortType::Net,
            Some(first) => {
                let first_ty = self.shape(&first)?;
                for other in elems {
                    if self.shape(&other)? != first_ty {
                        return Err(mismatch(&first, &other));
                    }
                }
                first_ty
            }
        };
        Ok(match collection {
            Collection::Array(len) => PortType::array(elem, len),
            Collection::Keyed(keys) => PortType::Keyed {
                elem: Box::new(elem),
                keys,
            },
        })
    }

    /// Every leaf net under `path`, in path order.
    pub fn leaves(&self, path: &Path) -> Result<Vec<Path>, ModelError> {
        let ty = self.shape(path)?;
        let mut out = Vec::new();
        match &ty {
            PortType::Net => out.push(path.clone()),
            PortType::Interface(name) => {
                let def = self
                    .interfaces
                    .get(name)
                    .ok_or_else(|| ModelError::unknown_interface(name.clone()))?;
                for member in def.members.keys() {
                    out.extend(self.leaves(&path.child(member))?);
                }
            }
            PortType::Array { .. } | PortType::Keyed { .. } => {
                for segment in segments_of(&ty) {
                    out.extend(self.leaves(&self.element(path, segment))?);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    // Reading.

    pub fn instances(&self) -> &PathMap<Instance> {
        &self.instances
    }
    pub fn instance(&self, path: &Path) -> Option<&Instance> {
        self.instances.get(path)
    }
    /// Instance collections: their component and shape, with the declaring span.
    pub fn collections(&self) -> &PathMap<(String, Collection, Span)> {
        &self.collections
    }
    pub fn objects(&self) -> &PathMap<Object> {
        &self.objects
    }
    pub fn nodes(&self) -> &PathMap<Node> {
        &self.nodes
    }
    pub fn fields(&self) -> &PathMap<Arc<Field>> {
        &self.fields
    }
    pub fn field(&self, path: &Path) -> Option<&Field> {
        self.fields.get(path).map(Arc::as_ref)
    }
    /// The nominal of the field at `path`, if a value with a nominal was stated for it.
    pub fn nominal(&self, path: &Path) -> Option<zap_base::num::Bound> {
        self.nominals.get(path).copied()
    }
    /// Records the nominal of a field; the first one recorded stays.
    pub fn set_nominal(&mut self, path: &Path, nominal: zap_base::num::Bound) {
        self.nominals.entry(path.clone()).or_insert(nominal);
    }
    /// Connections as written.
    pub fn connections(&self) -> &LinkSet {
        &self.connections
    }
    /// Connections expanded to leaf nets.
    pub fn net_links(&self) -> &LinkSet {
        &self.net_links
    }
    /// Field pairs unified by connecting interfaces.
    pub fn field_links(&self) -> &LinkSet {
        &self.field_links
    }
}
