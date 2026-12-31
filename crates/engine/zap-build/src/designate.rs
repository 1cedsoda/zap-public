//! The designators of a build (spec section 10.3): a rendering of the parts for a role, in the scopes and by the policies
//! of the context ([`numbering::Plan`]), from the numbers the lock pins (`zap.lock/designators/<module>.<role>.toml`,
//! [`zap_solvers::designators`]).
//!
//! The numbers belong to the module that is numbered, not to a context: the three copies of a board on a panel and the
//! board alone have the same ones. What a policy adds to them (`A1-R1`) is computed here, from marks of the boards that
//! are pinned for the panel (`<panel>.<role>.marks.toml`).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Span};
use zap_geom::board::Placements;
use zap_lang::facts::numbering::{self, Assigned, Plan, Policy, Rule, Scope, Unit};
use zap_lang::facts::production::ChangeClass;
use zap_model::{Designators, Path, refdes};
use zap_solvers::board::pinned::Wanted;
use zap_solvers::designators::{ID, MarkSolver, Marked, Marks, NumberSolver, Numbered, Numbers, parts_of};
use zap_solvers::solver::{Budget, PinFile, Pins, Request, Solver, State, pins, run};

use crate::Build;
use crate::pins::{PIN_STALE, PinWrite, UNNAMED};
use crate::target::{LOCK_UNREADABLE, read};

#[cfg(test)]
mod tests;

/// Two parts of one scope have the same designator (error, at the later `designate` or the `let` of the later part).
pub const DUPLICATE: Code = Code("designator.duplicate");
/// The policy is `locked` and no number is pinned for the part (error, at its `let`).
pub const UNLOCKED: Code = Code("designator.unlocked");

/// What a designator is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Role {
    /// Schematic, silkscreen, documents.
    #[default]
    Print,
    /// Bill of materials, placement files.
    Assembly,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Print => "print",
            Role::Assembly => "assembly",
        }
    }
}

/// The designators of every part, fitted or not, for each role.
#[derive(Clone, Debug, Default)]
pub struct Numbering {
    pub print: Designators,
    pub assembly: Designators,
    /// The boards of the design, in path order.
    pub boards: Vec<BoardCopy>,
    /// How the solver came to the numbers of each module it was asked for.
    pub made: Vec<Made>,
    /// Some numbers are not pinned: they may still change with the next edit.
    pub provisional: bool,
    pub findings: Vec<Diagnostic>,
    context: String,
    files: BTreeMap<String, Kept>,
    paths: BTreeSet<Path>,
    /// The board each part is on.
    on: BTreeMap<Path, usize>,
}

/// A board of a design with several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardCopy {
    pub path: Path,
    pub module: String,
    /// The number of this one among the boards of the module, from 1.
    pub copy: u64,
}

/// One answer of the solver.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// The pin file is `zap.lock/designators/<subject>.toml`.
    pub subject: String,
    pub user: String,
    pub state: State,
    pub items: usize,
    pub changed: BTreeSet<String>,
}

/// A line of the cross-reference between the roles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference<'n> {
    pub path: &'n Path,
    pub board: Option<&'n BoardCopy>,
    pub print: &'n str,
    pub assembly: &'n str,
}

/// A pin file as the build found it and as it would leave it.
#[derive(Clone, Debug, Default)]
struct Kept {
    /// As it is written; `None` where there is none or nobody can read it.
    before: Option<String>,
    unreadable: bool,
    file: Option<PinFile>,
    /// The users of this build.
    users: BTreeSet<String>,
}

impl Numbering {
    pub fn of(&self, role: Role) -> &Designators {
        match role {
            Role::Print => &self.print,
            Role::Assembly => &self.assembly,
        }
    }

    /// Whether some part has another text in the assembly files than on its board.
    pub fn differs(&self) -> bool {
        self.print != self.assembly
    }

    /// Both texts of every part with the board it is on, in path order.
    pub fn references(&self) -> impl Iterator<Item = Reference<'_>> {
        self.print.iter().filter_map(|(path, print)| {
            Some(Reference {
                path,
                board: self.on.get(path).and_then(|b| self.boards.get(*b)),
                print,
                assembly: self.assembly.get(path)?,
            })
        })
    }

    /// The cross-reference as CSV: path, module and copy of the board, and both designators.
    pub fn csv(&self) -> String {
        let cell = |text: &str| match text.contains([',', '"', '\n']) {
            true => format!("\"{}\"", text.replace('"', "\"\"")),
            false => text.to_owned(),
        };
        let mut out = "Path,Board,Copy,Print,Assembly\n".to_owned();
        for r in self.references() {
            let (board, copy) = r.board.map_or((String::new(), String::new()), |b| {
                (cell(&b.module), b.copy.to_string())
            });
            let path = cell(&r.path.to_string());
            out.push_str(&format!(
                "{path},{board},{copy},{},{}\n",
                cell(r.print),
                cell(r.assembly)
            ));
        }
        out
    }

    /// The first two fitted parts that one list of the whole design could not tell apart.
    pub fn clash(&self, is_fitted: impl Fn(&Path) -> bool) -> Option<(&Path, &Path, &str)> {
        let mut first: BTreeMap<&str, &Path> = BTreeMap::new();
        self.assembly
            .iter()
            .filter(|(path, _)| is_fitted(path))
            .find_map(|(path, text)| Some((first.insert(text, path)?, path, text)))
    }

    /// The paths the pin files name as they are written.
    pub(crate) fn paths(&self) -> &BTreeSet<Path> {
        &self.paths
    }

    pub(crate) fn has_pins(&self) -> bool {
        self.files.values().any(|k| k.before.is_some())
    }

    /// The pin files that change if the numbers of this build are kept.
    /// A file nobody can read may be a merge somebody still works on: only `anew` writes it.
    pub(crate) fn writes(&self, is_context: impl Fn(&str) -> bool, anew: bool) -> Vec<PinWrite> {
        let write = |(subject, kept): (&String, &Kept)| {
            if kept.unreadable && !anew {
                return None;
            }
            let mut file = kept.file.clone()?;
            // Copies of this context that are gone; other contexts are known by their own builds only.
            file.retain_users(|user| {
                let context = user.split(':').next().unwrap_or(user);
                is_context(context) && (context != self.context || kept.users.contains(user))
            });
            let text = file.to_text();
            (kept.before.as_ref() != Some(&text)).then(|| PinWrite {
                path: pins::path(ID.name, subject),
                text,
            })
        };
        self.files.iter().filter_map(write).collect()
    }
}

/// The number at the end of a text.
fn number(text: &str) -> u32 {
    let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
    text.get(text.len() - digits..)
        .and_then(|d| d.parse().ok())
        .unwrap_or(0)
}

/// Rows of parts whose centres lie at most this far below the first of the row.
const ROW: i64 = 1_000_000;

type Texts = BTreeMap<usize, String>;

/// One build being numbered.
struct Numberer<'b> {
    build: &'b Build,
    plan: &'b Plan,
    context: String,
    frozen: bool,
    out: Numbering,
    placements: OnceCell<Placements>,
}

impl Numberer<'_> {
    fn part(&self, at: usize) -> Option<&numbering::Part> {
        self.plan.parts.get(at)
    }

    /// The pin file of a subject, read once. `at` is the instance its items are relative to.
    fn load(&mut self, subject: &str, at: &Path) {
        if self.out.files.contains_key(subject) {
            return;
        }
        let mut kept = Kept::default();
        if let Some((id, text)) = read(self.build.world(), &pins::path(ID.name, subject)) {
            match text.and_then(|t| Ok((PinFile::from_text(&t).map_err(|e| e.to_string())?, t))) {
                Ok((file, text)) => {
                    kept.file = Some(self.followed(file, at));
                    kept.before = Some(text);
                }
                Err(why) => {
                    let path = pins::path(ID.name, subject);
                    self.out.findings.push(
                        Diagnostic::error(
                            LOCK_UNREADABLE,
                            Span::new(id, 0, 0),
                            format!("`{path}` cannot be read: {why}"),
                        )
                        .with_hint("number the parts anew with `zap solve designators --fresh`"),
                    );
                    kept.unreadable = true;
                }
            }
        }
        self.out.files.insert(subject.to_owned(), kept);
    }

    /// The file with its paths as the `moved` statements have them now.
    fn followed(&self, mut file: PinFile, at: &Path) -> PinFile {
        let design = &self.build.elaborated().design;
        let moves = design.moves();
        if moves.is_empty() {
            return file;
        }
        file.rename(|item| {
            let below = Path::parse(item).and_then(|p| moves.follow(&at.join(&p))?.1.below(at));
            below.map_or_else(|| item.to_owned(), |p| p.to_string())
        });
        file.rename_users(|user| match user.split_once(':') {
            Some((context, path)) if context == self.context => {
                format!("{context}:{}", moves.follow_text(path))
            }
            _ => user.to_owned(),
        });
        file
    }

    /// The paths of a file as they are written, for `moved.stale`.
    fn note_paths(&mut self, subject: &str, at: &Path) {
        if self.build.elaborated().design.moves().is_empty() {
            return;
        }
        let Some(text) = self.out.files.get(subject).and_then(|k| k.before.as_ref()) else {
            return;
        };
        let Ok(file) = PinFile::from_text(text) else {
            return;
        };
        for claim in file.claims() {
            let copies = claim
                .used_by
                .iter()
                .filter_map(|user| match user.split_once(':') {
                    Some((context, path)) if context == self.context => Path::parse(path),
                    _ => None,
                });
            let copies: Vec<Path> = copies.chain([at.clone()]).collect();
            for item in claim.items.keys().filter_map(|item| Path::parse(item)) {
                self.out.paths.extend(copies.iter().map(|copy| copy.join(&item)));
            }
        }
    }

    /// Asks a solver about the instance `at`, whose pins are those of `subject`.
    fn solve<S: Solver<Item = String>>(
        &mut self,
        solver: &S,
        input: &S::Input<'_>,
        subject: &str,
        at: &Path,
        keeps: bool,
    ) -> Pins<String> {
        self.note_paths(subject, at);
        let wanted = self.build.options().solve.designators.as_ref();
        let ask = Wanted::ask(wanted, |names| {
            let below = names.iter().filter_map(|n| Path::parse(n)?.below(at));
            below.map(|p| p.to_string()).collect()
        });
        let user = pins::user(&self.context, at);
        let kept = self.out.files.entry(subject.to_owned()).or_default();
        let request = Request {
            user: &user,
            ask: &ask,
            frozen: self.frozen,
            budget: Budget::default(),
        };
        let answer = run(solver, input, kept.file.as_ref(), request);
        kept.users.insert(user.clone());
        let is_whole = answer.result.items.values().all(|p| p.result.is_some());
        if keeps
            && is_whole
            && let Some(next) = answer.pinned(kept.file.as_ref(), S::ID, &user)
        {
            kept.file = Some(next);
        }
        if self.frozen && answer.state == State::Provisional && !answer.result.items.is_empty() {
            let design = &self.build.elaborated().design;
            let span = design.instance(at).map_or(Span::DETACHED, |i| i.span);
            let message = format!("no numbers of `{subject}` are pinned, and the context allows no change");
            self.out.findings.push(
                Diagnostic::error(PIN_STALE, span, message)
                    .with_hint("pin them with `zap solve designators` in the context it extends"),
            );
        }
        self.out.provisional |= answer.state != State::Reused || kept.before.is_none();
        self.out.made.push(Made {
            subject: subject.to_owned(),
            user,
            state: answer.state,
            items: answer.result.items.len(),
            changed: answer.changed,
        });
        answer.result
    }

    /// The numbers of the parts of an instance, by position in the plan.
    fn numbers(&mut self, of: &Unit, role: Role, policy: &Policy, assigned: &[Assigned]) -> Texts {
        let subject = format!("{}.{}", of.module, role.name());
        self.load(&subject, &of.path);
        let design = &self.build.elaborated().design;
        let mut input = Numbers {
            locked: matches!(policy, Policy::Locked),
            ..Numbers::default()
        };
        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for at in &of.parts {
            let Some(part) = self.part(*at) else { continue };
            let Some(path) = part.path.below(&of.path) else {
                continue;
            };
            let numbered = Numbered {
                prefix: part.prefix.clone(),
                assigned: assigned.iter().find(|a| a.part == *at).map(|a| a.text.clone()),
                named: refdes::named(design, &part.path, &of.path),
            };
            input.order.push(path.to_string());
            input.parts.insert(path.to_string(), numbered);
            names.insert(path.to_string(), *at);
        }
        let file = self.out.files.get(&subject).and_then(|k| k.file.as_ref());
        let claims = file.map_or(&[][..], PinFile::claims);
        input.elsewhere = claims.iter().filter_map(|c| c.read()).collect();
        let is_known = claims
            .iter()
            .any(|c| input.parts.keys().all(|path| c.items.contains_key(path)));
        if matches!(policy, Policy::Position) && !is_known {
            let mut order: Vec<usize> = of.parts.clone();
            self.by_position(&mut order);
            let names: BTreeMap<usize, &String> = names.iter().map(|(name, at)| (*at, name)).collect();
            input.order = order
                .iter()
                .filter_map(|at| names.get(at).map(|n| (*n).clone()))
                .collect();
        }
        let found = self.solve(&NumberSolver, &input, &subject, &of.path, true);
        for (name, at) in &names {
            let is_open = found.items.get(name).is_none_or(|p| p.result.is_none());
            if is_open && let Some(part) = self.part(*at) {
                let path = &part.path;
                let finding = if matches!(policy, Policy::Locked) {
                    Diagnostic::error(
                        UNLOCKED,
                        part.span,
                        format!("no designator is pinned for `{path}`"),
                    )
                    .with_hint(
                        "pin one with `zap solve designators` in a context whose policy gives new numbers",
                    )
                } else {
                    Diagnostic::error(
                        PIN_STALE,
                        part.span,
                        format!("`{path}` has no pinned designator, and the context allows no change"),
                    )
                    .with_hint("take the change back, or allow it: `allow: Structural` in the context")
                };
                self.out.findings.push(finding.with_path(path.to_string()));
            }
        }
        let texts = found
            .results()
            .filter_map(|(name, text)| Some((*names.get(name)?, text.clone())));
        texts.collect()
    }

    /// Top side first, by rows from the top left as one looks at the side; parts without a place last.
    fn by_position(&self, order: &mut Vec<usize>) {
        let placements = self.placements.get_or_init(|| self.build.placements());
        let mut placed = Vec::new();
        let mut rest = Vec::new();
        for at in order.drain(..) {
            let world = self.part(at).and_then(|p| placements.world(&p.path));
            match world {
                Some(w) => {
                    let (x, y) = (w.frame.translation.x.0, w.frame.translation.y.0);
                    let bottom = w.side.is_bottom();
                    placed.push((bottom, -y, if bottom { -x } else { x }, at));
                }
                None => rest.push(at),
            }
        }
        placed.sort_unstable();
        let mut row = None;
        let mut rows = Vec::new();
        for (bottom, down, across, at) in placed {
            let first = match row {
                Some((side, first)) if side == bottom && down - first <= ROW => first,
                _ => down,
            };
            row = Some((bottom, first));
            rows.push((bottom, first, across, at));
        }
        rows.sort_unstable();
        order.extend(rows.into_iter().map(|(.., at)| at).chain(rest));
    }

    /// The marks of instances in a scope, by position in `units`.
    fn marks(&mut self, units: &[&Unit], scope: &Scope, role: Role, lettered: bool) -> Vec<String> {
        let subject = format!("{}.{}.marks", scope.of.module, role.name());
        self.load(&subject, &scope.of.path);
        let name = |unit: &Unit| unit.path.below(&scope.of.path).map(|p| p.to_string());
        let marked = |unit: &&Unit| {
            Some(Marked {
                path: name(unit)?,
                module: unit.module.clone(),
            })
        };
        let input = Marks {
            of: units.iter().filter_map(marked).collect(),
            lettered,
        };
        let found = self.solve(&MarkSolver, &input, &subject, &scope.of.path, true);
        let mark = |unit: &&Unit| found.items.get(&name(unit)?)?.result.clone();
        units.iter().map(|u| mark(u).unwrap_or_default()).collect()
    }

    /// The texts of one scope; `print` are those of the other role where this one is made from them.
    fn scope(&mut self, scope: &Scope, role: Role, policy: &Policy, print: Option<&Texts>) -> Texts {
        let mut texts = match policy {
            Policy::PathOrder | Policy::Position | Policy::Locked => {
                self.numbers(&scope.of, role, policy, &scope.assigned)
            }
            Policy::By(f) => {
                let numbers = self.numbers(&scope.of, role, &Policy::PathOrder, &[]);
                let numbers: Vec<(usize, u32)> = numbers.iter().map(|(at, t)| (*at, number(t))).collect();
                let (made, found) = self.build.texts_by(self.plan, f, &numbers);
                self.out.findings.extend(found);
                let made = numbers.iter().zip(made);
                made.filter_map(|((at, _), text)| Some((*at, text?))).collect()
            }
            Policy::Hundreds(units) => {
                let (units, rest) = inside(units, &scope.of);
                let marks = self.marks(&units, scope, role, false);
                let mut out = self.numbers(&rest, role, &Policy::PathOrder, &[]);
                for (unit, mark) in units.iter().zip(marks) {
                    let copy = parts_of(&mark).map_or(0, |(_, n)| n);
                    for (at, text) in self.numbers(unit, role, &Policy::PathOrder, &[]) {
                        let prefix = self.part(at).map_or("", |p| p.prefix.as_str());
                        let n = copy.saturating_mul(100).saturating_add(number(&text).into());
                        out.insert(at, format!("{prefix}{n}"));
                    }
                }
                out
            }
            Policy::PrefixBoard(template) => {
                let (units, rest) = inside(&self.plan.boards, &scope.of);
                let marks = self.marks(&units, scope, role, true);
                let texts = |s: &mut Self, unit: &Unit| match print {
                    Some(print) => {
                        let own = unit.parts.iter();
                        own.filter_map(|at| Some((*at, print.get(at)?.clone()))).collect()
                    }
                    None => s.numbers(unit, role, &Policy::PathOrder, &[]),
                };
                // What belongs to the panel itself is told apart by having no prefix.
                let mut out: Texts = texts(self, &rest);
                for (unit, mark) in units.iter().zip(marks) {
                    let (board, copy) = parts_of(&mark).unwrap_or_default();
                    let mark = template
                        .replace("{board}", board)
                        .replace("{copy}", &copy.to_string());
                    let own = texts(self, unit).into_iter();
                    out.extend(own.map(|(at, text)| (at, mark.replace("{print}", &text))));
                }
                out
            }
        };
        for a in &scope.assigned {
            texts.insert(a.part, a.text.clone());
        }
        self.duplicates(scope, &texts);
        texts
    }

    /// Texts that two parts of a scope have.
    fn duplicates(&mut self, scope: &Scope, texts: &Texts) {
        let assigned = |at: usize| scope.assigned.iter().position(|a| a.part == at);
        // Those nobody assigned first, so that the finding is at the `designate` that is in the way.
        let mut order: Vec<usize> = texts.keys().copied().collect();
        order.sort_by_key(|at| {
            let by = assigned(*at);
            (by.is_some(), by, *at)
        });
        let mut first: BTreeMap<&str, usize> = BTreeMap::new();
        for at in order {
            let Some(text) = texts.get(&at) else { continue };
            let other = *first.entry(text).or_insert(at);
            let (Some(part), Some(before)) = (self.part(at), self.part(other)) else {
                continue;
            };
            if other == at {
                continue;
            }
            let place = |at: usize, part: &numbering::Part| {
                let by = assigned(at).and_then(|i| scope.assigned.get(i));
                by.map_or(part.span, |a| a.span)
            };
            let finding = Diagnostic::error(
                DUPLICATE,
                place(at, part),
                format!("`{}` and `{}` are both `{text}`", before.path, part.path),
            )
            .with_label(place(other, before), format!("`{text}` here"))
            .with_path(part.path.to_string());
            self.out.findings.push(finding);
        }
    }

    /// The texts of a role; `None` where the context says it is the other one.
    fn role(&mut self, rule: &Rule, role: Role, print: Option<&Texts>) -> Option<Texts> {
        let Rule::Own { policy, scopes } = rule else {
            return None;
        };
        let texts = scopes.iter().map(|s| self.scope(s, role, policy, print));
        Some(texts.fold(Texts::new(), |mut all, texts| {
            all.extend(texts);
            all
        }))
    }

    fn designators(&self, texts: &Texts) -> Designators {
        let mut out = Designators::default();
        for (at, text) in texts {
            if let Some(part) = self.part(*at) {
                out.insert(part.path.clone(), text.clone());
            }
        }
        out
    }
}

/// The units in a scope, and what of the scope is in none of them.
fn inside<'u>(units: &'u [Unit], scope: &Unit) -> (Vec<&'u Unit>, Unit) {
    let own: BTreeSet<usize> = scope.parts.iter().copied().collect();
    let units: Vec<&Unit> = units
        .iter()
        .filter(|u| u.path.below(&scope.path).is_some() && u.parts.iter().all(|p| own.contains(p)))
        .collect();
    let taken: BTreeSet<usize> = units.iter().flat_map(|u| u.parts.iter().copied()).collect();
    let rest = Unit {
        parts: own.difference(&taken).copied().collect(),
        ..scope.clone()
    };
    (units, rest)
}

impl Build {
    /// The designators of the parts for each role.
    pub fn designators(&self) -> &Numbering {
        self.numbering.get_or_init(|| {
            let Some(plan) = self.numbering_plan() else {
                return Numbering::default();
            };
            self.number(&plan)
        })
    }

    fn number(&self, plan: &Plan) -> Numbering {
        let context = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let mut of = Numberer {
            build: self,
            plan,
            context,
            frozen: self.production().is_some_and(|p| p.allow == ChangeClass::Frozen),
            out: Numbering::default(),
            placements: OnceCell::new(),
        };
        // Which role is made first follows from which one the other may be made from.
        let print = of.role(&plan.print, Role::Print, None);
        let assembly = of.role(&plan.assembly, Role::Assembly, print.as_ref());
        let print = print.or_else(|| assembly.clone()).unwrap_or_default();
        let assembly = assembly.unwrap_or_else(|| print.clone());
        let (print, assembly) = (of.designators(&print), of.designators(&assembly));
        let mut out = of.out;
        (out.print, out.assembly) = (print, assembly);
        // Pinned numbers are those the module has on its own board too.
        if self.module().is_some() && out.provisional {
            out.print = out.print.provisional();
            out.assembly = out.assembly.provisional();
        }
        out.context = of.context;
        out.findings.extend(plan.conflicts.iter().cloned());
        let mut copies: BTreeMap<&str, u64> = BTreeMap::new();
        for unit in &plan.boards {
            let copy = copies.entry(&unit.module).or_default();
            *copy += 1;
            out.boards.push(BoardCopy {
                path: unit.path.clone(),
                module: unit.module.clone(),
                copy: *copy,
            });
        }
        let on = plan.parts.iter().filter_map(|p| Some((p.path.clone(), p.board?)));
        out.on = on.collect();
        out
    }

    /// Two fitted parts that one parts list of this design could not tell apart, as an error: a panel whose boards have
    /// the same numbers needs a policy that tells them apart.
    pub fn assembly_clash(&self) -> Option<Diagnostic> {
        let design = &self.elaborated().design;
        let (first, second, text) = self.designators().clash(|path| design.is_fitted(path))?;
        let span = |path: &Path| design.instance(path).map_or(Span::DETACHED, |i| i.span);
        let message = format!("`{first}` and `{second}` are both `{text}` in the assembly files");
        let hint = "number them for the assembler: `designators: Designators { assembly: scope(of: panel, policy: \
                    prefix_board(\"{board}{copy}-{print}\")) }` in the context";
        Some(
            Diagnostic::error(DUPLICATE, span(second), message)
                .with_label(span(first), format!("`{text}` here"))
                .with_path(second.to_string())
                .with_hint(hint),
        )
    }
}
