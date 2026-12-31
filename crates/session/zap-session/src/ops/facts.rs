//! Facts: poses, the drawing, notes, tasks, waivers and the statements of the layout.

use zap_base::diag::Diagnostic;
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::board::Placement;
use zap_geom::sketch::Frame;
use zap_lang::query::facts::{Fact, Identity};
use zap_lang::query::value::Value;
use zap_lang::{Facet, FileIx, Ref, Space};
use zap_model::Placed;
use zap_protocol::op::{Area, Axis, Compare, LayoutStatement, ObjectPath, Side};
use zap_syntax::ast::{ExprKind, Stmt, StmtKind};

use super::circuit::set_override;
use super::draft::Draft;
use super::names::remove_name;
use super::view::{Call, Home, ProjectView, Scope, base_name, canonical, error, expr_text, string, unknown};
use super::visit;
use crate::ops::codes;
use crate::ops::text::decimal;

pub(super) fn mm(v: i64) -> String {
    decimal(v, 1_000_000, 6, "mm")
}

pub(super) fn point((x, y): (i64, i64)) -> String {
    format!("({}, {})", mm(x), mm(y))
}

pub(super) fn degrees(v: i64) -> String {
    decimal(v, 1_000_000, 6, "deg")
}

// ---- poses -------------------------------------------------------------------------------------------------------------------

/// The whole pose of a part, as a tool gives it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    pub at: (i64, i64),
    pub rot: i64,
    pub bottom: bool,
    pub locked: bool,
}

impl Pose {
    pub fn new(at: (i64, i64), rot: i64, side: Side, locked: bool) -> Pose {
        Pose {
            at,
            rot,
            bottom: side == Side::Bottom,
            locked,
        }
    }

    /// The arguments of `place`; what is the default is not written.
    fn arguments(&self) -> [(&'static str, Option<String>); 4] {
        [
            ("at", Some(point(self.at))),
            ("rot", (self.rot != 0).then(|| degrees(self.rot))),
            ("side", self.bottom.then(|| "bottom".to_owned())),
            ("locked", self.locked.then(|| "true".to_owned())),
        ]
    }

    /// The entries of an `override`: also a default where the fact says something else.
    fn entries(&self, fact: &Fact) -> Vec<(&'static str, String)> {
        let stated =
            |name: &str| !matches!(fact.value.field(name).map(Value::plain), None | Some(Value::None));
        let default = |name: &str| match name {
            "rot" => degrees(0),
            "side" => "top".to_owned(),
            _ => "false".to_owned(),
        };
        let all = self.arguments().into_iter();
        all.filter_map(|(name, value)| Some((name, value.or_else(|| stated(name).then(|| default(name)))?)))
            .collect()
    }
}

/// `place(x, ..)` for an instance of a module, in its layout file.
pub(super) fn place(draft: &mut Draft<'_, '_>, path: &ObjectPath, pose: &Pose) -> Result<(), Diagnostic> {
    let (scope, target) = own_instance(draft.view, path)?;
    set_pose(draft, &scope, &target, pose)
}

/// The module and the name of an instance or an element of one, which must stand in the module itself.
pub(super) fn own_instance<'a>(
    view: &ProjectView<'a>,
    path: &ObjectPath,
) -> Result<(Scope<'a>, String), Diagnostic> {
    let (scope, rest) = view.split(path)?;
    let [name] = rest.as_slice() else {
        let message =
            format!("`{path}` lies inside an instance; place it in its module, or override its placement");
        return Err(error(codes::INDIRECT_PATH, message).with_path(path.to_string()));
    };
    if !scope.declares(base_name(name)) && !makes(view, &scope, name) {
        return Err(unknown(path, "instance"));
    }
    Ok((scope, expr_text(name)?))
}

/// Whether the module has an instance of this name in the design.
fn makes(view: &ProjectView<'_>, scope: &Scope<'_>, name: &str) -> bool {
    let holder = view
        .design
        .and_then(|d| d.instances.get(an_instance(view, scope)?));
    let children = holder.iter().flat_map(|h| &h.fragment.children);
    children.into_iter().any(|c| c.path.to_string() == name)
}

/// Whether code makes `target`: what stands in a `gen` block or in the fragment of a function is no name of the module, so
/// neither a facet file nor a patch can state a fact about it.
pub(super) fn is_made_by_code(view: &ProjectView<'_>, scope: &Scope<'_>, target: &str) -> bool {
    let name = base_name(target.split('.').next().unwrap_or(target));
    match scope.declaration(name) {
        None => makes(view, scope, target),
        Some(at) => {
            let mut found = false;
            visit::statements(scope.module.body.stmts(), &mut |item| {
                if let visit::Item::Stmt(s) = item {
                    let around = s.span.file == at.file && s.span.start <= at.start && at.end <= s.span.end;
                    found |= around && matches!(s.kind, StmtKind::Gen(_));
                }
            });
            found
        }
    }
}

fn refuse_unnamed(view: &ProjectView<'_>, scope: &Scope<'_>, target: &str) -> Result<(), Diagnostic> {
    if !is_made_by_code(view, scope, target) {
        return Ok(());
    }
    let name = base_name(target.split('.').next().unwrap_or(target));
    let module = scope.name();
    let message =
        format!("code in `{module}` makes `{target}`, and a facet file of `{module}` cannot name it");
    let holder = view
        .design
        .and_then(|d| Some(d.instances.get(an_instance(view, scope)?)?.path.to_string()));
    let hint = match holder.filter(|h| !h.is_empty()) {
        Some(holder) => format!("place `{holder}.{target}` from the module that uses `{module}`"),
        None => format!(
            "make `{name}` a collection in the body of `{module}` (`let {name}: [M; n] = M(..)`), or move the code into \
             a module of its own: the module that uses that one can place what it makes"
        ),
    };
    Err(error(codes::READ_ONLY, message)
        .with_path(target.to_owned())
        .with_hint(hint))
}

pub(super) fn about<'a>(
    view: &ProjectView<'a>,
    scope: &Scope<'a>,
    module: &str,
    function: &str,
    target: &str,
) -> Vec<Call<'a>> {
    let calls = view.calls(scope, module, function).into_iter();
    calls
        .filter(|c| c.first().is_some_and(|a| view.canonical(&a.value) == target))
        .collect()
}

/// Sets each argument on the call that states it, else on the one that states the position, else on the first.
fn set_across<'a>(
    draft: &mut Draft<'_, 'a>,
    calls: &[Call<'a>],
    arguments: &[(&'static str, Option<String>)],
) {
    let main = calls.iter().position(|c| c.arg("at").is_some()).unwrap_or(0);
    for (i, call) in calls.iter().enumerate() {
        let mine: Vec<(&str, Option<String>)> = arguments
            .iter()
            .filter(
                |(name, _)| match calls.iter().position(|c| c.arg(name).is_some()) {
                    Some(at) => at == i,
                    None => i == main,
                },
            )
            .cloned()
            .collect();
        draft.set_arguments(call, &mine);
    }
}

fn call_text(function: &str, target: &str, arguments: &[(&'static str, Option<String>)]) -> String {
    let mut out = format!("{function}({target}");
    for (name, value) in arguments {
        if let Some(value) = value {
            out.push_str(&format!(", {name}: {value}"));
        }
    }
    out.push(')');
    out
}

fn set_pose<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    target: &str,
    pose: &Pose,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let calls = about(view, scope, "layout", "place", target);
    if !calls.is_empty() {
        set_across(draft, &calls, &pose.arguments());
        return Ok(());
    }
    // Code, or one call for a whole collection, states it: only an override speaks about this one alone.
    if let Some(fact) = stated_pose(view, scope, "", target) {
        draft.import_lengths(scope);
        return set_override(
            draft,
            scope,
            &selector(view, scope, "", fact),
            &pose.entries(fact),
        );
    }
    refuse_unnamed(view, scope, target)?;
    draft.add_fact(
        scope,
        Facet::Layout,
        "place",
        &call_text("place", target, &pose.arguments()),
    )
}

/// An instance of the module in the design; what the module states is the same in all of them.
pub(super) fn an_instance(view: &ProjectView<'_>, scope: &Scope<'_>) -> Option<usize> {
    view.design?
        .instances
        .iter()
        .position(|i| i.fragment.module == scope.def)
}

/// The fact that states the position of `target`, a name in the instance `inside` of the module.
pub(super) fn stated_pose<'a>(
    view: &ProjectView<'a>,
    scope: &Scope<'a>,
    inside: &str,
    target: &str,
) -> Option<&'a Fact> {
    let design = view.design?;
    let holder = design.instances.get(an_instance(view, scope)?)?;
    let wanted = join(&holder.path.to_string(), inside);
    let at = design
        .instances
        .iter()
        .position(|i| i.path.to_string() == wanted)?;
    let placement = view.program().std_def("layout", Space::Value, "Placement")?;
    let children = &design.instances.get(at)?.fragment.children;
    let is_target = |fact: &Fact| match fact.value.field("subject").map(Value::plain) {
        Some(Value::Instance(child)) => children
            .get(*child as usize)
            .is_some_and(|c| c.path.to_string() == target),
        Some(Value::Object(path)) => path.to_string() == target,
        _ => false,
    };
    let facts = design
        .facts()
        .filter(|(i, f)| *i == at && f.value.def == placement && f.by.is_none());
    facts
        .map(|(_, f)| f)
        .find(|f| is_target(f) && !matches!(f.value.field("at").map(Value::plain), None | Some(Value::None)))
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() || b.is_empty() {
        format!("{a}{b}")
    } else {
        format!("{a}.{b}")
    }
}

/// `bar#place@led[2]`, with the facet where the drawing has a fact of the same name.
pub(super) fn selector(view: &ProjectView<'_>, scope: &Scope<'_>, inside: &str, fact: &Fact) -> String {
    let name = fact.identity.to_string();
    let wanted = view.design.and_then(|d| {
        Some(join(
            &d.instances.get(an_instance(view, scope)?)?.path.to_string(),
            inside,
        ))
    });
    let twice = view.design.is_some_and(|d| {
        let same = |f: &Fact, identity: &Identity| f.identity == *identity && f.by.is_none();
        let of = d.instances.iter().filter(|i| Some(i.path.to_string()) == wanted);
        of.flat_map(|i| i.fragment.facts.iter())
            .filter(|f| same(f, &fact.identity))
            .count()
            > 1
    });
    let name = name.trim_start_matches('#');
    if twice {
        format!("{inside}#{}::{name}", fact.facet)
    } else {
        format!("{inside}#{name}")
    }
}

/// The pose of something inside an instance, given in the frame of the module the path starts in.
pub(super) fn place_inside(
    draft: &mut Draft<'_, '_>,
    path: &ObjectPath,
    pose: &Pose,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (scope, rest) = view.split(path)?;
    let [inside @ .., name] = rest.as_slice() else {
        return Err(unknown(path, "instance"));
    };
    let first = rest.first().map_or("", String::as_str);
    if !scope.declares(base_name(first)) && !makes(view, &scope, first) {
        return Err(unknown(path, "instance"));
    }
    if inside.is_empty() {
        return place(draft, path, pose);
    }
    let (inside, name) = (expr_text(&inside.join("."))?, expr_text(name)?);
    let pose = in_frame_of(view, &scope, &inside, pose).ok_or_else(|| {
        let message = format!("the position of `{path}` in `{inside}` cannot be given in nanometres");
        error(codes::INVALID_VALUE, message).with_path(path.to_string())
    })?;
    if let Some(fact) = stated_pose(view, &scope, &inside, &name) {
        let selector = selector(view, &scope, &inside, fact);
        draft.import_lengths(&scope);
        return set_override(draft, &scope, &selector, &pose.entries(fact));
    }
    set_pose(draft, &scope, &join(&inside, &name), &pose)
}

/// A pose in the frame of the module as one in the frame of the instance `inside`.
pub(super) fn in_frame_of(
    view: &ProjectView<'_>,
    scope: &Scope<'_>,
    inside: &str,
    pose: &Pose,
) -> Option<Pose> {
    let holder = view
        .design
        .and_then(|d| Some(d.instances.get(an_instance(view, scope)?)?.path.to_string()));
    let placed = |path: &str| -> Option<&Placed> {
        let path = join(holder.as_deref().unwrap_or(""), path);
        let all = view.placements;
        all.iter().find(|(p, _)| p.to_string() == path).map(|(_, p)| p)
    };
    let mut frame = Frame::IDENTITY;
    let mut turned_over = false;
    let segments = ObjectPath::parse(inside).segments;
    for end in 1..=segments.len() {
        let Some(placed) = placed(&segments[..end].join(".")) else {
            continue;
        };
        frame = Placement::from_placed(placed).frame().then(&frame)?;
        turned_over ^= placed.bottom;
    }
    let mut wanted = Frame::new(
        Vec2::new(Nm(pose.at.0), Nm(pose.at.1)),
        Angle(pose.rot),
        pose.bottom,
    );
    let bottom = pose.bottom != turned_over;
    if (bottom != frame.mirror) != pose.bottom {
        // In a mirrored module a package is not a mirror image, see `Placements::world`.
        let own_x = Frame::new(Vec2::new(Nm::ZERO, Nm::ZERO), Angle(Angle::FULL_TURN.0 / 2), true);
        wanted = own_x.then(&wanted)?;
    }
    let local = wanted.then(&frame.inverse()?)?;
    let origin = local.apply_point(Point2::ORIGIN)?;
    Some(Pose {
        at: (origin.x.0, origin.y.0),
        rot: local.rotation.normalized().0,
        bottom,
        locked: pose.locked,
    })
}

/// `place(x, ..)` for a symbol, in the schematic file.
pub(super) fn place_symbol(
    draft: &mut Draft<'_, '_>,
    path: &ObjectPath,
    at: (i64, i64),
    rot: Option<i64>,
    mirror: bool,
) -> Result<(), Diagnostic> {
    if let Some(rot) = rot.filter(|rot| rot % 90_000_000 != 0) {
        return Err(error(
            codes::INVALID_VALUE,
            format!("a symbol turns by multiples of 90deg, not {}", degrees(rot)),
        ));
    }
    let view = draft.view;
    let (scope, target) = view.scoped(path)?;
    let arguments = [
        ("at", Some(point(at))),
        ("rot", rot.map(degrees)),
        ("mirror", mirror.then(|| "true".to_owned())),
    ];
    // What placed it beside something else no longer does; the pose takes its place.
    let mut nears = about(view, &scope, "relations", "near", &target);
    nears.retain(|near| in_facet(view, near, Facet::Schematic));
    let calls = about(view, &scope, "schematic", "place", &target);
    let replaced = nears.first().filter(|_| calls.is_empty());
    if let Some(near) = replaced {
        draft.replace(
            near.file,
            near.stmt.span,
            &call_text("place", &target, &arguments),
        );
    }
    for near in nears.iter().skip(usize::from(replaced.is_some())) {
        draft.remove_statement(near.file, near.stmt);
    }
    if replaced.is_some() {
        return Ok(());
    }
    if calls.is_empty() {
        refuse_unnamed(view, &scope, &target)?;
        return draft.add_fact(
            &scope,
            Facet::Schematic,
            "place",
            &call_text("place", &target, &arguments),
        );
    }
    set_across(draft, &calls, &arguments);
    Ok(())
}

fn in_facet(view: &ProjectView<'_>, call: &Call<'_>, facet: Facet) -> bool {
    view.program()
        .file(call.file)
        .facet
        .is_some_and(|(f, _)| f == facet)
}

// ---- the drawing ----------------------------------------------------------------------------------------------------------

fn wires<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, a: &str, b: &str) -> Vec<Call<'a>> {
    let calls = view.calls(scope, "schematic", "wire").into_iter();
    let end = |c: &Call<'a>, name| c.arg(name).map(|a| view.canonical(&a.value));
    let joins = |c: &Call<'a>| {
        let ends = (end(c, "from"), end(c, "to"));
        let is = |x: &str, y: &str| ends.0.as_deref() == Some(x) && ends.1.as_deref() == Some(y);
        is(a, b) || is(b, a)
    };
    calls.filter(joins).collect()
}

/// `wire(a, to: b, via: [..])`. A wire that is drawn from `b` to `a` keeps its ends and gets the points the other way.
pub(super) fn set_wire<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    a: &str,
    b: &str,
    via: &[(i64, i64)],
) -> Result<(), Diagnostic> {
    let (a, b) = (expr_text(a)?, expr_text(b)?);
    let list = |points: Vec<String>| (!points.is_empty()).then(|| format!("[{}]", points.join(", ")));
    let points = || via.iter().map(|p| point(*p));
    if let Some(call) = wires(draft.view, scope, &a, &b).first() {
        let forward = call
            .arg("from")
            .is_some_and(|arg| draft.view.canonical(&arg.value) == a);
        let via = if forward {
            points().collect()
        } else {
            points().rev().collect()
        };
        draft.set_arguments(call, &[("via", list(via))]);
        return Ok(());
    }
    let arguments = [("to", Some(b)), ("via", list(points().collect()))];
    draft.add_fact(
        scope,
        Facet::Schematic,
        "wire",
        &call_text("wire", &a, &arguments),
    )
}

pub(super) fn remove_wire<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    a: &str,
    b: &str,
) -> Result<(), Diagnostic> {
    let (a, b) = (expr_text(a)?, expr_text(b)?);
    if !drop_wires(draft, scope, &a, &b) {
        let message = format!("the schematic file draws no wire between `{a}` and `{b}`");
        return Err(error(codes::NOT_CONNECTED, message));
    }
    Ok(())
}

/// Removes the wires drawn between two points; whether there was one.
pub(super) fn drop_wires<'a>(draft: &mut Draft<'_, 'a>, scope: &Scope<'a>, a: &str, b: &str) -> bool {
    let found = wires(draft.view, scope, a, b);
    for call in &found {
        draft.remove_statement(call.file, call.stmt);
    }
    !found.is_empty()
}

const LABEL_STYLES: [&str; 6] = ["name", "input", "output", "bidir", "power", "ground"];

pub(super) fn set_label<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    target: &str,
    style: &str,
) -> Result<(), Diagnostic> {
    if !LABEL_STYLES.contains(&style) {
        let message = format!(
            "`{style}` is not a label style; one of {}",
            LABEL_STYLES.join(", ")
        );
        return Err(error(codes::INVALID_VALUE, message));
    }
    let target = expr_text(target)?;
    let arguments = [("style", Some(style.to_owned()))];
    match about(draft.view, scope, "schematic", "label", &target).first() {
        Some(call) => draft.set_arguments(call, &arguments),
        None => draft.add_fact(
            scope,
            Facet::Schematic,
            "label",
            &call_text("label", &target, &arguments),
        )?,
    }
    Ok(())
}

pub(super) fn remove_label<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    target: &str,
) -> Result<(), Diagnostic> {
    let target = expr_text(target)?;
    let found = about(draft.view, scope, "schematic", "label", &target);
    if found.is_empty() {
        return Err(unknown(format!("label({target})"), "label"));
    }
    for call in found {
        draft.remove_statement(call.file, call.stmt);
    }
    Ok(())
}

// ---- notes, tasks, waivers ------------------------------------------------------------------------------------------------

/// Adds a call of `std::design::<function>` to the circuit file. A second fact about one subject gets a name, since the
/// function and the subject no longer tell the two apart.
fn annotate<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    function: &str,
    target: &str,
    line: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    draft.import_std(scope.file, "design", function)?;
    let taken = about(view, scope, "design", function, target)
        .iter()
        .any(|c| c.name.is_none());
    let line = if taken {
        format!("let {} = {line}", fresh(scope, function))
    } else {
        line.to_owned()
    };
    let others: Vec<_> = view
        .calls(scope, "design", function)
        .iter()
        .map(|c| c.stmt.node)
        .collect();
    draft.add_fact_to_body(scope, |s| others.contains(&s.node), &line)
}

/// The first of `note1`, `note2`, .. that the module does not use.
fn fresh(scope: &Scope<'_>, stem: &str) -> String {
    let names = (1..).map(|i: u32| format!("{stem}{i}"));
    names.into_iter().find(|n| !scope.declares(n)).unwrap_or_default()
}

pub(super) fn note(draft: &mut Draft<'_, '_>, anchor: &ObjectPath, text: &str) -> Result<(), Diagnostic> {
    let (scope, target) = draft.view.scoped(anchor)?;
    let line = format!("note({target}, {})", string(text)?);
    annotate(draft, &scope, "note", &target, &line)
}

pub(super) fn todo(
    draft: &mut Draft<'_, '_>,
    anchor: &ObjectPath,
    who: &str,
    due: Option<&str>,
    text: &str,
) -> Result<(), Diagnostic> {
    let (scope, target) = draft.view.scoped(anchor)?;
    let mut line = format!("todo({target}, {}, who: {}", string(text)?, string(who.trim())?);
    if let Some(due) = due {
        line.push_str(&format!(", due: {}", date(due)?));
    }
    line.push(')');
    annotate(draft, &scope, "todo", &target, &line)
}

fn date(text: &str) -> Result<String, Diagnostic> {
    let text = text.trim();
    let parsed = zap_syntax::parse(zap_base::diag::FileId(0), &format!("let d = {text}")).ast();
    let is_date = matches!(parsed.stmts.as_slice(), [Stmt { kind: StmtKind::Let(l), broken: false, .. }] if matches!(&l.value.kind, ExprKind::Date(d) if d == text));
    if is_date {
        Ok(text.to_owned())
    } else {
        Err(error(
            codes::INVALID_VALUE,
            format!("`{text}` is not a date like 2027-01-31"),
        ))
    }
}

pub(super) fn waive(
    draft: &mut Draft<'_, '_>,
    code: &str,
    anchor: &ObjectPath,
    reason: &str,
    until: Option<&str>,
) -> Result<(), Diagnostic> {
    let word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !code.contains('.') || !code.split('.').all(word) {
        return Err(error(
            codes::INVALID_VALUE,
            format!("`{code}` is not a diagnostic code"),
        ));
    }
    let view = draft.view;
    let (scope, target) = view.scoped(anchor)?;
    let code = string(code)?;
    let arguments = [
        ("because", Some(string(reason)?)),
        ("until", until.map(date).transpose()?),
    ];
    let same = |c: &Call<'_>| c.arg("at").is_some_and(|a| view.canonical(&a.value) == target);
    if let Some(call) = about(view, &scope, "design", "waive", &code)
        .into_iter()
        .find(same)
    {
        draft.set_arguments(&call, &arguments);
        return Ok(());
    }
    let [because, until] = arguments;
    let line = call_text("waive", &code, &[("at", Some(target)), because, until]);
    draft.import_std(scope.file, "design", "waive")?;
    let others: Vec<_> = view
        .calls(&scope, "design", "waive")
        .iter()
        .map(|c| c.stmt.node)
        .collect();
    draft.add_to_body(&scope, |s| others.contains(&s.node), &line)
}

// ---- the layout ------------------------------------------------------------------------------------------------------------

/// A layout statement as a call.
struct Statement {
    /// The std module and the function.
    of: (&'static str, &'static str),
    /// The first argument, as it stands in the call.
    subject: String,
    arguments: Vec<(&'static str, Option<String>)>,
}

impl Statement {
    fn new(
        of: (&'static str, &'static str),
        subject: impl Into<String>,
        arguments: Vec<(&'static str, Option<String>)>,
    ) -> Statement {
        Statement {
            of,
            subject: subject.into(),
            arguments,
        }
    }

    fn text(&self) -> String {
        call_text(self.of.1, &self.subject, &self.arguments)
    }
}

fn list(items: &[String]) -> Result<String, Diagnostic> {
    let items = items
        .iter()
        .map(|i| expr_text(i))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("[{}]", items.join(", ")))
}

fn area_text(area: &Area) -> Option<String> {
    match area {
        Area::Board { .. } => None,
        Area::Rect {
            width_nm,
            height_nm,
            x_nm,
            y_nm,
        } => Some(format!(
            "rect(at: {}, w: {}, h: {})",
            point((*x_nm, *y_nm)),
            mm(*width_nm),
            mm(*height_nm)
        )),
        Area::Polygon(points) => {
            let points: Vec<String> = points.iter().map(|p| point(*p)).collect();
            Some(format!("polygon([{}])", points.join(", ")))
        }
    }
}

fn invalid(message: &str) -> Diagnostic {
    error(codes::INVALID_VALUE, message.to_owned())
}

fn positive(what: &str, v: i64) -> Result<(), Diagnostic> {
    if v > 0 {
        return Ok(());
    }
    Err(invalid(&format!("{what} must be greater than zero")))
}

fn not_negative(what: &str, v: i64) -> Result<(), Diagnostic> {
    if v >= 0 {
        return Ok(());
    }
    Err(invalid(&format!("{what} must not be negative")))
}

/// Refuses what no statement can mean, before its text says something else.
fn check_values(of: &LayoutStatement) -> Result<(), Diagnostic> {
    let area = |area: &Area| match area {
        Area::Board { margin_nm } => not_negative("the margin", *margin_nm),
        Area::Rect {
            width_nm, height_nm, ..
        } => positive("the width", *width_nm).and(positive("the height", *height_nm)),
        Area::Polygon(points) if points.len() < 3 => Err(invalid("a polygon has at least three points")),
        Area::Polygon(_) => Ok(()),
    };
    match of {
        LayoutStatement::Near { within_nm, .. } => within_nm.map_or(Ok(()), |v| positive("the distance", v)),
        LayoutStatement::Pattern { parts, pitch_nm, .. } => {
            if parts.is_empty() {
                return Err(invalid("a row names its parts"));
            }
            positive("the pitch", *pitch_nm)
        }
        LayoutStatement::Align { anchors, .. } if anchors.len() < 2 => {
            Err(invalid("an alignment names two anchors or more"))
        }
        LayoutStatement::Dist {
            axis: None, value_nm, ..
        } => not_negative("a distance", *value_nm),
        LayoutStatement::Zone {
            area: of,
            clearance_nm,
            ..
        } => {
            clearance_nm.map_or(Ok(()), |v| not_negative("the clearance", v))?;
            area(of)
        }
        LayoutStatement::Route {
            width_nm,
            clearance_nm,
            ..
        } => {
            width_nm.map_or(Ok(()), |v| positive("the width", v))?;
            clearance_nm.map_or(Ok(()), |v| not_negative("the clearance", v))
        }
        LayoutStatement::Outline { area: of, radius_nm } => {
            not_negative("the corner radius", *radius_nm)?;
            area(of)
        }
        LayoutStatement::Align { .. } | LayoutStatement::Dist { .. } | LayoutStatement::Text(_) => Ok(()),
    }
}

fn statement(of: &LayoutStatement) -> Result<Option<Statement>, Diagnostic> {
    check_values(of)?;
    let length = |v: &Option<i64>| v.map(mm);
    Ok(Some(match of {
        LayoutStatement::Near {
            part,
            anchor,
            within_nm,
        } => Statement::new(
            ("relations", "near"),
            expr_text(part)?,
            vec![("b", Some(expr_text(anchor)?)), ("max", length(within_nm))],
        ),
        LayoutStatement::Pattern {
            parts,
            column,
            pitch_nm,
        } => {
            let shape = if *column { "column" } else { "row" };
            let arguments = vec![("shape", Some(shape.to_owned())), ("pitch", Some(mm(*pitch_nm)))];
            Statement::new(("relations", "align"), list(parts)?, arguments)
        }
        // With one x coordinate they lie along the y axis.
        LayoutStatement::Align { axis, anchors } => {
            let along = match axis {
                Axis::X => "y",
                Axis::Y => "x",
            };
            Statement::new(
                ("relations", "align"),
                list(anchors)?,
                vec![("axis", Some(along.to_owned()))],
            )
        }
        LayoutStatement::Dist {
            axis,
            a,
            b,
            compare,
            value_nm,
        } => {
            let function = match axis {
                None => "dist",
                Some(Axis::X) => "dist_x",
                Some(Axis::Y) => "dist_y",
            };
            let bound = match compare {
                Compare::AtMost => "max",
                Compare::AtLeast => "min",
                Compare::Exactly => "eq",
            };
            let mut arguments = vec![("b", Some(expr_text(b)?))];
            arguments.extend(["eq", "min", "max"].map(|name| (name, (name == bound).then(|| mm(*value_nm)))));
            Statement::new(("relations", function), expr_text(a)?, arguments)
        }
        LayoutStatement::Zone {
            net,
            side,
            area,
            clearance_nm,
        } => {
            let on = if *side == Side::Bottom { "bottom" } else { "top" };
            let arguments = vec![
                ("on", Some(on.to_owned())),
                ("area", area_text(area)),
                ("clearance", length(clearance_nm)),
            ];
            Statement::new(("layout", "zone"), expr_text(net)?, arguments)
        }
        LayoutStatement::Route {
            net,
            width_nm,
            clearance_nm,
        } => {
            let nets = net.as_deref().map_or(Ok("all".to_owned()), expr_text)?;
            let arguments = vec![("width", length(width_nm)), ("clearance", length(clearance_nm))];
            Statement::new(("layout", "route"), nets, arguments)
        }
        LayoutStatement::Outline { area, radius_nm } => {
            let shape = match area {
                Area::Board { margin_nm } => format!("fits(all, margin: {})", mm(*margin_nm)),
                area => area_text(area).unwrap_or_default(),
            };
            let radius = (*radius_nm != 0).then(|| mm(*radius_nm));
            Statement::new(("layout", "board_outline"), shape, vec![("radius", radius)])
        }
        LayoutStatement::Text(_) => return Ok(None),
    }))
}

/// The second subject of a relation stands without its name.
fn plain(statement: &Statement) -> String {
    statement.text().replacen(", b: ", ", ", 1)
}

/// The statements of the layout: those of its file, or of a module without a circuit.
pub(super) fn layout_statements<'a>(view: &ProjectView<'a>, scope: &Scope<'a>) -> Vec<(FileIx, &'a Stmt)> {
    let home = view.home(scope, Facet::Layout);
    let all = view.statements(scope).into_iter();
    all.filter(|(file, _)| match &home {
        Ok(Home::File(f)) => f == file,
        Ok(Home::Body) => true,
        _ => false,
    })
    .collect()
}

/// The statement that `text` is or names: its canonical text, or the identity of its fact (`#gnd_top`,
/// `#zone@gnd(on: top)`).
fn find_statement<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, text: &str) -> Option<(FileIx, &'a Stmt)> {
    let all = layout_statements(view, scope);
    let Some(identity) = text.trim().strip_prefix('#') else {
        let wanted = canonical(text);
        return all
            .into_iter()
            .find(|(_, s)| canonical(view.slice(s.span)) == wanted);
    };
    let identity = canonical(identity);
    if let Some(found) = all.iter().find(|(f, s)| {
        view.call(*f, s)
            .and_then(|c| c.name)
            .is_some_and(|n| n.name == identity)
    }) {
        return Some(*found);
    }
    let design = view.design?;
    let holder = design.instances.get(an_instance(view, scope)?)?;
    let fact = holder.fragment.facts.iter().find(|f| {
        &*f.facet == "layout" && canonical(f.identity.to_string().trim_start_matches('#')) == identity
    })?;
    let at = fact.loc.span(view.program());
    all.into_iter()
        .find(|(_, s)| s.span.file == at.file && s.span.start <= at.start && at.end <= s.span.end)
}

pub(super) fn set_layout<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    replace: Option<&str>,
    of: &LayoutStatement,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let new = statement(of)?;
    let named: Vec<&String> = match of {
        LayoutStatement::Near { part, anchor, .. } => vec![part, anchor],
        LayoutStatement::Align { anchors, .. } => anchors.iter().collect(),
        LayoutStatement::Pattern { parts, .. } => parts.iter().collect(),
        LayoutStatement::Dist { a, b, .. } => vec![a, b],
        _ => Vec::new(),
    };
    for name in named {
        refuse_unnamed(view, scope, &expr_text(name)?)?;
    }
    let text = match (&new, of) {
        (Some(new), _) => plain(new),
        (None, LayoutStatement::Text(text)) => one_call(text)?,
        (None, _) => return Ok(()),
    };
    if let Some(replace) = replace {
        let (file, stmt) =
            find_statement(view, scope, replace).ok_or_else(|| unknown(replace, "layout statement"))?;
        // The name others refer to stays.
        match view.call(file, stmt) {
            Some(call) if !text.starts_with("let ") => {
                match &new {
                    // The same function: the arguments nobody spoke about stay.
                    Some(new)
                        if view
                            .calls(scope, new.of.0, new.of.1)
                            .iter()
                            .any(|c| c.stmt.node == stmt.node && c.file == file) =>
                    {
                        amend(draft, &call, new);
                    }
                    _ => draft.replace(file, call.expr.span, &text),
                }
            }
            _ => draft.replace(file, stmt.span, &text),
        }
        return Ok(());
    }
    let Some(new) = new else {
        if find_statement(view, scope, &text).is_some() {
            return Ok(());
        }
        let function = text
            .split('(')
            .next()
            .unwrap_or("")
            .rsplit(' ')
            .next()
            .unwrap_or("")
            .to_owned();
        return draft.add_fact(scope, Facet::Layout, &function, &text);
    };
    let file_of = |c: &Call<'a>| {
        layout_statements(view, scope)
            .iter()
            .any(|(f, s)| *f == c.file && s.node == c.stmt.node)
    };
    let calls: Vec<Call<'a>> = view
        .calls(scope, new.of.0, new.of.1)
        .into_iter()
        .filter(file_of)
        .collect();
    let same = |c: &Call<'a>, param: &str| {
        let wanted = new
            .arguments
            .iter()
            .find(|(n, _)| *n == param)
            .and_then(|(_, v)| v.clone());
        c.arg(param).map(|a| view.canonical(&a.value)) == wanted
    };
    let subject = |c: &Call<'a>| c.first().is_some_and(|a| view.canonical(&a.value) == new.subject);
    let superseded = calls.iter().find(|c| match new.of.1 {
        "board_outline" => true,
        // One wish of nearness per part, one route per set of nets, one distance per pair.
        "near" | "route" => subject(c),
        "dist" | "dist_x" | "dist_y" => subject(c) && same(c, "b"),
        "align" => subject(c),
        _ => false,
    });
    if let Some(call) = superseded {
        amend(draft, call, &new);
        return Ok(());
    }
    let taken = new.of.1 == "zone"
        && calls
            .iter()
            .any(|c| c.name.is_none() && subject(c) && same(c, "on"));
    let line = if taken {
        format!("let {} = {text}", fresh(scope, "zone"))
    } else {
        text
    };
    draft.add_fact(scope, Facet::Layout, new.of.1, &line)
}

/// Gives a call the subject and the arguments of `new`.
fn amend<'a>(draft: &mut Draft<'_, 'a>, call: &Call<'a>, new: &Statement) {
    if let Some(first) = call.first()
        && draft.view.canonical(&first.value) != new.subject
    {
        draft.replace(call.file, first.value.span, &new.subject);
    }
    let arguments: Vec<(&str, Option<String>)> = new.arguments.iter().map(|(n, v)| (*n, v.clone())).collect();
    draft.set_arguments(call, &arguments);
}

/// `text` as one statement of a layout file, in canonical form.
fn one_call(text: &str) -> Result<String, Diagnostic> {
    let parsed = zap_syntax::parse(zap_base::diag::FileId(0), text.trim());
    let ast = parsed.ast();
    let value = match ast.stmts.as_slice() {
        [s] if !s.broken => match &s.kind {
            StmtKind::Expr(e) => Some(e),
            StmtKind::Let(l) => Some(&l.value),
            _ => None,
        },
        _ => None,
    };
    let one = value.is_some_and(|e| matches!(e.kind, ExprKind::Call { .. }));
    if parsed.has_errors() || !one {
        return Err(error(
            codes::INVALID_VALUE,
            format!("`{text}` is not one statement of a layout file"),
        ));
    }
    Ok(canonical(text.trim()))
}

pub(super) fn remove_layout<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    statement: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (file, stmt) =
        find_statement(view, scope, statement).ok_or_else(|| unknown(statement, "layout statement"))?;
    match view.call(file, stmt).and_then(|c| c.name) {
        Some(name) => remove_name(draft, scope, file, stmt, name.span),
        None => draft.remove_statement(file, stmt),
    }
    Ok(())
}

// ---- any fact ------------------------------------------------------------------------------------------------------------------

/// Whether a file holds the facts of a facet; `None` is every file.
fn holds(view: &ProjectView<'_>, file: FileIx, facet: Option<&str>) -> bool {
    let of = view
        .program()
        .file(file)
        .facet
        .map_or("circuit", |(f, _)| f.name());
    facet.is_none_or(|f| f == of || f == "any" && of == "circuit")
}

/// A fact the module states: its statement, and the fact where a design has it.
pub(super) struct Stated<'a> {
    file: FileIx,
    stmt: &'a Stmt,
    fact: Option<&'a Fact>,
    /// The statement states this fact and no other.
    pub(super) alone: bool,
}

/// The facts with an identity (`place@r1`, `layout::place@r1`, `gnd_top`), as `override` names them.
pub(super) fn stated<'a>(
    view: &ProjectView<'a>,
    scope: &Scope<'a>,
    wanted: &str,
) -> Result<Stated<'a>, Diagnostic> {
    let wanted = wanted.trim().trim_start_matches('#');
    let (facet, name) = match wanted.split_once("::") {
        Some((facet, name)) => (Some(facet), canonical(name)),
        None => (None, canonical(wanted)),
    };
    let ambiguous = || {
        let hint = format!("say which facet: `layout::{name}` or `schematic::{name}`");
        error(
            codes::AMBIGUOUS_PATH,
            format!(
                "`{scope}` states more than one fact `{name}`",
                scope = scope.name()
            ),
        )
        .with_hint(hint)
    };
    let statements = view.statements(scope);
    let holder = view
        .design
        .and_then(|d| d.instances.get(an_instance(view, scope)?));
    if let Some(holder) = holder {
        let found: Vec<&Fact> = holder
            .fragment
            .facts
            .iter()
            .filter(|f| f.by.is_none() && facet.is_none_or(|w| *f.facet == *w))
            .filter(|f| canonical(f.identity.to_string().trim_start_matches('#')) == name)
            .collect();
        match found.as_slice() {
            [] => {}
            [fact] => {
                let program = view.program();
                let around = |s: &Stmt, f: &Fact| {
                    let at = f.loc.span(program);
                    s.span.file == at.file && s.span.start <= at.start && at.end <= s.span.end
                };
                if let Some((file, stmt)) = statements.iter().find(|(_, s)| around(s, fact)) {
                    let facts = holder
                        .fragment
                        .facts
                        .iter()
                        .filter(|f| f.by.is_none() && around(stmt, f));
                    return Ok(Stated {
                        file: *file,
                        stmt,
                        fact: Some(fact),
                        // `let bus = assign(..)` states facts only through the meanings of its nets.
                        alone: facts.count() == 1
                            && view.call(*file, stmt).is_some_and(|c| {
                                matches!(view.reference(c.file, c.callee), Some(Ref::Def(def)) if view.stated_facet(*def).is_some())
                            }),
                    });
                }
            }
            _ => return Err(ambiguous()),
        }
    }
    // Without a design (or for a module no instance is made of) the text of the call says who it is.
    let mut found = statements.into_iter().filter(|(file, stmt)| {
        let Some(call) = view.call(*file, stmt) else {
            return false;
        };
        let function = call.callee.as_name().map_or("", |n| n.name.as_str());
        let is = match (call.name, call.first()) {
            (Some(bound), _) => bound.name == name,
            (None, Some(first)) => {
                format!("{function}@{}", view.canonical(&first.value)) == name || function == name
            }
            (None, None) => function == name,
        };
        is && holds(view, *file, facet)
    });
    let (file, stmt) = found.next().ok_or_else(|| unknown(wanted, "fact"))?;
    if found.next().is_some() {
        return Err(ambiguous());
    }
    Ok(Stated {
        file,
        stmt,
        fact: None,
        alone: true,
    })
}

pub(super) fn set_fact_argument<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    fact: &str,
    param: &str,
    value: Option<&str>,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    super::view::label_text(param)?;
    let value = value.map(expr_text).transpose()?;
    let found = stated(view, scope, fact)?;
    if found.alone
        && let Some(call) = view.call(found.file, found.stmt)
    {
        if !call.takes(param) {
            let message = format!("the call that states `{fact}` has no parameter `{param}`");
            return Err(error(codes::UNKNOWN_PARAM, message).with_path(fact.to_owned()));
        }
        draft.set_arguments(&call, &[(param, value)]);
        return Ok(());
    }
    match (found.fact, value) {
        (Some(fact), Some(value)) => {
            set_override(draft, scope, &selector(view, scope, "", fact), &[(param, value)])
        }
        _ => {
            let message =
                format!("`{fact}` is stated by code; nothing written there can be left out for it alone");
            Err(error(codes::READ_ONLY, message).with_path(fact.to_owned()))
        }
    }
}

pub(super) fn remove_fact<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    fact: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let found = stated(view, scope, fact)?;
    if !found.alone {
        let message = format!("`{fact}` is stated by code, or by one call together with others");
        return Err(error(codes::READ_ONLY, message).with_path(fact.to_owned()));
    }
    match view.call(found.file, found.stmt).and_then(|c| c.name) {
        Some(name) => remove_name(draft, scope, found.file, found.stmt, name.span),
        None => draft.remove_statement(found.file, found.stmt),
    }
    Ok(())
}

pub(super) fn set_fact<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    facet: Option<&str>,
    statement: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let text = one_call(statement)?;
    let parsed = zap_syntax::parse(zap_base::diag::FileId(0), &text).ast();
    let (name, value) = match parsed.stmts.first().map(|s| &s.kind) {
        Some(StmtKind::Expr(e)) => (None, e),
        Some(StmtKind::Let(l)) => match &l.pattern.kind {
            zap_syntax::ast::PatternKind::Name(path) => (path.first().map(|n| n.name.clone()), &l.value),
            _ => {
                return Err(error(
                    codes::INVALID_VALUE,
                    format!("`{text}` binds no single name"),
                ));
            }
        },
        _ => return Err(error(codes::INVALID_VALUE, format!("`{text}` is not a call"))),
    };
    let ExprKind::Call { callee, args } = &value.kind else {
        return Err(error(
            codes::INVALID_VALUE,
            format!("`{text}` is not a call of a function that states a fact"),
        ));
    };
    let Some(function) = callee.as_name().map(|n| n.name.clone()) else {
        return Err(error(
            codes::INVALID_VALUE,
            "the function of a fact is called by its plain name",
        ));
    };
    let (def, own) = view.fact_function(scope, facet, &function)?;
    // A relation fits everywhere; most are about the layout.
    let facet = match (own.as_str(), facet) {
        ("any", Some(facet)) => facet.to_owned(),
        ("any", None)
            if view.program().def(def).file == view.program().std_file("relations").unwrap_or(FileIx(0)) =>
        {
            "layout".to_owned()
        }
        ("any", None) => "circuit".to_owned(),
        (own, Some(facet)) if own != facet => {
            let message = format!("`{function}` states a fact of the facet `{own}`, not `{facet}`");
            return Err(error(codes::INVALID_VALUE, message));
        }
        (own, _) => own.to_owned(),
    };
    // The one with the same identity: the name, or the function with its subject and its `key` arguments.
    let keys = view.key_parameters(def);
    let slice = |span: zap_base::diag::Span| {
        canonical(text.get(span.start as usize..span.end as usize).unwrap_or(""))
    };
    let params = view.parameters(def);
    let new_arg = |param: &str| {
        let at = args.iter().enumerate().find(|(i, a)| match &a.name {
            Some(n) => n.name == param,
            None => params.get(*i).is_some_and(|p| p == param),
        });
        at.map(|(_, a)| slice(a.value.span))
    };
    let same = view.statements(scope).into_iter().find(|(file, stmt)| {
        let Some(call) = view
            .call(*file, stmt)
            .filter(|_| holds(view, *file, Some(&facet)))
        else {
            return false;
        };
        // A board has one.
        if facet == "layout" && function == "board_outline" {
            return view.is_function(*file, call.callee, def);
        }
        match (&name, call.name) {
            (Some(new), Some(old)) => *new == old.name,
            (None, None) => {
                view.is_function(*file, call.callee, def)
                    && call.first().map(|a| view.canonical(&a.value))
                        == args.first().map(|a| slice(a.value.span))
                    && keys
                        .iter()
                        .all(|k| call.arg(k).map(|a| view.canonical(&a.value)) == new_arg(k))
            }
            _ => false,
        }
    });
    if let Some((file, stmt)) = same {
        // What refers to the name of the old one stays right.
        let old = match view.call(file, stmt) {
            Some(call) if name.is_none() => call.expr.span,
            _ => stmt.span,
        };
        if canonical(view.slice(old)) != text {
            draft.replace(file, old, &text);
        }
        return Ok(());
    }
    if let Some(name) = &name {
        super::circuit::refuse_taken(scope, name)?;
    }
    if let Some(facet) = Facet::ALL.into_iter().find(|f| f.name() == facet) {
        return draft.add_fact(scope, facet, &function, &text);
    }
    if !matches!(facet.as_str(), "circuit" | "model") {
        return Err(error(codes::INVALID_VALUE, format!("`{facet}` is not a facet")));
    }
    let module = view
        .program()
        .file(view.program().def(def).file)
        .stem()
        .to_owned();
    if view.program().is_std(view.program().def(def).file) {
        draft.import_std(scope.file, &module, &function)?;
    }
    let others: Vec<_> = view
        .statements(scope)
        .into_iter()
        .filter_map(|(file, s)| view.call(file, s))
        .filter(|c| view.is_function(c.file, c.callee, def))
        .map(|c| c.stmt.node)
        .collect();
    draft.add_fact_to_body(scope, |s| others.contains(&s.node), &text)
}
