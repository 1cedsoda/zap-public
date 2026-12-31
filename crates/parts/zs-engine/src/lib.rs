//! The engine: one object every surface holds. It owns the store, the connections, the rules for the
//! planner, and answers the read models in [`view`]. Surfaces (`zs` CLI, MCP, the web app) contain no domain
//! logic; they call these methods.
//!
//! The method set below is the contract between the engine and the surfaces. Signatures change only by
//! agreement.

mod connection;

mod alternates;
mod card;
mod discover;
mod emit;

mod extent;
mod facts;
mod index;
mod licence;
mod mentions;
mod migrate;
mod mirror;
mod parts_list;
mod read;
pub mod reports;
mod review;
mod rules;
mod seeds;
mod supply;
mod sync;
mod upload;
mod util;
pub mod view;

pub use connection::Connection;
pub use migrate::{Migration, migrate};
pub use parts_list::{Matched, Picks};
pub use read::display;
pub use seeds::{SeedScope, Seeds};
pub use supply::{LiveQuestion, live_offers};
pub use upload::{Reading, UploadQuestion, Uploaded};

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use view::*;
use zs_connect::Provider;
use zs_connect::http::{BoxedTransport, Https, Transport};
use zs_derive::{Answer, Fetch, Goal, Planner, Reader, Rule};
use zs_model::{ArtifactKind, Hash, Id, TermsRecord};
use zs_store::{Event, Observation, Reads, Seen, Store};
use zs_supply::fx::{Ecb, RateSource, RateTable};
use zs_terms::Audience;

pub type Result<T> = std::result::Result<T, String>;

/// Providers are shared with server threads, hence `Send + Sync`.
pub type BoxedProvider = Box<dyn Provider + Send + Sync>;
pub type ExtractorFactory = Arc<dyn Fn() -> Vec<Box<dyn zs_extract::Extractor>> + Send + Sync>;
pub type PagesFn = fn(&[u8]) -> std::result::Result<zs_extract::PageText, String>;
pub type FactsFn = fn(&[u8]) -> std::result::Result<zs_extract::facts::DocumentFacts, String>;
/// Asks for the exchange rates of the day.
pub type RatesFn = Arc<dyn Fn() -> Result<RateTable> + Send + Sync>;
pub type RulesHook = Arc<dyn Fn(Vec<Box<dyn Rule>>) -> Vec<Box<dyn Rule>> + Send + Sync>;

/// Where everything lives: `$ZS_HOME` or `~/.local/share/zapsourcing`, with `store/` (the facts and their
/// files), `cache/` (what was derived from them) and `upstream/` (Git checkouts of the offline sources).
pub fn home() -> PathBuf {
    std::env::var_os("ZS_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/zapsourcing")
    })
}

fn home_upstream(home: &Path) -> PathBuf {
    home.join("upstream")
}

/// The connections of the POC: JLCPCB live, and KiCad, LibrePCB and the `jlcparts` mirror from
/// `home/upstream` where their checkouts exist.
pub fn default_providers(home: &Path) -> Vec<BoxedProvider> {
    providers_over(&home_upstream(home), &|| Box::new(Https::default()))
}

/// The same connections over another network: recorded answers instead of the live sources.
pub fn providers_over(up: &Path, transport: &dyn Fn() -> BoxedTransport) -> Vec<BoxedProvider> {
    use zs_connect::providers::{jlcparts::Jlcparts, jlcpcb::Jlcpcb, kicad::Kicad, librepcb::LibrePcb};
    let mut v: Vec<BoxedProvider> = vec![Box::new(Jlcpcb {
        transport: transport(),
    })];
    if up.join("kicad-symbols").is_dir() && up.join("kicad-footprints").is_dir() {
        v.push(Box::new(Kicad {
            symbols: up.join("kicad-symbols"),
            footprints: up.join("kicad-footprints"),
            transport: transport(),
        }));
    }
    if up.join("LibrePCB_Base.lplib").is_dir() {
        v.push(Box::new(LibrePcb::checkout(up)));
    }
    let mirror = Jlcparts::dir(&up.join("jlcparts"));
    if !mirror.files.is_empty() {
        v.push(Box::new(mirror));
    }
    v
}

/// What the engine runs with besides the store and providers; tests swap in fakes.
#[derive(Clone)]
pub struct Config {
    pub extractors: ExtractorFactory,
    pub pages: PagesFn,
    pub document_facts: FactsFn,
    pub seeds: Seeds,
    /// Extracted values below this confidence go to the review queue.
    pub review_confidence: f32,
    /// Last word on the rules the planner gets. The product leaves it alone; a test wraps a rule in it to
    /// break it on purpose and see that the gate notices.
    pub adjust_rules: RulesHook,
    /// How long one question to a distributor may take.
    pub offer_timeout: Duration,
    /// `None` leaves prices in other currencies unconverted; [`Engine::open`] sets the central bank's.
    pub rates: Option<RatesFn>,
}

/// The text layer is enough: the imprint is never in the pictures OCR is for.
fn read_document_facts(pdf: &[u8]) -> std::result::Result<zs_extract::facts::DocumentFacts, String> {
    let doc = zs_extract::text_pages(pdf)?;
    let meta = zs_extract::facts::metadata(pdf).unwrap_or_default();
    Ok(zs_extract::facts::document_facts(&doc, &meta))
}
impl Default for Config {
    fn default() -> Config {
        Config {
            extractors: Arc::new(zs_extract::extractors),
            pages: zs_extract::pages,
            document_facts: read_document_facts,
            seeds: Seeds::load().unwrap_or_else(|_| Seeds::parse(seeds::POC).unwrap_or_default()),
            review_confidence: 0.8,
            adjust_rules: Arc::new(|rules| rules),
            offer_timeout: Duration::from_secs(8),
            rates: None,
        }
    }
}

/// Head of the facts and generation of the cache.
type StoreState = (u64, u64);

struct Made {
    extractors: ExtractorFactory,
    adjust_rules: RulesHook,
    pages: PagesFn,
    document_facts: FactsFn,
    planner: Planner,
}
pub struct Engine {
    pub home: PathBuf,
    pub store: Store,
    pub providers: Vec<Connection>,
    pub config: Config,
    /// Reliability measured at a state of the store, so read models do not measure it per part.
    reliability: Mutex<Option<(StoreState, Arc<zs_overlap::Reliability>)>>,
    mentions: mentions::Kept,
    /// The rules made from the config they were made with.
    planner: RefCell<Option<Made>>,
    /// When asking for exchange rates last went wrong.
    rates_failed: Option<zs_model::Time>,
    /// Extents of model files; `None` for one that could not be measured.
    extents: RefCell<HashMap<Hash, Option<zs_ir::geom::Bounds>>>,
}

/// The connections as the planner's downloader.
pub(crate) struct Connections<'a>(pub &'a mut Vec<Connection>);

impl Fetch for Connections<'_> {
    fn document(&mut self, connection: &str, locator: &str) -> std::result::Result<Vec<u8>, String> {
        let p = self
            .0
            .iter_mut()
            .find(|p| p.descriptor().id == connection)
            .ok_or_else(|| format!("no connection {connection}"))?;
        p.document(locator).map_err(|e| e.to_string())
    }
}

impl Engine {
    pub fn open(home: &Path) -> Result<Engine> {
        let store = Store::open(home).map_err(|e| e.to_string())?;
        let mut e = Engine::with_providers(store, default_providers(home))?;
        e.config.rates = Some(Arc::new(|| {
            let transport = Https::with_timeout(Duration::from_secs(8));
            Ecb { transport }.rates().map_err(|e| e.to_string())
        }));
        Ok(e)
    }

    /// An engine over any store and providers (tests use the memory store and fake providers). Records
    /// each provider's terms, and ours, when they are new or changed.
    pub fn with_providers(store: Store, providers: Vec<BoxedProvider>) -> Result<Engine> {
        let home = store.home().map(Path::to_path_buf).unwrap_or_default();
        let mut e = Engine {
            home,
            store,
            providers: providers.into_iter().map(Connection::from).collect(),
            config: Config::default(),
            reliability: Mutex::new(None),
            mentions: mentions::Kept::default(),
            planner: RefCell::new(None),
            rates_failed: None,
            extents: RefCell::default(),
        };
        e.record_declared_terms()?;
        Ok(e)
    }

    /// An engine on another handle of the same home that only reads, for another thread. `None` if the
    /// store has no second handle.
    pub(crate) fn worker(&self) -> Result<Option<Engine>> {
        let Some(store) = self.store.another().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        Ok(Some(Engine {
            home: self.home.clone(),
            store,
            providers: vec![],
            config: self.config.clone(),
            reliability: Mutex::new(None),
            mentions: mentions::Kept::default(),
            planner: RefCell::new(None),
            rates_failed: None,
            extents: RefCell::default(),
        }))
    }

    /// Pick up what other processes appended (the CLI worker while the web app runs).
    pub fn refresh(&mut self) -> Result<()> {
        self.store.refresh().map_err(|e| e.to_string())
    }

    fn rules(&self) -> Vec<Box<dyn Rule>> {
        (self.config.adjust_rules)(rules::all(
            &self.config.extractors,
            self.config.pages,
            self.config.document_facts,
        ))
    }

    pub(crate) fn planner(&self) -> Planner {
        let Config {
            extractors,
            pages,
            adjust_rules,
            document_facts,
            ..
        } = &self.config;
        let mut made = self.planner.borrow_mut();
        if let Some(m) = &*made
            && Arc::ptr_eq(&m.extractors, extractors)
            && Arc::ptr_eq(&m.adjust_rules, adjust_rules)
            && m.pages as usize == *pages as usize
            && m.document_facts as usize == *document_facts as usize
        {
            return m.planner.clone();
        }
        let planner = Planner::new(self.rules());
        *made = Some(Made {
            extractors: extractors.clone(),
            adjust_rules: adjust_rules.clone(),
            pages: *pages,
            document_facts: *document_facts,
            planner: planner.clone(),
        });
        planner
    }

    /// The part world as surfaces read it: facts and the claims of valid entries.
    pub fn view(&self) -> Reader<'_> {
        self.planner().reader(&self.store)
    }

    pub(crate) fn resolve(&self, id: &Id) -> Id {
        self.store.resolve(id).unwrap_or_else(|| id.clone())
    }

    pub(crate) fn provider_index(&self, connection: &str) -> Option<usize> {
        self.providers
            .iter()
            .position(|p| p.descriptor().id == connection)
    }

    // --- pipelines -------------------------------------------------------------------------------

    /// Sync one connection (`jlcpcb`, `kicad`, `librepcb`, `jlcparts`): list, compare with the last
    /// sync's fingerprints, resolve identities, write claims and artifacts for what changed.
    pub fn sync(&mut self, connection: &str) -> Result<SyncReport> {
        sync::sync(self, connection)
    }

    /// Sync a library with every part of a maker it names, not only with the parts that are here already. Later
    /// syncs of the connection do the same.
    pub fn sync_catalogue(&mut self, connection: &str) -> Result<SyncReport> {
        sync::sync_catalogue(self, connection)
    }

    /// Take in the records a connection lists as changed. Unlike [`Engine::sync`] it says nothing about the
    /// ones that are not listed, so it does not look at them.
    pub fn sync_changes(&mut self, connection: &str) -> Result<SyncReport> {
        sync::sync_changes(self, connection)
    }

    /// Sync one record fetched live by key (an LCSC code not in the library yet).
    pub fn fetch_part(&mut self, connection: &str, key: &str) -> Result<SyncReport> {
        sync::fetch_part(self, connection, key)
    }

    /// Ask for an artifact of an identity: one of the four answers.
    pub fn need(&mut self, subject: &Id, kind: ArtifactKind) -> Answer {
        let goal = Goal::new(self.resolve(subject), kind);
        self.planner().need(&self.store, &goal)
    }

    /// Every route to `kind` on its own (compare views), preferred first.
    pub fn routes(&mut self, subject: &Id, kind: ArtifactKind) -> Vec<(String, Answer)> {
        let goal = Goal::new(self.resolve(subject), kind);
        self.planner().routes(&self.store, &goal)
    }

    /// Language, revision and date of the datasheet a part uses, if it is there.
    pub fn document_facts(&mut self, part: &Id) -> Option<zs_extract::facts::DocumentFacts> {
        let answer = self.need(part, ArtifactKind::Document);
        let document = rules::document_id(answer.artifact()?);
        let facts = self.need(&document, ArtifactKind::DocumentFacts);
        serde_json::from_slice(&self.store.read_artifact(facts.artifact()?).ok()?).ok()
    }
    /// The answer if it is known and still holds, without deriving anything (lists, thumbnails).
    pub fn cached(&self, subject: &Id, kind: ArtifactKind) -> Option<Answer> {
        let goal = Goal::new(self.resolve(subject), kind);
        self.planner().cached(&self.store, &goal)
    }

    /// Run queued jobs (datasheet fetch, extraction, model downloads); a finished job asks for the next
    /// step of its chain, so one call can carry a part from datasheet to symbol.
    pub fn work(&mut self, limit: usize) -> Vec<JobView> {
        read::work(self, limit)
    }

    /// Runs jobs of one part, so that somebody waiting for a drawing does not work off the queue of others.
    pub fn work_for(&mut self, part: &Id, limit: usize) -> Vec<JobView> {
        read::work_for(self, part, limit)
    }

    /// Lets the connections be asked again for every document and model they failed to give. Returns how
    /// many; the jobs are queued when something needs the files.
    pub fn retry_failed(&mut self, author: &str) -> Result<usize> {
        let failed = self
            .store
            .facts()
            .failed_observations()
            .map_err(|e| e.to_string())?;
        let events: Vec<Event> = failed
            .into_iter()
            .filter(Observation::is_settled)
            .map(|o| Event::Observed {
                observation: Observation {
                    time: zs_model::now(),
                    seen: Seen::Asked { by: author.into() },
                    ..o
                },
            })
            .collect();
        let n = events.len();
        self.store.append(events).map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Ask the distributors for a number only a datasheet names. What one of them lists becomes a part.
    pub fn look_up(&mut self, mention: &Id) -> Result<LookUp> {
        mentions::look_up(self, mention)
    }
    /// Record a reviewer's decision as a review claim with author and reason.
    pub fn review(&mut self, decision: ReviewDecision) -> Result<u64> {
        review::review(self, decision)
    }

    /// All match candidates, open ones first: `(a, b, view from a's side)`.
    pub fn candidates(&self) -> Vec<(Id, Id, CandidateView)> {
        review::candidates(self)
    }

    /// Resolve a candidate: `merge` (b into a), `distinct`, or `link` (accept a symbol link).
    pub fn resolve_candidate(
        &mut self,
        a: &Id,
        b: &Id,
        resolution: &str,
        author: &str,
        reason: &str,
    ) -> Result<()> {
        review::resolve_candidate(self, a, b, resolution, author, reason)
    }

    /// Undo a merge: `id` is active again with the keys it had.
    pub fn unmerge(&mut self, id: &Id, author: &str, reason: &str) -> Result<()> {
        review::unmerge(self, id, author, reason)
    }

    /// Split an identity into new ones with the given labels and keys; the old id stays as history.
    pub fn split(
        &mut self,
        id: &Id,
        into: Vec<(String, Vec<zs_model::Key>)>,
        author: &str,
        reason: &str,
    ) -> Result<Vec<Id>> {
        review::split(self, id, into, author, reason)
    }

    /// Push one claim (a tenant upload, a manual statement) with author and reason.
    pub fn push_claim(&mut self, claim: zs_model::Claim, author: &str, reason: &str) -> Result<u64> {
        review::push_claim(self, claim, author, reason)
    }

    /// What each distributor says about the part, from the store while that is fresh. A distributor that is
    /// slow or fails says so in its own answer and holds up no other.
    pub fn offers(&mut self, part: &Id, force: bool) -> Vec<OfferAnswer> {
        let mut found = supply::offers(self, std::slice::from_ref(part), force);
        found.pop().map(|(_, answers)| answers).unwrap_or_default()
    }

    /// The same for many parts, in their order.
    pub fn offers_many(&mut self, parts: &[Id], force: bool) -> Vec<(Id, Vec<OfferAnswer>)> {
        supply::offers(self, parts, force)
    }

    /// What to ask with [`live_offers`], which needs no engine and so holds up nobody who does.
    pub fn live_question(&self, part: &Id) -> LiveQuestion {
        supply::live_question(self, part)
    }

    /// The current exchange rates, if there are any.
    pub fn rates(&mut self) -> Option<RateTable> {
        supply::rates(self)
    }
    /// Pin the current offers of these parts' orderables in snapshot artifacts, one per connection.
    pub fn snapshot(&mut self, parts: &[Id]) -> Result<Vec<Hash>> {
        supply::snapshot(self, parts)
    }

    /// The pins read from a part's datasheet that wait for a person.
    pub fn pin_proposal(&self, part: &Id) -> Option<view::PinProposal> {
        read::pin_proposal(self, &self.view(), &self.resolve(part))
    }

    /// Emit a part through a target (`web`, `kicad`) after the licence check for `audience`.
    pub fn emit(&mut self, part: &Id, target: &str, audience: &Audience) -> Result<EmissionView> {
        emit::emit(self, part, target, audience)
    }

    /// One library for many parts in a CAD format, after the licence check, with its notices.
    pub fn emit_library(&mut self, parts: &[Id], target: &str, audience: &Audience) -> Result<LibraryView> {
        emit::library(self, parts, target, audience)
    }
    /// The neutral artifacts of a part as one bundle for the web renderers, licence-checked for the web.
    pub fn bundle(&mut self, part: &Id, audience: &Audience) -> Result<BundleView> {
        emit::bundle(self, part, audience)
    }

    /// Write everything the licences allow to redistribute as shards, one per manufacturer.
    pub fn publish(&mut self, out: &Path, version: &str) -> Result<PublishReport> {
        mirror::publish(self, out, version)
    }

    /// Merge the shards of another installation, all or those of some manufacturers, from a directory or a
    /// URL. Shards that did not change since the last time are not read.
    pub fn pull(&mut self, from: &str, makers: &[String]) -> Result<PullReport> {
        if from.starts_with("https://") || from.starts_with("http://") {
            let mut net = Https::default();
            let base = from.trim_end_matches('/');
            return mirror::pull(self, &mut |path| net.get(&format!("{base}/{path}")), makers);
        }
        let dir = PathBuf::from(from);
        let mut read = |path: &str| {
            std::fs::read(dir.join(path)).map_err(|e| format!("{}: {e}", dir.join(path).display()))
        };
        mirror::pull(self, &mut read, makers)
    }
    /// Record a new version of a terms record (a person read the text, the source changed its terms) and
    /// return the artifacts it touches, as they are evaluated now.
    pub fn record_terms(
        &mut self,
        record: TermsRecord,
        author: &str,
        reason: &str,
    ) -> Result<Vec<ArtifactView>> {
        licence::record_terms(self, record, author, reason)
    }

    /// Artifacts resting on any version of this terms record, with their licence under the current one.
    pub fn terms_changed(&self, terms_id: &str) -> Vec<ArtifactView> {
        licence::terms_changed(self, terms_id)
    }

    // --- read models -----------------------------------------------------------------------------

    /// A page of the search index, brought up to date first. Its cost depends on what matches, not on how
    /// many parts there are.
    pub fn indexed(&self, query: &zs_store::IndexQuery) -> Result<zs_store::IndexPage> {
        index::search(self, query)
    }
    /// One part as a list shows it.
    pub fn part_hit(&self, id: &Id) -> Option<PartHit> {
        let p = &self.view();
        let id = self.store.resolve(id)?;
        if self.store.identity(&id)?.kind != zs_model::EntityKind::Part {
            return None;
        }
        self.hit(p, &id, &self.reliability(), &self.policy(), |_| true)
    }
    pub fn search(&self, query: &SearchQuery) -> Vec<PartHit> {
        self.search_page(query).map(|p| p.hits).unwrap_or_default()
    }

    /// Numbers only datasheets name, for the same question as [`Engine::search`]. They are no parts.
    pub fn search_mentions(&self, query: &SearchQuery) -> Vec<MentionView> {
        mentions::search(self, query)
    }

    /// A mention by the id its part would have; `None` once it is a part.
    pub fn mention(&self, id: &Id) -> Option<MentionView> {
        mentions::mention(self, id)
    }

    /// The mentions of exactly this number, one per manufacturer. Also takes an id.
    pub fn find_mentions(&self, number: &str) -> Vec<MentionView> {
        mentions::find(self, number)
    }

    /// The other parts that the datasheet of this part names.
    pub fn named_in_datasheet(&self, part: &Id) -> Vec<Id> {
        mentions::siblings(self, &self.resolve(part))
    }
    pub fn part(&self, id: &Id) -> Option<PartView> {
        read::part(self, id, &Audience::Anyone)
    }

    /// The part as one audience sees it: tenant claims only for their tenant.
    pub fn part_for(&self, id: &Id, audience: &Audience) -> Option<PartView> {
        read::part(self, id, audience)
    }

    pub fn artifact(&self, hash: &Hash) -> Option<ArtifactView> {
        self.artifact_for(hash, &Audience::Anyone)
    }

    /// An artifact as one audience sees it; that of another tenant does not exist for it.
    pub fn artifact_for(&self, hash: &Hash, audience: &Audience) -> Option<ArtifactView> {
        self.artifact_of(hash, audience)
            .map(|a| self.artifact_view_for(&a, audience))
    }

    /// Bytes of an artifact if the licence lets them leave through the web to `audience`.
    pub fn artifact_bytes(&self, hash: &Hash, audience: &Audience) -> Result<Vec<u8>> {
        licence::artifact_bytes(self, hash, audience)
    }

    pub fn lineage(&self, hash: &Hash) -> LineageView {
        read::lineage(self, hash)
    }

    pub fn review_queue(&self) -> Vec<ReviewItem> {
        read::review_queue(self)
    }

    pub fn conflicts(&self) -> Vec<ConflictView> {
        read::conflicts(self)
    }

    pub fn sources(&self) -> Vec<SourceView> {
        read::sources(self)
    }

    pub fn stats(&self) -> Stats {
        read::stats(self)
    }
}
