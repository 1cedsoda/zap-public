//! The STEP file that is the body of a part: one `body(step(..))` in the land pattern of the part or in its component.

use zap_base::diag::Diagnostic;
use zap_lang::query::value::Value;
use zap_lang::{Facet, Ref, Space};
use zap_protocol::op::ObjectPath;
use zap_syntax::ast::ExprKind;

use super::draft::Draft;
use super::facts::{degrees, mm};
use super::view::{Call, Home, ProjectView, Scope, canonical_path, error, string, unknown};
use crate::ops::codes;

/// Where the model stands on the footprint, in nanometers and microdegrees: turned about x, y and z, then moved.
pub(super) struct Stand {
    pub at: [i64; 3],
    pub rot: [i64; 3],
}

pub(super) fn set_model<'a>(
    draft: &mut Draft<'_, 'a>,
    instance: &ObjectPath,
    file: &str,
    stand: &Stand,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let file = crate::ops::project::path(file)?.to_string();
    let modules = modules_of(view, instance)?;
    let modules: Vec<Scope<'a>> = modules.into_iter().filter(|s| view.is_writable(s.file)).collect();
    for scope in &modules {
        if let Some(call) = stated(view, scope) {
            let from = view.writable(call.file)?.to_string();
            let mut arguments = vec![("solid", Some(solid(&from, &file)?))];
            arguments.extend(stand.arguments());
            draft.set_arguments(&call, &arguments);
            return Ok(());
        }
    }
    // The land pattern comes last; it has no body where its facets leave that out.
    let Some(scope) = modules.iter().rfind(|s| s.sig.facets.iter().any(|f| f == "body")) else {
        let message =
            format!("the component and the land pattern of `{instance}` are not part of the project");
        let hint = "give the part a component of the project, then its body can be stated";
        return Err(error(codes::READ_ONLY, message)
            .with_hint(hint)
            .with_path(instance.to_string()));
    };
    let from = match view.home(scope, Facet::Body)? {
        Home::Body => view.writable(scope.file)?.to_string(),
        Home::File(file) => view.writable(file)?.to_string(),
        Home::New(path) => path.to_string(),
    };
    let mut line = format!("body({}", solid(&from, &file)?);
    for (name, value) in stand.arguments() {
        if let Some(value) = value {
            line.push_str(&format!(", {name}: {value}"));
        }
    }
    line.push(')');
    draft.add_fact(scope, Facet::Body, "body", &line)
}

impl Stand {
    /// The arguments of `body`; what is the default is not written.
    fn arguments(&self) -> [(&'static str, Option<String>); 3] {
        let [x, y, z] = self.at;
        let [a, b, c] = self.rot;
        [
            (
                "at",
                (self.at != [0; 3]).then(|| format!("({}, {}, {})", mm(x), mm(y), mm(z))),
            ),
            ("rot", (c != 0).then(|| degrees(c))),
            (
                "tilt",
                (a != 0 || b != 0).then(|| format!("({}, {})", degrees(a), degrees(b))),
            ),
        ]
    }
}

/// The component of a part, and the module of its land pattern if it has one of its own.
fn modules_of<'a>(view: &ProjectView<'a>, path: &ObjectPath) -> Result<Vec<Scope<'a>>, Diagnostic> {
    let (scope, rest) = view.split(path)?;
    let of = || {
        let design = view.design?;
        let around = design.instances.iter().find(|i| i.fragment.module == scope.def)?;
        let inside = canonical_path(&rest.join(".")).ok()?;
        let full = if around.path.is_root() {
            inside
        } else {
            format!("{}.{inside}", around.path)
        };
        design.instances.iter().find(|i| i.path.to_string() == full)
    };
    let part = of().ok_or_else(|| unknown(path, "part"))?;
    let mut out: Vec<Scope<'a>> = view.scope(part.fragment.module).into_iter().collect();
    let package = match part.fragment.member("package").map(Value::plain) {
        Some(Value::Some(of)) => Some(of.plain()),
        package => package,
    };
    if let Some(Value::Variant { def, index, data }) = package
        && let Some((_, variants)) = view.checked.signatures.enums.get(def)
        && variants.get(*index as usize).is_some_and(|v| v.name == "Custom")
        && let Some(Value::Module(pattern)) = data.first().map(|(_, of)| of.plain())
    {
        out.extend(view.scope(pattern.def));
    }
    Ok(out)
}

/// The statement of a module that the model takes over: the one that shows a STEP file, else the body without a name,
/// which is the shape of the part where named ones add to it.
fn stated<'a>(view: &ProjectView<'a>, scope: &Scope<'a>) -> Option<Call<'a>> {
    let step = view.program().std_def("geometry", Space::Value, "step")?;
    let is_step = |c: &Call<'a>| match c.arg("solid").map(|a| &a.value.kind) {
        Some(ExprKind::Call { callee, .. }) => view.reference(c.file, callee) == Some(&Ref::Def(step)),
        _ => false,
    };
    let calls = view.calls(scope, "mech", "body");
    let at = calls
        .iter()
        .position(is_step)
        .or(calls.iter().position(|c| c.name.is_none()))?;
    calls.into_iter().nth(at)
}

/// `step("..")` for the project file `to`, as the file `from` names it.
fn solid(from: &str, to: &str) -> Result<String, Diagnostic> {
    let folder: Vec<&str> = from
        .rsplit_once('/')
        .map_or(Vec::new(), |(dir, _)| dir.split('/').collect());
    let target: Vec<&str> = to.split('/').collect();
    let common = folder.iter().zip(&target).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; folder.len() - common];
    out.extend(&target[common..]);
    Ok(format!("step({})", string(&out.join("/"))?))
}
