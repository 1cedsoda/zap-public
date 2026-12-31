//! Batch derivation and the reports: footprint agreement, conflicts,
//! coverage and licences, each a serializable view with a Markdown rendering.

use crate::Engine;
use crate::util::*;
use crate::view::MentionCounts;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use zs_check::{CheckResult, Status as CheckStatus};
use zs_model::{ArtifactKind as K, EntityKind, Hash, Id, Route};
use zs_overlap::Status;
use zs_store::{Reads, must};
use zs_terms::{Audience, Exit};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NeedAllReport {
    pub parts: usize,
    /// Plausible numbers only datasheets name. Nothing is asked for them: they are no parts.
    #[serde(default)]
    pub mentions: usize,
    /// (kind, answer, count)
    pub counts: Vec<(String, String, usize)>,
    pub jobs_run: usize,
    pub jobs_failed: usize,
    /// Goals still pending after the run: (part, kind).
    pub pending: Vec<(Id, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FootprintRow {
    pub part: Id,
    pub mpn: String,
    pub package: String,
    pub generated: Option<Hash>,
    pub kicad: Option<CheckResult>,
    pub librepcb: Option<CheckResult>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tally {
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub max_offset: f64,
}

impl Tally {
    fn add(&mut self, r: &CheckResult) {
        match r.status {
            CheckStatus::Pass => self.pass += 1,
            CheckStatus::Warn => self.warn += 1,
            CheckStatus::Fail => self.fail += 1,
            CheckStatus::Skip => {}
        }
        if let Some(o) = r.data.get("max_offset").and_then(|v| v.as_f64()) {
            self.max_offset = self.max_offset.max(o);
        }
    }
    fn cell(&self) -> String {
        if self.pass + self.warn + self.fail == 0 {
            return "–".into();
        }
        format!(
            "{}/{}/{} (max {:.3} mm)",
            self.pass, self.warn, self.fail, self.max_offset
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PackageAgreement {
    pub package: String,
    pub parts: usize,
    pub generated: usize,
    pub kicad: Tally,
    pub librepcb: Tally,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FootprintReport {
    pub rows: Vec<FootprintRow>,
    pub by_package: Vec<PackageAgreement>,
    /// Parts whose footprint answer is impossible, grouped by the distributor's package text.
    pub missing: Vec<MissingFootprint>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MissingFootprint {
    pub package_text: String,
    /// What `PackageName::parse` makes of it; `None` is a normalization gap, `Some` a generator gap.
    pub normalized: Option<String>,
    pub mpns: Vec<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConflictReport {
    pub by_property: Vec<(String, usize)>,
    /// (source a, source b, conflicting claim pairs)
    pub by_pair: Vec<(String, String, usize)>,
    pub conflicts: Vec<crate::view::ConflictView>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SourceCoverage {
    pub source: String,
    /// Identities this source states anything about.
    pub identities: usize,
    pub parts: usize,
    /// Its parts that another independent root also covers.
    pub matched: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoverageReport {
    pub parts: usize,
    /// Numbers only datasheets name, counted apart from the parts.
    #[serde(default)]
    pub mentions: MentionCounts,
    /// Parts with claims from at least two independent roots.
    pub matched: usize,
    pub sources: Vec<SourceCoverage>,
    /// (advice, open, resolved)
    pub candidates: Vec<(String, usize, usize)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LicenceReport {
    /// (licence class, artifacts)
    pub by_class: Vec<(String, usize)>,
    /// (kind, licence class, artifacts)
    pub by_kind: Vec<(String, String, usize)>,
    /// What publish would refuse: (hash, kind, origin, reason).
    pub refused: Vec<(Hash, String, String, String)>,
    /// (origin, refused artifacts)
    pub refused_by_origin: Vec<(String, usize)>,
}

fn counted<K: Ord>(m: BTreeMap<K, usize>) -> Vec<(K, usize)> {
    let mut v: Vec<(K, usize)> = m.into_iter().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.1));
    v
}

impl Engine {
    /// `need` for every part and kind; with `work`, run the job queue empty and ask again, so the counts
    /// are the answers after the jobs. `progress(done, total, part)` per part asked.
    pub fn need_all(
        &mut self,
        kinds: &[K],
        work: bool,
        mut progress: impl FnMut(usize, usize, &Id),
    ) -> NeedAllReport {
        let mut report = NeedAllReport::default();
        let known = |e: &Engine| -> Vec<Id> {
            let parts = e.store.identities(EntityKind::Part);
            parts.iter().map(|i| i.id.clone()).collect()
        };
        // A datasheet names further parts and says what package a part is in. Asked for before it is read, a
        // part would get the drawings and downloads of whatever package was assumed until then.
        if work && kinds.contains(&K::PinTable) {
            for id in known(self) {
                self.need(&id, K::PinTable);
            }
            self.work_off(&mut report);
        }
        let parts = known(self);
        report.parts = parts.len();
        let pass = |e: &mut Engine, progress: &mut dyn FnMut(usize, usize, &Id)| {
            let mut answers = Vec::new();
            for (i, id) in parts.iter().enumerate() {
                progress(i + 1, parts.len(), id);
                for k in kinds {
                    answers.push((id.clone(), *k, e.need(id, *k)));
                }
            }
            answers
        };
        let mut answers = pass(self, &mut progress);
        if work {
            self.work_off(&mut report);
            answers = pass(self, &mut progress);
        }
        report.mentions = crate::mentions::counts(self).plausible;
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (id, k, a) in answers {
            *counts
                .entry((k.name().to_owned(), a.name().to_owned()))
                .or_default() += 1;
            if a.name() == "pending" {
                report.pending.push((id, k.name().to_owned()));
            }
        }
        report.counts = counts.into_iter().map(|((k, a), n)| (k, a, n)).collect();
        report
    }

    /// Runs jobs until none waits.
    fn work_off(&mut self, report: &mut NeedAllReport) {
        loop {
            let jobs = self.work(200);
            if jobs.is_empty() {
                return;
            }
            report.jobs_run += jobs.len();
            report.jobs_failed += jobs.iter().filter(|j| j.status != "done").count();
        }
    }
    /// Generated footprints against KiCad's and LibrePCB's for every part with a package.
    pub fn report_footprints(&mut self) -> FootprintReport {
        let parts: Vec<(Id, String)> = {
            let p = &self.view();
            p.identities(EntityKind::Part)
                .iter()
                .filter_map(|i| Some((i.id.clone(), package_of(p, &i.id)?.1.name)))
                .collect()
        };
        let mut rows = Vec::new();
        let mut by: BTreeMap<String, PackageAgreement> = BTreeMap::new();
        for (id, package) in parts {
            let mut generated = None;
            let mut kicad = None;
            let mut librepcb = None;
            for (route, answer) in self.routes(&id, K::Footprint) {
                let Some(h) = answer.artifact() else { continue };
                let Ok(bytes) = self.store.read_artifact(h) else {
                    continue;
                };
                let Ok(fp) = serde_json::from_slice::<zs_ir::Footprint>(&bytes) else {
                    continue;
                };
                if route.starts_with("generate.") {
                    generated = Some((h.clone(), fp));
                } else if route.starts_with("import.kicad") {
                    kicad = Some(fp);
                } else if route.starts_with("import.librepcb") {
                    librepcb = Some(fp);
                }
            }
            let agg = by.entry(package.clone()).or_insert_with(|| PackageAgreement {
                package: package.clone(),
                ..Default::default()
            });
            agg.parts += 1;
            let (mut k, mut l) = (None, None);
            if let Some((_, g)) = &generated {
                agg.generated += 1;
                if let Some(o) = &kicad {
                    let r = zs_check::footprint_agreement("footprint_kicad", g, o);
                    agg.kicad.add(&r);
                    k = Some(r);
                }
                if let Some(o) = &librepcb {
                    let r = zs_check::footprint_agreement("footprint_librepcb", g, o);
                    agg.librepcb.add(&r);
                    l = Some(r);
                }
            }
            let mpn = mpn_of(&self.view(), &id);
            rows.push(FootprintRow {
                part: id,
                mpn,
                package,
                generated: generated.map(|(h, _)| h),
                kicad: k,
                librepcb: l,
            });
        }
        FootprintReport {
            rows,
            by_package: by.into_values().collect(),
            missing: self.missing_footprints(),
        }
    }

    fn missing_footprints(&self) -> Vec<MissingFootprint> {
        let p = &self.view();
        let mut by: BTreeMap<String, MissingFootprint> = BTreeMap::new();
        for i in p.identities(EntityKind::Part) {
            let goal = zs_derive::Goal::new(i.id.clone(), K::Footprint);
            let Some(zs_derive::Answer::Impossible { reasons }) = p.cached(&goal) else {
                continue;
            };
            let package_text = text(p, &i.id, "package_text").unwrap_or_default();
            let m = by
                .entry(package_text.clone())
                .or_insert_with(|| MissingFootprint {
                    normalized: zs_identity::PackageName::parse(&package_text).map(|k| k.name()),
                    package_text,
                    reason: zs_derive::joined(&reasons),
                    ..Default::default()
                });
            m.mpns.push(mpn_of(p, &i.id));
        }
        let mut out: Vec<MissingFootprint> = by.into_values().collect();
        out.sort_by_key(|m| std::cmp::Reverse(m.mpns.len()));
        out
    }

    pub fn report_conflicts(&self) -> ConflictReport {
        let p = &self.view();
        let policy = self.policy();
        let rel = self.reliability();
        let mut by_property: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_pair: BTreeMap<(String, String), usize> = BTreeMap::new();
        for ident in p.identities(EntityKind::Part) {
            let claims = public_claims(p, &ident.id);
            for (prop, r) in self.reduce_with(&refs(&claims), &policy, &rel) {
                if r.status != Status::Open {
                    continue;
                }
                *by_property.entry(prop).or_default() += 1;
                for (a, b) in &r.conflicts {
                    let conn = |id: u64| {
                        claims
                            .iter()
                            .find(|c| c.id == id)
                            .map(|c| c.source.connection.clone())
                            .unwrap_or_default()
                    };
                    let (x, y) = (conn(*a), conn(*b));
                    let key = if x <= y { (x, y) } else { (y, x) };
                    *by_pair.entry(key).or_default() += 1;
                }
            }
        }
        ConflictReport {
            by_property: counted(by_property),
            by_pair: counted(by_pair)
                .into_iter()
                .map(|((a, b), n)| (a, b, n))
                .collect(),
            conflicts: self.conflicts(),
        }
    }

    pub fn report_coverage(&self) -> CoverageReport {
        let p = &self.view();
        let mut parts = 0;
        let mut matched = 0;
        // Our own claims are the derived ones.
        let mentions = crate::mentions::counts(self);
        let named = mentions.plausible + mentions.not_a_part + mentions.rejected;
        let subjects = must(self.store.cache().claim_counts()).1;
        let ours = ("zapsourcing".to_owned(), subjects.saturating_sub(named));
        let mut per: BTreeMap<String, SourceCoverage> = must(self.store.facts().counts())
            .claims
            .into_iter()
            .map(|(conn, _, subjects)| (conn, subjects))
            .chain([ours])
            .filter(|(_, subjects)| *subjects > 0)
            .map(|(conn, identities)| {
                (
                    conn.clone(),
                    SourceCoverage {
                        source: conn.clone(),
                        identities,
                        ..Default::default()
                    },
                )
            })
            .collect();
        for ident in p.identities(EntityKind::Part) {
            parts += 1;
            let mut claims = values(p, &ident.id);
            claims.retain(|c| c.route != Route::Review);
            let roots = zs_overlap::roots(refs(&claims));
            let is_matched = roots.len() >= 2;
            if is_matched {
                matched += 1;
            }
            let conns: BTreeSet<&str> = claims.iter().map(|c| c.source.connection.as_str()).collect();
            for conn in conns {
                if let Some(s) = per.get_mut(conn) {
                    s.parts += 1;
                    if is_matched {
                        s.matched += 1;
                    }
                }
            }
        }
        let mut cands: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for c in self.store.candidates() {
            let e = cands.entry(c.advice.clone()).or_default();
            if c.resolved.is_some() {
                e.1 += 1;
            } else {
                e.0 += 1;
            }
        }
        CoverageReport {
            mentions,
            parts,
            matched,
            sources: per.into_values().collect(),
            candidates: cands.into_iter().map(|(a, (o, r))| (a, o, r)).collect(),
        }
    }

    pub fn report_licences(&self) -> LicenceReport {
        let p = &self.view();
        let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_kind: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut refused = Vec::new();
        let mut by_origin: BTreeMap<String, usize> = BTreeMap::new();
        for a in p.all_artifacts() {
            let class = class_name(self.licence(&a.terms).class);
            *by_class.entry(class.clone()).or_default() += 1;
            *by_kind.entry((a.kind.name().to_owned(), class)).or_default() += 1;
            if let Err(r) = self.permit_artifact(&a, Exit::Publish, &Audience::Anyone) {
                let origin = a.origin.split('@').next().unwrap_or(&a.origin).to_owned();
                *by_origin.entry(origin).or_default() += 1;
                refused.push((
                    a.hash.clone(),
                    a.kind.name().to_owned(),
                    a.origin.clone(),
                    r.to_string(),
                ));
            }
        }
        LicenceReport {
            by_class: counted(by_class),
            by_kind: by_kind.into_iter().map(|((k, c), n)| (k, c, n)).collect(),
            refused,
            refused_by_origin: counted(by_origin),
        }
    }
}

fn status(r: &Option<CheckResult>) -> String {
    match r {
        Some(r) => format!("{:?}", r.status).to_lowercase(),
        None => "–".into(),
    }
}

impl NeedAllReport {
    pub fn to_markdown(&self) -> String {
        let mut s = format!(
            "# Need, all parts\n\n{} parts, {} jobs run ({} failed). {} more numbers are only named in datasheets.\n\n| Kind | Answer | Count |\n| --- | --- | --- |\n",
            self.parts, self.jobs_run, self.jobs_failed, self.mentions
        );
        for (k, a, n) in &self.counts {
            let _ = writeln!(s, "| {k} | {a} | {n} |");
        }
        s
    }
}

impl FootprintReport {
    pub fn to_markdown(&self) -> String {
        let mut s = String::from(
            "# Footprint agreement\n\nGenerated footprints compared pad by pad with KiCad's and LibrePCB's (`zs_check::footprint_agreement`). Cells: pass/warn/fail and the largest pad centre offset.\n\n## By package\n\n| Package | Parts | Generated | vs KiCad | vs LibrePCB |\n| --- | --- | --- | --- | --- |\n",
        );
        for p in &self.by_package {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} |",
                p.package,
                p.parts,
                p.generated,
                p.kicad.cell(),
                p.librepcb.cell()
            );
        }
        s.push_str("\n## Differences\n\n| Part | Package | vs KiCad | vs LibrePCB | Detail |\n| --- | --- | --- | --- | --- |\n");
        for r in &self.rows {
            let bad = |c: &Option<CheckResult>| c.as_ref().is_some_and(|c| c.status != CheckStatus::Pass);
            if !bad(&r.kicad) && !bad(&r.librepcb) {
                continue;
            }
            let detail: Vec<String> = [&r.kicad, &r.librepcb]
                .iter()
                .filter_map(|c| c.as_ref())
                .filter(|c| c.status != CheckStatus::Pass)
                .map(|c| format!("{}: {}", c.check, c.detail))
                .collect();
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} |",
                r.mpn,
                r.package,
                status(&r.kicad),
                status(&r.librepcb),
                detail.join("; ")
            );
        }
        s.push_str("\n## Without a footprint\n\nNormalized `–`: the package text is not understood; otherwise the generator lacks the package.\n\n| Package text | Normalized | Parts | MPNs | Reason |\n| --- | --- | --- | --- | --- |\n");
        for m in &self.missing {
            let norm = m.normalized.as_deref().unwrap_or("–");
            let _ = writeln!(
                s,
                "| {} | {norm} | {} | {} | {} |",
                m.package_text,
                m.mpns.len(),
                m.mpns.join(", "),
                m.reason.replace('|', "/")
            );
        }
        s
    }
}

impl ConflictReport {
    pub fn to_markdown(&self) -> String {
        let mut s = format!(
            "# Conflicts\n\n{} open conflicts.\n\n## By property\n\n| Property | Open |\n| --- | --- |\n",
            self.conflicts.len()
        );
        for (p, n) in &self.by_property {
            let _ = writeln!(s, "| {p} | {n} |");
        }
        s.push_str(
            "\n## By source pair\n\n| Source | Source | Conflicting claim pairs |\n| --- | --- | --- |\n",
        );
        for (a, b, n) in &self.by_pair {
            let _ = writeln!(s, "| {a} | {b} | {n} |");
        }
        s.push_str(
            "\n## All\n\n| Part | Property | Values | Chosen | Why |\n| --- | --- | --- | --- | --- |\n",
        );
        for c in &self.conflicts {
            let values: Vec<String> = c.values.iter().map(|(src, v)| format!("{src}: {v}")).collect();
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} |",
                c.label,
                c.property,
                values.join("; ").replace('|', "/"),
                c.chosen.replace('|', "/"),
                c.why
            );
        }
        s
    }
}

impl CoverageReport {
    pub fn to_markdown(&self) -> String {
        let mut s = format!(
            "# Coverage\n\n{} parts; {} have claims from at least two independent roots.\n\nMentions, which are no parts: {} plausible, {} rows that name no part, {} rejected.\n\n| Source | Identities | Parts | Parts matched across roots |\n| --- | --- | --- | --- |\n",
            self.parts,
            self.matched,
            self.mentions.plausible,
            self.mentions.not_a_part,
            self.mentions.rejected
        );
        for c in &self.sources {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                c.source, c.identities, c.parts, c.matched
            );
        }
        s.push_str("\n## Candidates\n\n| Advice | Open | Resolved |\n| --- | --- | --- |\n");
        for (a, o, r) in &self.candidates {
            let _ = writeln!(s, "| {a} | {o} | {r} |");
        }
        s
    }
}

impl LicenceReport {
    pub fn to_markdown(&self) -> String {
        let mut s = String::from(
            "# Licences\n\nArtifacts by effective licence class under the current terms.\n\n| Class | Artifacts |\n| --- | --- |\n",
        );
        for (c, n) in &self.by_class {
            let _ = writeln!(s, "| {c} | {n} |");
        }
        s.push_str("\n| Kind | Class | Artifacts |\n| --- | --- | --- |\n");
        for (k, c, n) in &self.by_kind {
            let _ = writeln!(s, "| {k} | {c} | {n} |");
        }
        let _ = write!(
            s,
            "\n## Refused by publish\n\n{} artifacts would be refused.\n\n| Origin | Refused |\n| --- | --- |\n",
            self.refused.len()
        );
        for (o, n) in &self.refused_by_origin {
            let _ = writeln!(s, "| {o} | {n} |");
        }
        s
    }
}
