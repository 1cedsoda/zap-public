//! Human-readable text for the read models. `--json` bypasses all of this.

use crate::ops::{DemoReport, DemoStep, Waited, answer_detail};
use std::path::{Path, PathBuf};
use zs_engine::view::*;
use zs_model::{ArtifactKind, Id, Licence};

macro_rules! out {
    ($s:expr) => { $s.push('\n') };
    ($s:expr, $($t:tt)*) => {{ $s.push_str(&format!($($t)*)); $s.push('\n'); }};
}

/// `NoRedistribution` → `no_redistribution`, the spelling the JSON uses.
fn snake(debug: &str) -> String {
    let mut s = String::new();
    for (i, c) in debug.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                s.push('_');
            }
            s.extend(c.to_lowercase());
        } else {
            s.push(c);
        }
    }
    s
}

pub fn licence(l: &Licence) -> String {
    let class = snake(&format!("{:?}", l.class));
    match &l.spdx {
        Some(spdx) => format!("{spdx} ({class})"),
        None => class,
    }
}

fn short(h: &zs_model::Hash) -> &str {
    h.short()
}

fn notices(s: &mut String, text: &str) {
    if !text.trim().is_empty() {
        out!(s, "notices:");
        for line in text.lines() {
            out!(s, "  {line}");
        }
    }
}

fn losses(s: &mut String, losses: &[zs_target::Loss]) {
    if !losses.is_empty() {
        out!(s, "losses:");
        for l in losses {
            out!(s, "  {} {}: {}", l.code, l.element, l.reason);
        }
    }
}

pub fn sync(r: &SyncReport) -> String {
    let mut s = String::new();
    out!(
        s,
        "{}: listed {}, new {}, changed {}, unchanged {}, gone {}",
        r.connection,
        r.listed,
        r.new,
        r.changed,
        r.unchanged,
        r.gone
    );
    out!(
        s,
        "  identities created {}, claims {}, artifacts {}, candidates {}",
        r.identities_created,
        r.claims_written,
        r.artifacts_written,
        r.candidates
    );
    for e in &r.errors {
        out!(s, "  error: {e}");
    }
    s
}

fn mention_line(m: &MentionView) -> String {
    format!(
        "  {}  {}  {}\n",
        m.answer(),
        m.manufacturer,
        m.package.as_deref().unwrap_or("-")
    )
}

/// The answer to a question about a number that is no part, and what can be done about it.
pub fn mention(m: &MentionView) -> String {
    let mut s = String::new();
    out!(s, "{}  {}  {}", m.number, m.manufacturer, m.answer());
    if let Some(p) = &m.package {
        out!(s, "  package: {p}");
    }
    for n in &m.named_by {
        let page = n.page.map_or_else(String::new, |p| format!(", page {p}"));
        out!(s, "  datasheet of {}{page}: {}", n.mpn, n.text);
    }
    if let Some(support) = &m.supported_by {
        out!(s, "  {support}, but it does not say whose part it is");
    }
    if !m.confirmed_by.is_empty() {
        out!(s, "would be confirmed by:");
        for c in &m.confirmed_by {
            out!(s, "  {c}");
        }
        out!(s, "ask the distributors: zs mentions look-up {}", m.number);
        out!(
            s,
            "confirm it yourself:  zs mentions confirm {} --reason …",
            m.number
        );
    }
    s
}

pub fn mentions(mentions: &[MentionView]) -> String {
    let mut s: String = mentions.iter().map(mention_line).collect();
    out!(s, "{} numbers only named in datasheets", mentions.len());
    s
}

pub fn look_up(l: &LookUp) -> String {
    let mut s = String::new();
    for a in &l.asked {
        let answer = match &a.answer {
            AskedAnswer::Listed { sku } => format!("lists it as {sku}"),
            AskedAnswer::LiveOnly { sku } => format!(
                "lists it as {sku}, but its terms allow no record of that; confirm the number yourself"
            ),
            AskedAnswer::OtherManufacturer { manufacturers } => {
                format!("only has the number of {}", manufacturers.join(", "))
            }
            AskedAnswer::NotListed => "does not list it".into(),
            AskedAnswer::Failed { reason } => format!("did not answer: {reason}"),
        };
        out!(s, "{}: {answer}", a.connection);
    }
    match &l.part {
        Some(id) => out!(s, "{} is a part now: {id}", l.mention.number),
        None => out!(s, "{} stays unconfirmed", l.mention.number),
    }
    s
}

pub fn hits(hits: &[PartHit], mentions: &[MentionView]) -> String {
    let mut s = String::new();
    for h in hits {
        let stock = h
            .stock
            .map(|n| format!("stock {n}"))
            .unwrap_or_else(|| "stock ?".into());
        let conflicts = if h.open_conflicts > 0 {
            format!("  {} open conflicts", h.open_conflicts)
        } else {
            String::new()
        };
        out!(
            s,
            "{}  {}  {}  {}  {}  {}  [{}]{}",
            h.id,
            h.mpn,
            h.manufacturer,
            h.package.as_deref().unwrap_or("-"),
            stock,
            h.verification,
            h.sources.join(","),
            conflicts
        );
        if !h.description.is_empty() {
            out!(s, "    {}", h.description);
        }
        if !h.orderables.is_empty() {
            out!(s, "    order: {}", h.orderables.join(", "));
        }
    }
    out!(s, "{} parts", hits.len());
    if !mentions.is_empty() {
        out!(s, "only named in datasheets, not confirmed:");
        for m in mentions {
            s.push_str(&mention_line(m));
        }
    }
    s
}

fn claim_line(s: &mut String, c: &ClaimView) {
    let route = snake(&format!("{:?}", c.claim.route));
    let upstream = c
        .claim
        .upstream
        .as_deref()
        .map(|u| format!(" from {u}"))
        .unwrap_or_default();
    out!(
        s,
        "      {} #{} {} — {}{} ({route}, {:.2}) {}",
        if c.chosen { "*" } else { " " },
        c.claim.id,
        zs_engine::display(&c.claim.value),
        c.claim.source.connection,
        upstream,
        c.claim.confidence,
        licence(&c.licence)
    );
}

pub fn part(p: &PartView) -> String {
    let mut s = String::new();
    out!(s, "{}  {}  {}", p.id, p.mpn, p.manufacturer);
    if p.label != p.mpn {
        out!(s, "  {}", p.label);
    }
    out!(
        s,
        "  verification: {}   sources: {}",
        p.verification,
        p.sources.join(", ")
    );
    if let Some(x) = &p.promotion {
        out!(
            s,
            "  a part because {} ({}, {})",
            x.evidence,
            x.by.name(),
            x.author
        );
        if let Some(lost) = &x.lost {
            out!(s, "  no longer supported: {lost}");
        }
    }
    if !p.keys.is_empty() {
        out!(s, "keys:");
        for k in &p.keys {
            out!(s, "  {k}");
        }
    }
    if !p.orderables.is_empty() {
        out!(s, "orderables:");
        for o in &p.orderables {
            let lib = o
                .library
                .as_deref()
                .map(|l| format!(" ({l})"))
                .unwrap_or_default();
            out!(s, "  {}  {} {}{lib}", o.id, o.connection, o.sku);
        }
    }
    let ids = |v: &[Id]| v.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    if let Some(k) = &p.package {
        out!(
            s,
            "package: {}{}",
            k.label,
            k.outline
                .as_deref()
                .map(|o| format!(" ({o})"))
                .unwrap_or_default()
        );
        if let Some(why) = &k.assumed {
            out!(s, "  assumed: {why}");
        }
    }
    if !p.packages.is_empty() {
        out!(s, "packages: {}", ids(&p.packages));
    }
    if let Some(x) = &p.pin_proposal {
        out!(
            s,
            "pins to confirm (claim #{}, about {:.0} % of such readings are right):",
            x.claim,
            100.0 * x.confidence
        );
        for r in &x.rows {
            out!(s, "  {}  {}  {}", r.number, r.name, r.description);
        }
        for doubt in &x.doubts {
            out!(s, "  doubt: {doubt}");
        }
        if let (Some(document), Some(page)) = (&x.document, x.page) {
            out!(s, "  read on page {page} of {}", short(document));
        }
    }
    if !p.symbols.is_empty() {
        out!(s, "symbols: {}", ids(&p.symbols));
    }
    if !p.properties.is_empty() {
        out!(s, "properties:");
        let width = p.properties.iter().map(|q| q.property.len()).max().unwrap_or(0);
        for q in &p.properties {
            let status = snake(&format!("{:?}", q.reduced.status));
            out!(
                s,
                "  {:width$}  {}  [{status}]  {}",
                q.property,
                q.display,
                q.reduced.why
            );
            if !q.reduced.conflicts.is_empty() || q.claims.len() > 1 {
                for c in &q.claims {
                    claim_line(&mut s, c);
                }
            }
        }
    }
    let open: Vec<&str> = p
        .properties
        .iter()
        .filter(|q| !q.reduced.conflicts.is_empty())
        .map(|q| q.property.as_str())
        .collect();
    if !open.is_empty() {
        out!(s, "conflicts: {}", open.join(", "));
    }
    if !p.candidates.is_empty() {
        out!(s, "candidates:");
        for c in &p.candidates {
            let resolved = c
                .resolved
                .as_deref()
                .map(|r| format!(" [{r}]"))
                .unwrap_or_default();
            out!(
                s,
                "  {} {}  score {:.2}  {} → {}{resolved}",
                c.other,
                c.other_label,
                c.score,
                c.reason,
                c.advice
            );
        }
    }
    if !p.artifacts.is_empty() {
        out!(s, "artifacts:");
        for a in &p.artifacts {
            out!(s, "  {}", artifact_line(a));
        }
    }
    notices(&mut s, &p.notices);
    s
}

fn artifact_line(a: &ArtifactView) -> String {
    let labels = if a.labels.is_empty() {
        String::new()
    } else {
        format!("  [{}]", a.labels.join(", "))
    };
    format!(
        "{:<11} {}  {}  {}  {} B  {}{labels}",
        a.kind,
        short(&a.hash),
        a.origin,
        licence(&a.licence),
        a.size,
        if a.viewable { "viewable" } else { "not viewable" }
    )
}

pub fn waited(part: &Id, kind: ArtifactKind, w: &Waited) -> String {
    let mut s = String::new();
    out!(
        s,
        "{part} {}: {} {}",
        kind.name(),
        w.answer.name(),
        answer_detail(&w.answer)
    );
    if w.rounds > 0 {
        out!(s, "  after {} work rounds, {} jobs", w.rounds, w.jobs.len());
        s.push_str(&jobs(&w.jobs));
    }
    s
}

pub fn jobs(jobs: &[JobView]) -> String {
    let mut s = String::new();
    for j in jobs {
        out!(
            s,
            "  {}  {} {}  {}  {}  {}",
            j.status,
            j.subject,
            j.kind,
            j.rule,
            j.key,
            j.detail
        );
    }
    s
}

pub fn review_item(i: usize, n: usize, item: &ReviewItem) -> String {
    let mut s = String::new();
    out!(
        s,
        "[{}/{n}] {} {}  {}",
        i + 1,
        item.subject,
        item.label,
        item.property
    );
    out!(s, "  {}", item.reason);
    if let Some((page, number, bbox)) = &item.anchor_page {
        let bbox = bbox.map(|b| format!(" box {:?}", b)).unwrap_or_default();
        out!(s, "  page {number} of {}{bbox}", short(page));
    }
    for c in &item.claims {
        claim_line(&mut s, c);
    }
    s
}

pub fn offers(answers: &[OfferAnswer]) -> String {
    let mut s = String::new();
    for a in answers {
        if a.state != OfferState::Answered {
            let why = a.reason.as_deref().unwrap_or("no reason given");
            out!(s, "{} {}: no answer, {why}", a.distributor, a.sku);
        }
        for o in &a.offers {
            offer(&mut s, &a.distributor, o);
        }
        if a.state == OfferState::Answered && a.offers.is_empty() {
            out!(s, "{} {}: not offered", a.distributor, a.sku);
        }
    }
    if answers.is_empty() {
        out!(s, "no distributor lists this part");
    }
    s
}

fn offer(s: &mut String, distributor: &str, o: &OfferView) {
    let lib = o
        .library
        .as_deref()
        .map(|l| format!(" ({l})"))
        .unwrap_or_default();
    let multiple = o
        .order_multiple
        .map(|n| format!("  in steps of {n}"))
        .unwrap_or_default();
    out!(
        s,
        "{distributor} {}{lib}  stock {}  moq {}{multiple}  fetched {}  expires {}",
        o.sku,
        o.stock,
        o.moq,
        o.fetched,
        o.expires
    );
    if !o.price_breaks.is_empty() {
        let breaks: Vec<String> = o
            .price_breaks
            .iter()
            .map(|(q, p)| format!("{q}+ {p:.4}"))
            .collect();
        out!(s, "  {}: {}", o.currency, breaks.join(", "));
    }
    if let Some(days) = o.lead_time_days {
        out!(s, "  lead time {days} days");
    }
    if let Some(url) = &o.url {
        out!(s, "  {url}");
    }
    for (when, stock, price) in &o.history {
        let price = price.map(|p| format!("{p:.4}")).unwrap_or_else(|| "-".into());
        out!(s, "    {when}  stock {stock}  @1 {price}");
    }
}

pub fn card(card: &zs_check::card::QualityCard) -> String {
    use zs_check::card::CardStatus;
    let mut s = String::new();
    for i in &card.items {
        let status = match i.status {
            CardStatus::Passed => "passed",
            CardStatus::Failed => "FAILED",
            CardStatus::NotChecked => "not checked",
            CardStatus::Assumed => "assumed",
        };
        out!(s, "{status:<12} {:<24} against {}", i.id, i.against);
        if !i.detail.is_empty() {
            out!(s, "             {}", i.detail);
        }
        for n in &i.numbers {
            let expected = n.expected.map(|e| format!(" (expected {e})")).unwrap_or_default();
            out!(s, "             {} {} {}{expected}", n.name, n.value, n.unit);
        }
    }
    s
}

pub fn alternates(a: &AlternatesView) -> String {
    let mut s = String::new();
    if let Some(why) = &a.not_compared {
        out!(s, "nothing compared: {why}");
        return s;
    }
    let shown = |v: &Option<zs_model::Value>| v.as_ref().map_or("?".into(), ToString::to_string);
    let mut list = |title: &str, parts: &[AlternateView]| {
        if parts.is_empty() {
            return;
        }
        out!(s, "{title}:");
        for p in parts {
            out!(
                s,
                "  {}  {}  {}  {}  {}",
                p.part.id,
                p.part.mpn,
                p.part.manufacturer,
                p.part.package.as_deref().unwrap_or("-"),
                snake(&format!("{:?}", p.grade))
            );
            for d in &p.differences {
                out!(
                    s,
                    "      {} {}: {} → {}",
                    snake(&format!("{:?}", d.verdict)),
                    d.subject,
                    shown(&d.original),
                    shown(&d.candidate)
                );
            }
        }
    };
    list("alternates", &a.alternates);
    list("worse in at least one property", &a.rejected);
    out!(s, "{} of {} parts of the category compared", a.compared, a.of);
    s
}

pub fn list(l: &ListView) -> String {
    use zs_bom::{Match, Status};
    let mut s = String::new();
    let p = &l.priced;
    for (i, line) in p.lines.iter().enumerate() {
        let asked = line
            .line
            .mpn
            .as_deref()
            .or(line.line.value.as_deref())
            .or(line.line.description.as_deref())
            .unwrap_or("?");
        let found = match (&line.matched, line.status) {
            (_, Status::NotPopulated) => "not populated".to_owned(),
            (Match::Exact { part }, _) => format!("{} ({})", part.mpn, part.manufacturer),
            (Match::Probable { parts, doubt }, _) => format!(
                "to confirm, {}: {}",
                snake(&format!("{doubt:?}")),
                parts
                    .iter()
                    .map(|c| format!("{} {}", c.part, c.mpn))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            (Match::None, _) => "not found".to_owned(),
        };
        out!(s, "{:>4}  {}× {asked}: {found}", line.line.row, line.needed);
        for b in p.best.buys.iter().filter(|b| b.line == i) {
            out!(
                s,
                "        {} at {} {}: {:.2} {}",
                b.quote.quantity,
                b.connection,
                b.sku,
                b.total,
                p.currency
            );
        }
        for short in p.best.shortages.iter().filter(|x| x.line == i) {
            out!(s, "        {} of {} missing", short.missing, short.needed);
        }
    }
    for (row, text) in &l.skipped {
        out!(s, "{row:>4}  names no part: {text}");
    }
    for (part, a) in &l.unanswered {
        let why = a.reason.as_deref().unwrap_or("no reason given");
        out!(s, "{} gave no answer about {part}: {why}", a.distributor);
    }
    out!(s, "total {:.2} {}", p.best.total, p.currency);
    if let (Some(source), Some(date)) = (&l.rate_source, &l.rate_date) {
        out!(s, "converted with the rates of {date}, {source}");
    }
    s
}

pub fn emission(e: &EmissionView, written: &[PathBuf]) -> String {
    let mut s = String::new();
    out!(s, "{} ({}) → artifact {}", e.target, e.format, short(&e.artifact));
    if let Some(d) = crate::ops::targets().iter().find(|d| d.id == e.target) {
        out!(s, "{}: {}", d.label, crate::ops::target_state(d));
    }
    for ((name, hash), path) in e.files.iter().zip(written) {
        out!(s, "  {name}  {}  → {}", short(hash), path.display());
    }
    losses(&mut s, &e.losses);
    notices(&mut s, &e.notices);
    s
}

/// What `zs library` wrote. Parts without a symbol are no components and are named.
pub fn library(l: &LibraryView, asked: usize, dir: &Path) -> String {
    let mut s = String::new();
    let modules = l.files.iter().filter(|(p, _)| p.ends_with(".zap")).count();
    out!(
        s,
        "{}: {asked} parts asked, {modules} modules → {}",
        l.format,
        dir.display()
    );
    let missing = |code: &str| -> Vec<&str> {
        let is_one = |p: &&zs_target::library::LibraryEntry| p.losses.iter().any(|l| l.code == code);
        l.parts.iter().filter(is_one).map(|p| p.mpn.as_str()).collect()
    };
    for (code, what) in [
        ("no_symbol", "without a symbol, so no component"),
        ("zap_source", "not written, the text made of it is no Zap source"),
        ("mismatch", "pins and pads do not fit"),
    ] {
        let all = missing(code);
        if !all.is_empty() {
            out!(s, "  {} {what}: {}", all.len(), all.join(", "));
        }
    }
    s
}
pub fn publish(r: &PublishReport) -> String {
    let mut s = String::new();
    out!(
        s,
        "{}: {} parts, {} artifacts, manifest {}",
        r.version,
        r.parts,
        r.artifacts,
        r.manifest
    );
    for x in &r.shards {
        out!(
            s,
            "  {:<24} {:>6} parts  {:>6} files  {}",
            x.name,
            x.parts,
            x.artifacts,
            x.licences.join(", ")
        );
    }
    if !r.refused.is_empty() {
        out!(s, "refused {}:", r.refused.len());
        for (h, why) in &r.refused {
            out!(s, "  {}  {why}", short(h));
        }
    }
    notices(&mut s, &r.notices);
    s
}

pub fn pull(r: &zs_engine::view::PullReport) -> String {
    format!(
        "{}: {} shards merged, {} unchanged\n\
         new identities {}, claims {}, files {}, candidates {}; withdrawn claims {}, refused {}\n",
        r.origin,
        r.shards,
        r.unchanged,
        r.identities,
        r.claims,
        r.files,
        r.candidates,
        r.withdrawn,
        r.refused
    )
}
pub fn stats(st: &Stats) -> String {
    let mut s = String::new();
    let pairs = |v: &[(String, usize)]| {
        v.iter()
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    out!(s, "head            {}", st.head);
    out!(s, "identities      {}", pairs(&st.identities));
    let m = &st.mentions;
    out!(
        s,
        "mentions        plausible {}, not a part {}, rejected {}",
        m.plausible,
        m.not_a_part,
        m.rejected
    );
    if !st.promoted.is_empty() {
        out!(s, "promoted        {}", pairs(&st.promoted));
    }
    out!(s, "claims          {}", st.claims);
    out!(s, "artifacts       {}", pairs(&st.artifacts));
    out!(s, "candidates open {}", st.candidates_open);
    out!(s, "conflicts open  {}", st.conflicts_open);
    out!(s, "jobs queued     {}", st.jobs_queued);
    out!(s, "verification    {}", pairs(&st.parts_by_verification));
    s
}

pub fn migration(m: &zs_engine::Migration) -> String {
    let list = |counts: &std::collections::BTreeMap<String, usize>| {
        let each: Vec<String> = counts.iter().map(|(k, n)| format!("{k} {n}")).collect();
        each.join(", ")
    };
    let mut out = format!(
        "identities      {}\nclaims          {}\nretractions     {}\ncandidates      {}\noffers          {}\nonly named      {} numbers of ordering tables, mentions from now on\n\
         source files    {}\nfetched files   {}\nfailed fetches  {}\nleft behind     {} extracted claims, {} without a value\n",
        list(&m.identities),
        list(&m.claims),
        m.retractions,
        m.candidates,
        m.offers,
        m.mentions,
        m.source_files,
        m.fetched,
        m.failed_fetches,
        m.derived_claims,
        m.empty_claims,
    );
    for h in &m.missing_files {
        out.push_str(&format!("missing         {h}\n"));
    }
    out
}

pub fn sources(sources: &[SourceView]) -> String {
    let mut s = String::new();
    for v in sources {
        out!(
            s,
            "{}  {}  trust {:.2}  latency {}",
            v.id,
            v.name,
            v.trust,
            v.latency
        );
        out!(s, "  capabilities: {}", v.capabilities.join(", "));
        out!(
            s,
            "  terms: {} v{} {} ({}) {}",
            v.terms.id,
            v.terms.version,
            licence(&v.terms.licence),
            if v.terms.verified {
                "verified"
            } else {
                "unverified"
            },
            v.terms.url
        );
        out!(s, "  identities {}, claims {}", v.identities, v.claims);
        if let Some(r) = &v.last_sync {
            out!(
                s,
                "  last sync: listed {}, new {}, changed {}, gone {}",
                r.listed,
                r.new,
                r.changed,
                r.gone
            );
        }
        for (prop, agreed, total) in &v.reliability {
            out!(s, "  reliability {prop}: {agreed}/{total}");
        }
    }
    s
}

pub fn conflicts(conflicts: &[ConflictView]) -> String {
    let mut s = String::new();
    for c in conflicts {
        out!(
            s,
            "{} {}  {}: chose {} ({})",
            c.subject,
            c.label,
            c.property,
            c.chosen,
            c.why
        );
        for (source, value) in &c.values {
            out!(s, "    {source}: {value}");
        }
    }
    out!(s, "{} open conflicts", conflicts.len());
    s
}

pub fn lineage(l: &LineageView) -> String {
    let mut s = String::new();
    for n in &l.nodes {
        out!(
            s,
            "{} {}  {:<11} {}  {}",
            if n.root { "root" } else { "    " },
            short(&n.hash),
            n.kind,
            n.origin,
            n.licence
        );
    }
    if !l.edges.is_empty() {
        out!(s, "edges:");
        for (a, b) in &l.edges {
            out!(s, "  {} → {}", short(a), short(b));
        }
    }
    out!(s, "roots: {}", l.roots.join(", "));
    s
}

pub fn demo_step(st: &DemoStep) -> String {
    let secs = |ms: u128| ms as f64 / 1000.0;
    let work = if st.rounds > 0 {
        format!("  ({} rounds, {} jobs)", st.rounds, st.jobs)
    } else {
        String::new()
    };
    format!(
        "+{:>8.2}s  {:<10} {:<10} {:>7.2}s  {}{work}",
        secs(st.at_ms),
        st.step,
        st.answer,
        secs(st.took_ms),
        st.detail
    )
}

pub fn demo_summary(r: &DemoReport) -> String {
    let mut s = String::new();
    out!(
        s,
        "total {:.2}s, verification: {}",
        r.total_ms as f64 / 1000.0,
        r.verification
    );
    if !r.missing.is_empty() {
        out!(s, "not reached:");
        for m in &r.missing {
            out!(s, "  {m}");
        }
    }
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn snake_case_of_debug_names() {
        assert_eq!(super::snake("NoRedistribution"), "no_redistribution");
        assert_eq!(super::snake("Open"), "open");
    }
}
