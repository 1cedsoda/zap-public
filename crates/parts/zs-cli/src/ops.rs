//! Steps shared by the CLI and the MCP server: resolving a part argument, waiting for an answer, the demo.

use serde::Serialize;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;
use zs_derive::Answer;
use zs_engine::Engine;
use zs_engine::view::{JobView, MentionView, PartHit, SearchQuery};
use zs_model::{ArtifactKind, EntityKind, Hash, Id, Key};
use zs_store::Reads;

/// Jobs per `work` round while waiting for an answer.
pub const WORK_LIMIT: usize = 16;
pub const DEFAULT_ROUNDS: usize = 10;

/// The kinds a consumer may ask for with `need`.
pub const NEED_KINDS: [ArtifactKind; 9] = [
    ArtifactKind::Footprint,
    ArtifactKind::Symbol,
    ArtifactKind::Body,
    ArtifactKind::PinMap,
    ArtifactKind::Document,
    ArtifactKind::PageText,
    ArtifactKind::PinTable,
    ArtifactKind::Model3d,
    ArtifactKind::Report,
];

/// The same-day demo's goals, in the order a designer needs them.
pub const DEMO_KINDS: [ArtifactKind; 6] = [
    ArtifactKind::Footprint,
    ArtifactKind::Symbol,
    ArtifactKind::Body,
    ArtifactKind::Document,
    ArtifactKind::PinTable,
    ArtifactKind::Report,
];

pub fn kind_names() -> Vec<&'static str> {
    NEED_KINDS.iter().map(|k| k.name()).collect()
}

pub fn kind(s: &str) -> Result<ArtifactKind, String> {
    ArtifactKind::parse(&s.trim().to_ascii_lowercase().replace('-', "_"))
        .filter(|k| NEED_KINDS.contains(k))
        .ok_or_else(|| format!("unknown kind `{s}`; one of {}", kind_names().join(", ")))
}

/// A full hash or its hex digest.
pub fn hash(s: &str) -> Hash {
    let s = s.trim();
    if s.contains(':') {
        Hash(s.to_owned())
    } else {
        Hash(format!("sha256:{s}"))
    }
}

/// Whether the argument has the shape of an LCSC code (`C51118`).
fn looks_like_lcsc(s: &str) -> bool {
    s.len() > 1 && s.starts_with(['C', 'c']) && s[1..].bytes().all(|b| b.is_ascii_digit())
}

/// What a part argument stands for.
pub enum Found {
    Part(Id),
    /// Only datasheets name the number.
    Mention(Box<MentionView>),
}

/// A part from an id (`part_…`, or `part-000012` of the first store), an LCSC code or an MPN. An exact MPN
/// or orderable match wins over a number that only a datasheet names, and that over a fuzzy hit; several
/// exact matches (the same MPN at two makers) are reported, never guessed. An LCSC code only ever matches
/// exactly: `C9900` is a substring of `C99001` and of many MPNs, never a hint.
pub fn find(engine: &Engine, arg: &str) -> Result<Found, String> {
    let arg = arg.trim();
    if arg.is_empty() {
        return Err("empty part argument".into());
    }
    if Id(arg.to_owned()).is_well_formed() {
        let id = Id(arg.to_owned());
        return match (id.kind(), engine.part(&id)) {
            (Some(EntityKind::Part), Some(view)) => Ok(Found::Part(view.id)),
            (Some(EntityKind::Part), None) => match engine.mention(&id) {
                Some(m) => Ok(Found::Mention(Box::new(m))),
                None => Err(format!("{arg}: no such part")),
            },
            _ => Err(format!("{arg} is not a part id")),
        };
    }
    if let Some(id) = by_key(engine, arg) {
        return Ok(Found::Part(id));
    }
    let hits = engine.search(&SearchQuery {
        text: arg.to_owned(),
        limit: 25,
        ..Default::default()
    });
    if !hits.iter().any(|h| is_exactly(h, arg)) {
        let mut named = engine.find_mentions(arg);
        if named.len() > 1 {
            let list: Vec<String> = named
                .iter()
                .map(|m| format!("{} {} ({})", m.id, m.number, m.manufacturer))
                .collect();
            return Err(format!(
                "{arg} is only named in datasheets, by several manufacturers, pass an id: {}",
                list.join(", ")
            ));
        }
        if let Some(m) = named.pop() {
            return Ok(Found::Mention(Box::new(m)));
        }
    }
    pick(arg, &hits).map(Found::Part)
}

/// [`find`] where only a part will do.
pub fn resolve(engine: &Engine, arg: &str) -> Result<Id, String> {
    match find(engine, arg)? {
        Found::Part(id) => Ok(id),
        Found::Mention(m) => Err(format!(
            "{}; look it up at the distributors or confirm it first",
            m.answer()
        )),
    }
}

/// The mention an argument names.
pub fn mention(engine: &Engine, arg: &str) -> Result<MentionView, String> {
    match find(engine, arg)? {
        Found::Mention(m) => Ok(*m),
        Found::Part(id) => Err(format!("{arg} is a part already: {id}")),
    }
}

/// The answer about a mention as data, for `--json` and MCP.
pub fn mention_answer(m: &MentionView) -> serde_json::Value {
    let next: &[&str] = if m.confirmed_by.is_empty() {
        &[]
    } else {
        &["look_up_mention", "review_mention"]
    };
    serde_json::json!({ "answer": "mention", "message": m.answer(), "mention": m, "next": next })
}

fn is_exactly(h: &PartHit, arg: &str) -> bool {
    let same = |s: &str| {
        s.eq_ignore_ascii_case(arg) || s.rsplit(':').next().is_some_and(|t| t.eq_ignore_ascii_case(arg))
    };
    h.mpn.eq_ignore_ascii_case(arg) || h.orderables.iter().any(|o| same(o))
}
/// An LCSC code names one part exactly, without a look at every part.
fn by_key(engine: &Engine, arg: &str) -> Option<Id> {
    if !looks_like_lcsc(arg) {
        return None;
    }
    let store = &engine.store;
    let order = store.identity(&store.lookup(&Key::new("lcsc", arg.to_uppercase()))?)?;
    let part = order
        .parents
        .iter()
        .filter_map(|p| store.identity(p))
        .find(|p| p.kind == EntityKind::Part)?;
    Some(part.id.clone())
}

fn pick(arg: &str, hits: &[PartHit]) -> Result<Id, String> {
    let exact: Vec<&PartHit> = hits.iter().filter(|h| is_exactly(h, arg)).collect();
    match (exact.as_slice(), hits) {
        ([one], _) => Ok(one.id.clone()),
        ([], _) if looks_like_lcsc(arg) => Err(format!("{arg}: no part with this LCSC code")),
        ([], [one]) => Ok(one.id.clone()),
        ([], []) => Err(format!("{arg}: not in the library")),
        ([], many) => Err(ambiguous(arg, &many.iter().collect::<Vec<_>>())),
        (many, _) => Err(ambiguous(arg, many)),
    }
}

fn ambiguous(arg: &str, hits: &[&PartHit]) -> String {
    let list: Vec<String> = hits
        .iter()
        .take(8)
        .map(|h| format!("{} {} ({})", h.id, h.mpn, h.manufacturer))
        .collect();
    format!(
        "{arg} matches {} parts, pass an id: {}",
        hits.len(),
        list.join(", ")
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct Waited {
    pub answer: Answer,
    pub rounds: usize,
    pub jobs: Vec<JobView>,
}

/// `need`, then up to `max_rounds` rounds of `work` while the answer is pending.
pub fn need_wait(engine: &mut Engine, part: &Id, kind: ArtifactKind, max_rounds: usize) -> Waited {
    let mut answer = engine.need(part, kind);
    let mut jobs = Vec::new();
    let mut rounds = 0;
    while matches!(answer, Answer::Pending { .. }) && rounds < max_rounds {
        let ran = engine.work_for(part, WORK_LIMIT);
        rounds += 1;
        let idle = ran.is_empty();
        jobs.extend(ran);
        answer = engine.need(part, kind);
        // Nothing ran and it is still pending: further rounds cannot change that.
        if idle && matches!(answer, Answer::Pending { .. }) {
            break;
        }
    }
    Waited { answer, rounds, jobs }
}

pub fn answer_detail(a: &Answer) -> String {
    match a {
        Answer::Ready { artifact, route } => format!("via {route} → {artifact}"),
        Answer::Pending { job, route } => format!("job {job} ({route})"),
        Answer::Impossible { reasons } => zs_derive::joined(reasons),
        Answer::Degraded {
            artifact,
            route,
            losses,
        } => format!("via {route} → {artifact}, loses {}", losses.join("; ")),
    }
}

/// The quality card after making what it looks at, as far as that takes no job.
pub fn card(engine: &mut Engine, part: &Id) -> zs_check::card::QualityCard {
    for kind in [
        ArtifactKind::Footprint,
        ArtifactKind::Symbol,
        ArtifactKind::Body,
        ArtifactKind::PinMap,
        ArtifactKind::Report,
    ] {
        engine.need(part, kind);
    }
    engine.quality_card(part)
}
/// Every CAD format a part can be exported in: id, name, and whether its tool ever opened our files.
pub fn targets() -> Vec<zs_target::Descriptor> {
    let all = zs_target::targets();
    all.iter().map(|t| t.descriptor()).collect()
}

pub fn target_state(d: &zs_target::Descriptor) -> &'static str {
    if d.experimental {
        "experimental"
    } else {
        "verified"
    }
}

/// Writes the emitted files under `dir` and returns their paths.
pub fn write_files(
    engine: &Engine,
    files: &[(String, Hash)],
    dir: &Path,
    audience: &zs_terms::Audience,
) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for (name, hash) in files {
        let bytes = engine.artifact_bytes(hash, audience)?;
        let path = safe_join(dir, name)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}
/// Writes `files` as the whole of `dir`: a reader sees the old folder or the new one, never half of it.
pub fn replace_dir(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let beside = |what: &str| {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        dir.with_file_name(format!(".{name}.{what}-{}", std::process::id()))
    };
    // Only a folder that this wrote is replaced, not one somebody named by mistake.
    let is_empty = || std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    if dir.exists() && !dir.join("index.json").is_file() && !is_empty() {
        return Err(format!(
            "{} has other files: name a folder of its own",
            dir.display()
        ));
    }
    let (new, old) = (beside("new"), beside("old"));
    for (name, bytes) in files {
        let path = safe_join(&new, name)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
        }
        std::fs::write(&path, bytes).map_err(|e| failed(&path, e))?;
    }
    if dir.exists() {
        std::fs::rename(dir, &old).map_err(|e| failed(dir, e))?;
    }
    std::fs::rename(&new, dir).map_err(|e| failed(dir, e))?;
    if old.exists() {
        std::fs::remove_dir_all(&old).map_err(|e| failed(&old, e))?;
    }
    Ok(())
}
/// `out/name` for an emitted file name, refusing names that would leave `out`.
pub fn safe_join(out: &Path, name: &str) -> Result<PathBuf, String> {
    let rel = Path::new(name);
    if name.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!(
            "refusing to write emitted file `{name}` outside {}",
            out.display()
        ));
    }
    Ok(out.join(rel))
}

#[derive(Clone, Debug, Serialize)]
pub struct DemoStep {
    pub step: String,
    pub answer: String,
    pub detail: String,
    pub rounds: usize,
    pub jobs: usize,
    /// Since the demo started, at the end of the step.
    pub at_ms: u128,
    pub took_ms: u128,
}

#[derive(Clone, Debug, Serialize)]
pub struct DemoReport {
    pub query: String,
    pub part: Id,
    pub label: String,
    pub steps: Vec<DemoStep>,
    pub total_ms: u128,
    pub verification: String,
    /// Goals not reached (pending after the rounds, or impossible).
    pub missing: Vec<String>,
}

/// The same-day demo: from an LCSC code or MPN to footprint, symbol, body, datasheet, pin table and check
/// report, timing each step. The contract has no single-part fetch, so an unknown part ends the demo with
/// that gap named instead of syncing the whole catalogue.
pub fn demo(
    engine: &mut Engine,
    query: &str,
    rounds: usize,
    mut on_step: impl FnMut(&DemoStep),
) -> Result<DemoReport, String> {
    let t0 = Instant::now();
    let part = match resolve(engine, query) {
        Ok(p) => p,
        Err(e) => {
            // An unknown LCSC code is pulled from JLCPCB as a single record: the "new part" of the demo.
            let code = query.trim().to_uppercase();
            if !(code.starts_with('C') && code[1..].chars().all(|c| c.is_ascii_digit()) && code.len() > 1) {
                return Err(format!("{e}; only an LCSC code can be fetched as a new part"));
            }
            engine.fetch_part("jlcpcb", &code)?;
            resolve(engine, &code)?
        }
    };
    let label = engine
        .part(&part)
        .map(|p| format!("{} ({})", p.mpn, p.manufacturer))
        .unwrap_or_default();
    let mut steps = Vec::new();
    let resolved = DemoStep {
        step: "resolve".into(),
        answer: "ready".into(),
        detail: format!("{part} {label}"),
        rounds: 0,
        jobs: 0,
        at_ms: t0.elapsed().as_millis(),
        took_ms: t0.elapsed().as_millis(),
    };
    on_step(&resolved);
    steps.push(resolved);
    let mut missing = Vec::new();
    for kind in DEMO_KINDS {
        let start = Instant::now();
        let waited = need_wait(engine, &part, kind, rounds);
        if matches!(waited.answer, Answer::Pending { .. } | Answer::Impossible { .. }) {
            missing.push(format!(
                "{}: {} ({})",
                kind.name(),
                waited.answer.name(),
                answer_detail(&waited.answer)
            ));
        }
        let step = DemoStep {
            step: kind.name().into(),
            answer: waited.answer.name().into(),
            detail: answer_detail(&waited.answer),
            rounds: waited.rounds,
            jobs: waited.jobs.len(),
            at_ms: t0.elapsed().as_millis(),
            took_ms: start.elapsed().as_millis(),
        };
        on_step(&step);
        steps.push(step);
    }
    let verification = engine
        .part(&part)
        .map(|p| p.verification)
        .unwrap_or_else(|| "unknown".into());
    Ok(DemoReport {
        query: query.to_owned(),
        part,
        label,
        steps,
        total_ms: t0.elapsed().as_millis(),
        verification,
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_hashes() {
        assert_eq!(kind("pin-map"), Ok(ArtifactKind::PinMap));
        assert_eq!(kind("Footprint"), Ok(ArtifactKind::Footprint));
        assert!(kind("emission").is_err());
        assert_eq!(hash("abc"), Hash("sha256:abc".into()));
        assert_eq!(hash("sha256:abc"), Hash("sha256:abc".into()));
    }

    #[test]
    fn ids_and_paths() {
        let out = Path::new("out");
        assert_eq!(
            safe_join(out, "fp/a.kicad_mod"),
            Ok(PathBuf::from("out/fp/a.kicad_mod"))
        );
        assert!(safe_join(out, "../x").is_err());
        assert!(safe_join(out, "/etc/x").is_err());
    }

    fn hit(id: &str, mpn: &str, orderables: &[&str]) -> PartHit {
        PartHit {
            id: Id(id.into()),
            mpn: mpn.into(),
            manufacturer: "M".into(),
            description: String::new(),
            package: None,
            category: None,
            sources: vec![],
            orderables: orderables.iter().map(|o| (*o).to_owned()).collect(),
            stock: None,
            verification: String::new(),
            open_conflicts: 0,
            symbol: None,
            footprint: None,

            body: None,
            best_offer: None,
            licence_classes: vec![],
            checks_failed: 0,
        }
    }

    #[test]
    fn lcsc_codes_match_exactly() {
        let hits = [
            hit("part-000001", "A", &["lcsc:C99001"]),
            hit("part-000002", "B", &["lcsc:C99002"]),
        ];
        let err = pick("C9900", &hits).unwrap_err();
        assert!(err.contains("no part with this LCSC code"), "{err}");
        assert!(pick("C9900", &hits[..1]).is_err());
        assert_eq!(pick("c99002", &hits), Ok(Id("part-000002".into())));
        // An MPN fragment still resolves to its single fuzzy hit.
        assert_eq!(
            pick("AP2112", &[hit("part-000003", "AP2112K-3.3TRG1", &[])]),
            Ok(Id("part-000003".into()))
        );
    }
}
