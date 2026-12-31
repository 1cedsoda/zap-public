//! Calls and instances that a WebAssembly module computes, as part of an evaluation.

use std::sync::Arc;

use zap_base::abi::{AbiError, Cbor, Fact as Returned};
use zap_syntax::ast;

use super::super::super::codes::KIND_FACET;
use super::super::super::program::{DefId, Found, Space};
use super::super::super::sig::ModuleSig;
use super::super::super::ty::Ty;
use super::super::external::{self, Converter, Stop};
use super::super::facts::Site;
use super::super::fragment::{Finding, Narrows, PointRole};
use super::super::geometry::Places;
use super::super::outside::FileRead;
use super::super::path::{Key, Path};
use super::super::value::{KernelCall, PointRef, Struct, Value};
use super::super::{codes, fragment::Fragment};
use super::Eval;

impl<'a> Eval<'a, '_> {
    fn read_module(&mut self, def: DefId) -> FileRead {
        let Some(declared) = self.w.external(def) else {
            return FileRead::Unknown;
        };
        let file = self.w.program.def(def).file;
        self.in_file(file, |s| s.read_file(&declared.path))
    }

    /// A call of an `extern fn`. One whose arguments are not known yet waits, as a call of the kernel does.
    pub(super) fn external_call(&mut self, def: DefId, args: Vec<(Arc<str>, Value)>, at: &Places) -> Value {
        let read = self.read_module(def);
        match external::call(self.w, def, &args, read) {
            Ok(value) if self.charge(&value, at.call) => value,
            Ok(_) | Err(Stop::Broken) => Value::Error,
            Err(Stop::Later) => Value::Kernel(Arc::new(KernelCall {
                def: Some(def),
                name: self.w.name(def).into(),
                args,
            })),
            Err(Stop::Refused(refused)) => {
                self.report(refused.code, at.call, refused.message);
                if let Some(last) = self.out.findings.last_mut() {
                    last.hint = refused.hint;
                }
                Value::Error
            }
        }
    }

    /// The body of an `extern module`, once its header, ports and `out`s are there.
    pub(super) fn external_body(&mut self, def: DefId, module: &'a ast::Module, sig: &ModuleSig) {
        // A `resolved` parameter has no value in this round.
        if self.body.open {
            return;
        }
        let args: Vec<(Arc<str>, Value)> = self
            .out
            .members
            .iter()
            .filter(|(n, _)| sig.param(n).is_some())
            .cloned()
            .collect();
        let read = self.read_module(def);
        let done = external::fragment(self.w, def, &args, read)
            .and_then(|returned| self.take(def, module, sig, &returned));
        let refused = match done {
            Ok(()) | Err(Stop::Broken) => return,
            Err(Stop::Refused(refused)) => refused,
            // Without a world nothing outside is asked.
            Err(Stop::Later) if self.w.outside.world.is_none() => return,
            Err(Stop::Later) => external::Refused {
                code: codes::PHASE_TOO_LATE,
                message:
                    "a WebAssembly module runs before the fields settle; an argument has no value by then"
                        .to_owned(),
                hint: None,
            },
        };
        let loc = self.w.loc(self.file, module.name.span);
        let mut finding = Finding::error(refused.code, loc, refused.message);
        finding.hint = refused.hint;
        self.out.refused = Some(Box::new(finding));
    }

    fn take(
        &mut self,
        def: DefId,
        module: &'a ast::Module,
        sig: &ModuleSig,
        returned: &zap_base::abi::Fragment,
    ) -> Result<(), Stop> {
        let convert = Converter::new(self.w);
        let mismatch = |name: &str, expected, found| {
            external::wrong(&AbiError::mismatch(name.to_owned(), expected, found))
        };
        if let Some((name, item)) = returned.outs.iter().find(|(n, _)| sig.out(n).is_none()) {
            return Err(mismatch(&format!("outs.{name}"), "a declared `out`", item.what()));
        }
        let mut outs = Vec::with_capacity(sig.outs.len());
        for out in &sig.outs {
            let place = format!("outs.{}", out.name);
            let item = returned.outs.get(&out.name);
            let item = item.ok_or_else(|| mismatch(&place, "a value", "none"))?;
            let value = convert
                .decode(&out.ty, item)
                .map_err(|e| external::wrong(&e.within(&place)))?;
            outs.push((out, value));
        }
        let facts = returned
            .facts
            .iter()
            .enumerate()
            .map(|(i, fact)| self.returned_fact(def, sig, i, fact))
            .collect::<Result<Vec<_>, _>>()?;
        for (i, value) in facts.iter().enumerate() {
            if let Value::Fact(path, s) = value
                && facts[..i]
                    .iter()
                    .any(|v| matches!(v, Value::Fact(p, t) if p == path && self.w.facet(t.def) == self.w.facet(s.def)))
            {
                return Err(Stop::refused(
                    codes::WASM_ERROR,
                    format!("the module returns two facts with the name `{path}`"),
                ));
            }
        }

        for (out, value) in outs {
            let loc = self.w.loc(self.file, out.span);
            let slot = self.out.members.iter_mut().find(|(n, _)| **n == *out.name);
            let Some((_, slot)) = slot else { continue };
            if matches!(out.ty, Ty::Quantity(_)) {
                let cell = slot.clone();
                self.relate(Some(&cell), &value, Narrows::Left, loc);
            } else {
                *slot = value.clone();
                self.locals.insert(out.span, value);
            }
        }
        let loc = self.w.loc(self.file, module.name.span);
        for fact in &facts {
            self.emit(fact, loc);
        }
        Ok(())
    }

    /// The fact type that `name` means: one the file of the declaration sees, else one of std.
    fn fact_type(&self, def: DefId, sig: &ModuleSig, name: &str) -> Option<DefId> {
        let program = self.w.program;
        let is_fact = |d: &DefId| self.w.facet(*d).is_some();
        if let Found::Def(found) = program.lookup(program.def(def).file, &[], Space::Value, name)
            && is_fact(&found)
        {
            return Some(found);
        }
        let of_std = |d: &DefId| program.def(*d).name == name && program.is_std(program.def(*d).file);
        let mut all = self
            .w
            .signatures
            .structs
            .keys()
            .filter(|d| of_std(d) && is_fact(d));
        let may = |d: &&DefId| self.w.facet(**d).is_some_and(|f| sig.has_facet(f));
        all.clone().find(may).or_else(|| all.next()).copied()
    }

    fn returned_fact(
        &mut self,
        def: DefId,
        sig: &ModuleSig,
        index: usize,
        fact: &Returned,
    ) -> Result<Value, Stop> {
        let place = format!("facts.{index}");
        let wrong = |e: AbiError| external::wrong(&e.within(&place));
        let Some(ty) = self.fact_type(def, sig, &fact.fact) else {
            let found = AbiError::mismatch("fact".to_owned(), "the name of a fact type", "another text");
            return Err(wrong(found));
        };
        let facet = self.w.facet(ty).unwrap_or("any");
        if facet != "any" && !sig.has_facet(facet) {
            let message = format!(
                "the module returns a `{}`, a fact of the facet `{facet}` that its declaration does not list",
                fact.fact
            );
            return Err(Stop::refused(KIND_FACET, message));
        }
        let Some(of) = self.w.signatures.structs.get(&ty).cloned() else {
            return Err(Stop::Broken);
        };
        if let Some((name, item)) = fact
            .fields
            .iter()
            .find(|(n, _)| !of.fields.iter().any(|f| f.is(n)))
        {
            let unknown = AbiError::mismatch(format!("fields.{name}"), "a field of the fact", item.what());
            return Err(wrong(unknown));
        }
        let file = self.w.program.def(ty).file;
        let mut fields = Vec::with_capacity(of.fields.len());
        for field in &of.fields {
            let name = field.name.as_deref().unwrap_or("");
            let within = |e: AbiError| e.within(name).within("fields");
            let value = match (fact.fields.get(name), field.default) {
                (Some(item), _) => {
                    let out = &self.out;
                    Converter::new(self.w)
                        .decode_with(&field.ty, item, &mut |name| port(out, name))
                        .map_err(|e| wrong(within(e)))?
                }
                (None, Some(default)) => self.default_value(file, ty, default, &field.ty),
                (None, None) => {
                    let none = within(AbiError::mismatch(String::new(), "a value", Cbor::Null.what()));
                    return Err(wrong(none));
                }
            };
            fields.push((Arc::from(name), value));
        }
        let site = match fact.name {
            Some(_) => None,
            None => Some(Arc::new(Site {
                function: fact.fact.as_str().into(),
                subject: None,
                keys: Vec::new(),
                element: Some(Key::index(index)),
            })),
        };
        let made = Arc::new(Struct {
            def: ty,
            fields,
            site,
            call: None,
        });
        Ok(match &fact.name {
            Some(name) => Value::Fact(Path::name(name.as_str()), made),
            None => Value::Struct(made),
        })
    }
}

/// A port of the module by its name, `usb.dp` for one of an interface.
fn port(out: &Fragment, name: &str) -> Option<Value> {
    let at = out
        .points
        .iter()
        .position(|p| p.role == PointRole::Port && p.path.to_string() == name)?;
    Some(Value::Point(PointRef::Own(u32::try_from(at).ok()?)))
}
