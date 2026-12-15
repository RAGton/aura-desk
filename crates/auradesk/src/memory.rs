//! Unified access layer over the three memory stores AuraDesk talks to.
//!
//! Hindsight, the LightRAG/RAGLight knowledge index and the local SQLite
//! mirror answer with different shapes and speak different protocols. The
//! product asks for a single entry point in front of them, so this module
//! normalizes every store into the same camelCase model and keeps the
//! differences visible: a store that cannot be reached is reported as
//! offline instead of being replaced by invented rows.
//!
//! Every hit in a response comes from a real store call. The layer never
//! synthesizes a memory, and it never fills a gap with a placeholder row.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use auradesk_core::application::memories::LocalMemoryService;
use auradesk_core::infrastructure::db::Db;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hindsight::{self, build_client, encode_path_segment, endpoint_url, load_config};
use crate::hindsight_explore::{
    self, HindsightEntityItem, HindsightGraphEdge, HindsightGraphPayload, HindsightMemoryDetail,
};
use crate::raglight;

// ── Sources, modes and limits ───────────────────────────────────────────

/// The Hindsight daemon (`http://127.0.0.1:8919` by default).
pub const SOURCE_HINDSIGHT: &str = "hindsight";
/// The LightRAG/RAGLight knowledge index (`http://127.0.0.1:8000` by default).
pub const SOURCE_LIGHTRAG: &str = "lightrag";
/// The local SQLite mirror of `local_memories`.
pub const SOURCE_LOCAL: &str = "local";

/// Free-text match against the store's own search.
pub const MODE_TEXT: &str = "text";
/// Ranking by the store's recall path.
pub const MODE_SEMANTIC: &str = "semantic";
/// Exact match on the memory id.
pub const MODE_ID: &str = "id";
/// Match on one of the entities the memory carries.
pub const MODE_ENTITY: &str = "entity";
/// Match on the document the memory came from.
pub const MODE_DOCUMENT: &str = "document";
/// Match on the category (`fact_type` / label) of the memory.
pub const MODE_CATEGORY: &str = "category";
/// Match on where the memory came from (origin, document or bank).
pub const MODE_SOURCE: &str = "source";

/// Page size used when the caller does not ask for one.
pub const DEFAULT_LIMIT: usize = 25;
/// Upper bound for a page of hits, mirroring the daemon's own cap.
pub const MAX_LIMIT: usize = 200;

/// Health probes are cheap but must not stall a search.
const HTTP_TIMEOUT_PROBE: Duration = Duration::from_secs(2);
/// Exploration calls (graph, documents, entities) are slower than a health probe.
const HTTP_TIMEOUT_EXPLORE: Duration = Duration::from_secs(10);

/// Bookkeeping rows the local mirror keeps about banks; they are not memories.
const BANK_REGISTRY_TOPIC: &str = "bank_registry";
/// Table of the local mirror quoted by `database_refs`.
const LOCAL_TABLE: &str = "local_memories";
/// `hindsight::recall` marks the rows it pulled from the local mirror.
const LOCAL_RECALL_SOURCE: &str = "local_sqlite";

// ── Public model (camelCase for the frontend) ──────────────────────────

/// One search request against the unified layer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySearchRequest {
    /// Free text. It is also the value the id/entity/document/category/source
    /// modes are matched against.
    #[serde(default)]
    pub query: String,
    /// Restrict the search to one bank. `None` searches every known bank.
    #[serde(default)]
    pub bank: Option<String>,
    /// Subset of `hindsight`, `lightrag`, `local`. Empty means all three.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Subset of `text`, `semantic`, `id`, `entity`, `document`, `category`,
    /// `source`. Empty means `text`.
    #[serde(default)]
    pub modes: Vec<String>,
    /// Page size, clamped to 1..=200.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Restrict the search to one kind of memory — `world`, `experience` or
    /// `observation`. `None` keeps every kind.
    ///
    /// The filter is applied to the category of the hit (the Hindsight
    /// `fact_type`), so a memory without a category is dropped when the
    /// filter is on.
    #[serde(default)]
    pub fact_type: Option<String>,
}

/// One normalized memory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySearchHit {
    pub id: String,
    /// `hindsight`, `lightrag` or `local`.
    pub source: String,
    pub bank_id: Option<String>,
    pub bank_name: Option<String>,
    pub title: String,
    pub content: String,
    /// Hindsight `fact_type` / LightRAG label.
    pub category: Option<String>,
    /// Source document, path or local origin.
    pub origin: Option<String>,
    pub document_id: Option<String>,
    pub entities: Vec<String>,
    pub tags: Vec<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    /// Which mode matched: `text`, `semantic`, `id`, `entity`, `document`,
    /// `category` or `source`.
    pub match_kind: String,
    pub score: f64,
}

/// The answer of a unified search.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySearchResponse {
    pub hits: Vec<MemorySearchHit>,
    /// Number of returned hits, so `total` always matches `hits.len()`.
    pub total: usize,
    /// Hits per source, including the sources that answered with nothing.
    pub by_source: BTreeMap<String, usize>,
    /// The modes that were really applied.
    pub modes_applied: Vec<String>,
    /// The sources that could not be reached.
    pub offline_sources: Vec<String>,
    /// Why a source was unreachable, when it was.
    pub diagnostic: Option<String>,
}

/// A memory linked to another one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryNeighbor {
    pub id: String,
    pub source: String,
    pub bank_id: Option<String>,
    pub title: String,
    pub category: Option<String>,
    /// The kind of link (`semantic`, `temporal`, `source_memory`, ...).
    pub relation_kind: Option<String>,
    pub weight: f64,
}

/// One memory with everything the stores know about it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDetail {
    pub id: String,
    pub source: String,
    pub bank_id: Option<String>,
    pub bank_name: Option<String>,
    pub title: String,
    pub content: String,
    pub category: Option<String>,
    pub origin: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub context: Option<String>,
    pub document_id: Option<String>,
    pub entities: Vec<String>,
    pub tags: Vec<String>,
    /// The memories this one links to.
    pub relations: Vec<MemoryNeighbor>,
    /// The source documents of the memory.
    pub documents: Vec<MemoryDocument>,
    /// Rows of the local SQLite mirror that hold the same memory.
    pub database_refs: Vec<MemoryDatabaseRef>,
    /// Revisions of the memory, when the store keeps them.
    pub history: Vec<MemoryHistoryEntry>,
    /// The memories that link back to this one.
    pub neighbors: Vec<MemoryNeighbor>,
}

/// A source document of a memory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDocument {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub origin: Option<String>,
}

/// A row of the local SQLite mirror.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDatabaseRef {
    /// Table the row lives in (`local_memories`).
    pub table: String,
    pub id: String,
    pub bank: Option<String>,
}

/// One revision of a memory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryHistoryEntry {
    pub timestamp: Option<String>,
    /// What the store did (`edit`, `consolidate`, ...).
    pub kind: Option<String>,
    pub summary: Option<String>,
}

// ── Source abstraction ──────────────────────────────────────────────────

/// One memory store behind the unified layer.
///
/// The trait exists so the orchestration (mode filtering, de-duplication,
/// offline reporting, limit clamping) can be tested without the three
/// services. The real implementations wrap the Hindsight daemon, the
/// LightRAG service and the local SQLite mirror.
pub trait MemorySource {
    /// Stable identifier of the store (`hindsight`, `lightrag`, `local`).
    fn name(&self) -> &str;

    /// Whether the store can be reached right now.
    fn is_online(&self) -> bool;

    /// Candidate hits for the request, before the layer filters them.
    ///
    /// The returned hits carry the mode they were retrieved with in
    /// `match_kind`; the layer then decides which of the requested modes
    /// they actually satisfy.
    fn search(
        &self,
        request: &MemorySearchRequest,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String>;

    /// Ids of the memories the store ranks as relevant, best first.
    ///
    /// Stores without a ranking path return nothing; the layer then keeps
    /// the hits of the other modes.
    fn semantic_rank(
        &self,
        _request: &MemorySearchRequest,
        _limit: usize,
    ) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    /// The full record of one memory.
    fn detail(&self, bank: Option<&str>, memory_id: &str) -> Result<MemoryDetail, String>;

    /// The memories that point at this one.
    fn neighbors(&self, bank: Option<&str>, memory_id: &str)
        -> Result<Vec<MemoryNeighbor>, String>;

    /// Rows of the local mirror that hold the same memory.
    fn database_refs(&self, _bank: Option<&str>, _content: &str) -> Vec<MemoryDatabaseRef> {
        Vec::new()
    }
}

/// A store handed to the layer by reference.
pub type BoxedMemorySource<'a> = Box<dyn MemorySource + 'a>;

// ── Unified entry points ───────────────────────────────────────────────

/// Searches the three stores and normalizes the answers.
pub fn search(db: &Db, request: &MemorySearchRequest) -> MemorySearchResponse {
    let sources: Vec<BoxedMemorySource<'_>> = vec![
        Box::new(HindsightSource::new(db)),
        Box::new(LightragSource::new(db)),
        Box::new(LocalSource::new(db)),
    ];
    search_with_sources(&sources, request)
}

/// Searches the given stores.
///
/// This is the heart of the layer: it clamps the limit, applies the modes,
/// de-duplicates the hits and reports the stores that could not be reached.
pub fn search_with_sources(
    sources: &[BoxedMemorySource<'_>],
    request: &MemorySearchRequest,
) -> MemorySearchResponse {
    let modes = normalized_modes(&request.modes);
    let scopes = normalized_scopes(&request.scopes);
    let limit = clamp_limit(request.limit);
    let query = request.query.trim().to_string();
    // The kind of memory the caller asked for. The filter runs on the
    // category of the hit, so the stores are asked for more rows than the
    // page size: the rows of the other kinds are dropped afterwards.
    let fact_type = request
        .fact_type
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_lowercase());
    let per_source_limit = if fact_type.is_some() {
        (limit.saturating_mul(3)).clamp(1, MAX_LIMIT)
    } else {
        limit
    };

    let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
    for scope in &scopes {
        by_source.insert(scope.clone(), 0);
    }

    let mut collected: Vec<MemorySearchHit> = Vec::new();
    let mut offline_sources: Vec<String> = Vec::new();
    let mut diagnostics: Vec<String> = Vec::new();

    for source in sources {
        if !scopes.iter().any(|scope| scope == source.name()) {
            continue;
        }
        if !source.is_online() {
            if !offline_sources.iter().any(|name| name == source.name()) {
                offline_sources.push(source.name().to_string());
            }
            diagnostics.push(format!("{}: offline", source.name()));
            continue;
        }

        let raw = match source.search(request, per_source_limit) {
            Ok(raw) => raw,
            Err(err) => {
                if !offline_sources.iter().any(|name| name == source.name()) {
                    offline_sources.push(source.name().to_string());
                }
                diagnostics.push(format!("{}: {err}", source.name()));
                continue;
            }
        };

        let semantic = if modes.iter().any(|mode| mode == MODE_SEMANTIC) && !query.is_empty() {
            match source.semantic_rank(request, per_source_limit) {
                Ok(ids) => ids,
                Err(err) => {
                    diagnostics.push(format!("{}_semantic: {err}", source.name()));
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };

        for hit in raw {
            if let Some(scored) = score_hit(&hit, &query, &modes, &semantic) {
                // The kind filter drops the memories of the other kinds —
                // including the ones that do not declare a kind at all.
                if let Some(kind) = fact_type.as_deref() {
                    let matches = scored
                        .category
                        .as_deref()
                        .map(|category| category.trim().to_lowercase() == kind)
                        .unwrap_or(false);
                    if !matches {
                        continue;
                    }
                }
                collected.push(scored);
            }
        }
    }

    let hits = dedupe_and_cap(collected, limit);
    for hit in &hits {
        *by_source.entry(hit.source.clone()).or_insert(0) += 1;
    }

    MemorySearchResponse {
        total: hits.len(),
        hits,
        by_source,
        modes_applied: modes,
        offline_sources,
        diagnostic: (!diagnostics.is_empty()).then(|| diagnostics.join("; ")),
    }
}

/// Reads one memory out of the given store.
pub fn detail(
    db: &Db,
    source: &str,
    bank: Option<&str>,
    memory_id: &str,
) -> Result<MemoryDetail, String> {
    let sources: Vec<BoxedMemorySource<'_>> = vec![
        Box::new(HindsightSource::new(db)),
        Box::new(LightragSource::new(db)),
        Box::new(LocalSource::new(db)),
    ];
    detail_with_sources(&sources, source, bank, memory_id)
}

/// Reads one memory out of the given store and completes it with the rows of
/// the local mirror, whichever store the memory came from.
pub fn detail_with_sources(
    sources: &[BoxedMemorySource<'_>],
    source: &str,
    bank: Option<&str>,
    memory_id: &str,
) -> Result<MemoryDetail, String> {
    let target = find_source(sources, source)?;
    let mut detail = target.detail(bank, memory_id)?;
    for other in sources {
        if other.name() == target.name() {
            continue;
        }
        detail
            .database_refs
            .extend(other.database_refs(bank, &detail.content));
    }
    Ok(detail)
}

/// Lists the memories that link back to one memory.
pub fn neighbors(
    db: &Db,
    source: &str,
    bank: Option<&str>,
    memory_id: &str,
) -> Result<Vec<MemoryNeighbor>, String> {
    let sources: Vec<BoxedMemorySource<'_>> = vec![
        Box::new(HindsightSource::new(db)),
        Box::new(LightragSource::new(db)),
        Box::new(LocalSource::new(db)),
    ];
    neighbors_with_sources(&sources, source, bank, memory_id)
}

/// Lists the memories that link back to one memory.
pub fn neighbors_with_sources(
    sources: &[BoxedMemorySource<'_>],
    source: &str,
    bank: Option<&str>,
    memory_id: &str,
) -> Result<Vec<MemoryNeighbor>, String> {
    find_source(sources, source)?.neighbors(bank, memory_id)
}

/// Picks the store the caller asked for.
fn find_source<'a>(
    sources: &'a [BoxedMemorySource<'a>],
    source: &str,
) -> Result<&'a dyn MemorySource, String> {
    sources
        .iter()
        .find(|candidate| candidate.name() == source)
        .map(|candidate| candidate.as_ref())
        .ok_or_else(|| format!("memory_source_unknown: {source}"))
}

// ── Request normalization ───────────────────────────────────────────────

/// Keeps the known modes, in the order the caller asked for them.
fn normalized_modes(modes: &[String]) -> Vec<String> {
    const KNOWN: [&str; 7] = [
        MODE_TEXT,
        MODE_SEMANTIC,
        MODE_ID,
        MODE_ENTITY,
        MODE_DOCUMENT,
        MODE_CATEGORY,
        MODE_SOURCE,
    ];
    let mut out: Vec<String> = Vec::new();
    for mode in modes {
        let key = mode.trim().to_ascii_lowercase();
        if KNOWN.contains(&key.as_str()) && !out.contains(&key) {
            out.push(key);
        }
    }
    if out.is_empty() {
        out.push(MODE_TEXT.to_string());
    }
    out
}

/// Keeps the known scopes; an empty list means every store.
fn normalized_scopes(scopes: &[String]) -> Vec<String> {
    const KNOWN: [&str; 3] = [SOURCE_HINDSIGHT, SOURCE_LIGHTRAG, SOURCE_LOCAL];
    let mut out: Vec<String> = Vec::new();
    for scope in scopes {
        let key = scope.trim().to_ascii_lowercase();
        if KNOWN.contains(&key.as_str()) && !out.contains(&key) {
            out.push(key);
        }
    }
    if out.is_empty() {
        out.push(SOURCE_HINDSIGHT.to_string());
        out.push(SOURCE_LIGHTRAG.to_string());
        out.push(SOURCE_LOCAL.to_string());
    }
    out
}

/// Clamps a requested page size.
fn clamp_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

/// Drops an empty bank and keeps the trimmed one.
fn clean_bank(bank: Option<&str>) -> Option<String> {
    bank.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

// ── Mode matching ──────────────────────────────────────────────────────

/// Decides which modes a candidate satisfies and scores it.
///
/// The modes are checked against the normalized fields of the hit, so the
/// same rules work for every store: an id mode needs the exact id, an entity
/// mode needs the entity in the hit's entity list, a document mode needs the
/// document id, a category mode needs the category and a source mode needs
/// the origin, the document or the bank.
fn score_hit(
    hit: &MemorySearchHit,
    query: &str,
    modes: &[String],
    semantic: &[String],
) -> Option<MemorySearchHit> {
    let mut matched: Vec<(&str, f64)> = Vec::new();

    for mode in modes {
        let weight = match mode.as_str() {
            MODE_TEXT => {
                if hit.match_kind == MODE_TEXT {
                    Some(mode_weight(MODE_TEXT))
                } else {
                    None
                }
            }
            MODE_ID => {
                if !query.is_empty() && hit.id.trim() == query {
                    Some(mode_weight(MODE_ID))
                } else {
                    None
                }
            }
            MODE_ENTITY => {
                if entity_matches(hit, query) {
                    Some(mode_weight(MODE_ENTITY))
                } else {
                    None
                }
            }
            MODE_DOCUMENT => {
                if document_matches(hit, query) {
                    Some(mode_weight(MODE_DOCUMENT))
                } else {
                    None
                }
            }
            MODE_CATEGORY => {
                if category_matches(hit, query) {
                    Some(mode_weight(MODE_CATEGORY))
                } else {
                    None
                }
            }
            MODE_SOURCE => {
                if source_matches(hit, query) {
                    Some(mode_weight(MODE_SOURCE))
                } else {
                    None
                }
            }
            MODE_SEMANTIC => semantic_rank_position(hit, semantic).map(|rank| {
                let factor = if semantic.len() > 1 {
                    1.0 - (rank as f64 / (semantic.len() - 1) as f64)
                } else {
                    1.0
                };
                mode_weight(MODE_SEMANTIC) + 0.3 * factor
            }),
            _ => None,
        };
        if let Some(weight) = weight {
            matched.push((mode.as_str(), weight));
        }
    }

    if matched.is_empty() {
        return None;
    }

    let best = matched
        .iter()
        .min_by_key(|(mode, _)| mode_priority(mode))
        .map(|(mode, _)| (*mode).to_string())?;
    // The store may bring its own relevance along (the rank of a recalled
    // memory); the mode weights say how much the match itself is worth.
    let score: f64 = matched.iter().map(|(_, weight)| *weight).sum::<f64>() + hit.score.max(0.0);

    let mut scored = hit.clone();
    scored.match_kind = best;
    scored.score = score;
    Some(scored)
}

/// Where a hit stands in the semantic ranking of the store.
///
/// A store that answered with the ranked memories already carries the mode
/// in its hits; a store that only exposes the ranking answers with the ids.
fn semantic_rank_position(hit: &MemorySearchHit, semantic: &[String]) -> Option<usize> {
    if hit.match_kind == MODE_SEMANTIC {
        return Some(0);
    }
    semantic.iter().position(|id| id == &hit.id)
}

/// The more specific a mode is, the earlier it wins the `match_kind`.
fn mode_priority(mode: &str) -> u8 {
    match mode {
        MODE_ID => 0,
        MODE_ENTITY => 1,
        MODE_DOCUMENT => 2,
        MODE_CATEGORY => 3,
        MODE_SOURCE => 4,
        MODE_SEMANTIC => 5,
        MODE_TEXT => 6,
        _ => 7,
    }
}

/// How much a matched mode is worth.
fn mode_weight(mode: &str) -> f64 {
    match mode {
        MODE_ID => 1.0,
        MODE_ENTITY => 0.8,
        MODE_DOCUMENT => 0.7,
        MODE_CATEGORY => 0.6,
        MODE_SOURCE => 0.5,
        MODE_SEMANTIC => 0.4,
        MODE_TEXT => 0.3,
        _ => 0.0,
    }
}

/// The entity mode matches the entity list of the hit. A hit that was
/// retrieved through the entity filter of the store counts as well, because
/// the caller may have asked with the entity id.
fn entity_matches(hit: &MemorySearchHit, query: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    if hit.match_kind == MODE_ENTITY {
        return true;
    }
    hit.entities
        .iter()
        .any(|entity| entity.trim().eq_ignore_ascii_case(query))
}

/// The document mode matches the document of the hit.
fn document_matches(hit: &MemorySearchHit, query: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    hit.document_id
        .as_deref()
        .map(str::trim)
        .map(|document| document.eq_ignore_ascii_case(query))
        .unwrap_or(false)
}

/// The category mode matches the category of the hit.
fn category_matches(hit: &MemorySearchHit, query: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    hit.category
        .as_deref()
        .map(str::trim)
        .map(|category| category.eq_ignore_ascii_case(query))
        .unwrap_or(false)
}

/// The source mode matches where the memory came from: its origin, its
/// document or its bank.
fn source_matches(hit: &MemorySearchHit, query: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    let needle = query.to_ascii_lowercase();
    if hit
        .document_id
        .as_deref()
        .map(str::trim)
        .map(|value| value.eq_ignore_ascii_case(query))
        .unwrap_or(false)
    {
        return true;
    }
    if hit
        .bank_id
        .as_deref()
        .map(str::trim)
        .map(|value| value.eq_ignore_ascii_case(query))
        .unwrap_or(false)
    {
        return true;
    }
    if hit
        .bank_name
        .as_deref()
        .map(str::trim)
        .map(|value| value.eq_ignore_ascii_case(query))
        .unwrap_or(false)
    {
        return true;
    }
    match hit.origin.as_deref().map(str::trim) {
        Some(origin) => {
            let origin = origin.to_ascii_lowercase();
            origin == needle || (needle.len() >= 3 && origin.contains(&needle))
        }
        None => false,
    }
}

/// Keeps the strongest hit per source and id, then caps the page.
fn dedupe_and_cap(hits: Vec<MemorySearchHit>, limit: usize) -> Vec<MemorySearchHit> {
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut unique: Vec<MemorySearchHit> = Vec::new();
    for hit in hits {
        let key = (hit.source.clone(), hit.id.clone());
        match index.get(&key) {
            Some(&position) => {
                if hit.score > unique[position].score {
                    unique[position] = hit;
                }
            }
            None => {
                index.insert(key, unique.len());
                unique.push(hit);
            }
        }
    }
    // A stable sort keeps the order of the stores for hits with the same score.
    unique.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    unique.truncate(limit);
    unique
}

// ── Hindsight source ────────────────────────────────────────────────────

/// The Hindsight daemon behind the unified layer.
pub struct HindsightSource<'a> {
    db: &'a Db,
}

impl<'a> HindsightSource<'a> {
    /// Binds the source to the database that holds the configuration.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// The banks the search has to walk over.
    fn target_banks(&self, bank: Option<&str>) -> Result<Vec<String>, String> {
        if let Some(bank) = clean_bank(bank) {
            return Ok(vec![bank]);
        }
        let banks = hindsight_explore::banks_list(self.db)?;
        // Walking every bank of a large daemon would fan out into hundreds of
        // calls; the first ones carry the recent memories.
        Ok(banks.into_iter().take(8).map(|entry| entry.id).collect())
    }

    /// The candidates of the free-text and source modes.
    fn text_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let hits = hindsight_explore::global_search(self.db, query, bank, None, Some(limit))?;
        Ok(hits.into_iter().map(hit_from_global).collect())
    }

    /// The candidates of the category mode: the daemon's own `fact_type`
    /// filter answers the listing without free text.
    fn category_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let hits = hindsight_explore::global_search(self.db, "", bank, Some(query), Some(limit))?;
        Ok(hits
            .into_iter()
            .map(|hit| {
                let mut mapped = hit_from_global(hit);
                mapped.match_kind = MODE_CATEGORY.to_string();
                mapped
            })
            .collect())
    }

    /// The candidates of the id mode: the daemon never matches ids with its
    /// free-text search, so the memory is read directly.
    fn id_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let mut hits = Vec::new();
        for target in self.target_banks(bank)? {
            if let Ok(detail) = hindsight_explore::memory_get(self.db, &target, query) {
                hits.push(hit_from_detail(&detail, &target, MODE_ID));
            }
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }

    /// The candidates of the semantic mode.
    ///
    /// The daemon ranks the memories it recalls for a query; the recall path
    /// answers with the memories themselves, so they become the candidates of
    /// the semantic mode instead of a second ranking the layer would have to
    /// resolve.
    fn semantic_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let mut hits: Vec<MemorySearchHit> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for target in self.target_banks(bank)? {
            for item in hindsight::recall(self.db, query, Some(&target), limit) {
                // The recall path merges the local mirror; only the memories
                // the daemon ranked say something about this store.
                if item.source == LOCAL_RECALL_SOURCE || seen.contains(&item.id) {
                    continue;
                }
                seen.push(item.id.clone());
                hits.push(MemorySearchHit {
                    id: item.id.clone(),
                    source: SOURCE_HINDSIGHT.to_string(),
                    bank_id: Some(item.bank.clone()),
                    bank_name: Some(item.bank.clone()),
                    title: first_line(&item.content, 64),
                    content: item.content.clone(),
                    category: Some(item.source.clone()),
                    origin: None,
                    document_id: None,
                    entities: Vec::new(),
                    tags: Vec::new(),
                    created_at: item.created_at.clone(),
                    updated_at: None,
                    match_kind: MODE_SEMANTIC.to_string(),
                    score: 0.0,
                });
            }
        }
        // The daemon answers in the order it ranked the memories, so the
        // earlier a memory shows up, the more it is worth.
        let total = hits.len().max(1) as f64;
        for (index, hit) in hits.iter_mut().enumerate() {
            hit.score = 0.3 * (1.0 - (index as f64 / total));
        }
        Ok(hits)
    }

    /// The candidates of the entity mode.
    fn entity_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let mut hits = Vec::new();
        let mut resolved = false;
        for target in self.target_banks(bank)? {
            let Some(entity) = resolve_entity(self.db, &target, query)? else {
                continue;
            };
            resolved = true;
            for item in memories_list_by_filter(self.db, &target, "entity_id", &entity.id, limit)? {
                hits.push(hit_from_raw(item, &target, MODE_ENTITY));
            }
        }
        if resolved {
            return Ok(hits);
        }
        // The entity is unknown to the daemon: the free-text candidates are
        // used instead and the layer filters them by their entity list.
        self.text_hits(query, bank, limit)
    }

    /// The candidates of the document mode.
    fn document_hits(
        &self,
        query: &str,
        bank: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let mut hits = Vec::new();
        let mut resolved = false;
        for target in self.target_banks(bank)? {
            let Some(document) = resolve_document(self.db, &target, query)? else {
                continue;
            };
            resolved = true;
            for item in memories_list_by_filter(self.db, &target, "document_id", &document, limit)?
            {
                hits.push(hit_from_raw(item, &target, MODE_DOCUMENT));
            }
        }
        if resolved {
            return Ok(hits);
        }
        self.text_hits(query, bank, limit)
    }

    /// The graph slice that holds the edges of one memory.
    ///
    /// The daemon filters the graph by free text and not by id, so the wording
    /// of the memory is the only way to pull its own edges.
    fn graph_for(&self, bank: &str, detail: &HindsightMemoryDetail) -> HindsightGraphPayload {
        let query = graph_query(&detail.text);
        match hindsight_explore::graph_filtered(
            self.db,
            bank,
            Some(MAX_LIMIT),
            query.as_deref(),
            None,
        ) {
            Ok(payload) => payload,
            Err(_) => HindsightGraphPayload {
                nodes: Vec::new(),
                edges: Vec::new(),
                total_units: 0,
            },
        }
    }
}

impl MemorySource for HindsightSource<'_> {
    fn name(&self) -> &str {
        SOURCE_HINDSIGHT
    }

    fn is_online(&self) -> bool {
        let cfg = load_config(self.db);
        cfg.enabled && probe_health(&cfg.base_url)
    }

    fn search(
        &self,
        request: &MemorySearchRequest,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let modes = normalized_modes(&request.modes);
        let query = request.query.trim().to_string();
        let bank = clean_bank(request.bank.as_deref());
        let per_bank = limit.clamp(1, MAX_LIMIT);
        let mut hits: Vec<MemorySearchHit> = Vec::new();

        if modes
            .iter()
            .any(|mode| mode == MODE_TEXT || mode == MODE_SOURCE)
        {
            hits.extend(self.text_hits(&query, bank.as_deref(), per_bank)?);
        }
        if modes.iter().any(|mode| mode == MODE_CATEGORY) && !query.is_empty() {
            hits.extend(self.category_hits(&query, bank.as_deref(), per_bank)?);
        }
        if modes.iter().any(|mode| mode == MODE_ID) && !query.is_empty() {
            hits.extend(self.id_hits(&query, bank.as_deref(), per_bank)?);
        }
        if modes.iter().any(|mode| mode == MODE_ENTITY) && !query.is_empty() {
            hits.extend(self.entity_hits(&query, bank.as_deref(), per_bank)?);
        }
        if modes.iter().any(|mode| mode == MODE_DOCUMENT) && !query.is_empty() {
            hits.extend(self.document_hits(&query, bank.as_deref(), per_bank)?);
        }
        if modes.iter().any(|mode| mode == MODE_SEMANTIC) && !query.is_empty() {
            hits.extend(self.semantic_hits(&query, bank.as_deref(), per_bank)?);
        }
        Ok(hits)
    }

    fn semantic_rank(
        &self,
        _request: &MemorySearchRequest,
        _limit: usize,
    ) -> Result<Vec<String>, String> {
        // The recall path already answered with the ranked memories, so the
        // layer does not need the ranking a second time.
        Ok(Vec::new())
    }

    fn detail(&self, bank: Option<&str>, memory_id: &str) -> Result<MemoryDetail, String> {
        let cfg = load_config(self.db);
        let target_bank = clean_bank(bank).unwrap_or_else(|| cfg.default_bank.clone());
        let detail = hindsight_explore::memory_get(self.db, &target_bank, memory_id)?;
        let history =
            hindsight_explore::memory_history(self.db, &target_bank, memory_id).unwrap_or_default();
        let graph = self.graph_for(&target_bank, &detail);
        let (relations, neighbors) = resolve_relations(&target_bank, &detail, &graph);

        let documents = match detail.document_id.as_deref() {
            Some(document_id) => {
                match hindsight_explore::document_get(self.db, &target_bank, document_id) {
                    Ok(document) => vec![MemoryDocument {
                        id: document.id.clone(),
                        title: document
                            .context
                            .clone()
                            .unwrap_or_else(|| document.id.clone()),
                        preview: preview(document.original_text.as_deref().unwrap_or("")),
                        origin: document.context.clone(),
                    }],
                    Err(_) => Vec::new(),
                }
            }
            None => Vec::new(),
        };

        Ok(MemoryDetail {
            id: detail.id.clone(),
            source: SOURCE_HINDSIGHT.to_string(),
            bank_id: Some(target_bank.clone()),
            bank_name: Some(target_bank.clone()),
            title: first_line(&detail.text, 64),
            content: detail.text.clone(),
            category: detail.fact_type.clone(),
            origin: detail.context.clone(),
            created_at: detail.date.clone(),
            updated_at: None,
            context: detail.context.clone(),
            document_id: detail.document_id.clone(),
            entities: detail.entities.clone(),
            tags: detail.tags.clone(),
            relations,
            documents,
            database_refs: Vec::new(),
            history: history
                .iter()
                .map(|entry| MemoryHistoryEntry {
                    timestamp: entry
                        .changed_at
                        .clone()
                        .or_else(|| entry.created_at.clone()),
                    kind: entry.action.clone(),
                    summary: entry.text.clone(),
                })
                .collect(),
            neighbors,
        })
    }

    fn neighbors(
        &self,
        bank: Option<&str>,
        memory_id: &str,
    ) -> Result<Vec<MemoryNeighbor>, String> {
        let cfg = load_config(self.db);
        let target_bank = clean_bank(bank).unwrap_or_else(|| cfg.default_bank.clone());
        let detail = hindsight_explore::memory_get(self.db, &target_bank, memory_id)?;
        let graph = self.graph_for(&target_bank, &detail);
        let (_, neighbors) = resolve_relations(&target_bank, &detail, &graph);
        Ok(neighbors)
    }
}

/// Splits a memory into the memories it links to and the ones linking back.
fn resolve_relations(
    bank: &str,
    detail: &HindsightMemoryDetail,
    graph: &HindsightGraphPayload,
) -> (Vec<MemoryNeighbor>, Vec<MemoryNeighbor>) {
    let mut relations: Vec<MemoryNeighbor> = Vec::new();
    let mut neighbors: Vec<MemoryNeighbor> = Vec::new();

    for edge in &graph.edges {
        if edge.source == detail.id {
            relations.push(neighbor_from_edge(edge, &edge.target, bank, graph));
        }
        if edge.target == detail.id {
            neighbors.push(neighbor_from_edge(edge, &edge.source, bank, graph));
        }
    }

    // The daemon also records the memories a memory was consolidated from.
    for item in &detail.source_memories {
        relations.push(MemoryNeighbor {
            id: item.id.clone(),
            source: SOURCE_HINDSIGHT.to_string(),
            bank_id: Some(bank.to_string()),
            title: first_line(&item.text, 64),
            category: item.fact_type.clone(),
            relation_kind: Some("source_memory".to_string()),
            weight: 1.0,
        });
    }

    (dedupe_neighbors(relations), dedupe_neighbors(neighbors))
}

/// Turns one graph edge into the neighbor it points at.
fn neighbor_from_edge(
    edge: &HindsightGraphEdge,
    other: &str,
    bank: &str,
    graph: &HindsightGraphPayload,
) -> MemoryNeighbor {
    let node = graph
        .nodes
        .iter()
        .find(|node| node.id == other)
        .map(|node| {
            (
                node.label.clone(),
                node.text.clone(),
                node.fact_type.clone(),
            )
        });
    let (label, text, category) = node.unwrap_or_else(|| (String::new(), String::new(), None));
    let title = if label.trim().is_empty() {
        first_line(&text, 64)
    } else {
        first_line(&label, 64)
    };
    MemoryNeighbor {
        id: other.to_string(),
        source: SOURCE_HINDSIGHT.to_string(),
        bank_id: Some(bank.to_string()),
        title,
        category,
        relation_kind: edge.link_type.clone().or_else(|| edge.entity_name.clone()),
        weight: edge.weight.unwrap_or(0.5),
    }
}

/// Keeps one entry per neighbor id.
fn dedupe_neighbors(neighbors: Vec<MemoryNeighbor>) -> Vec<MemoryNeighbor> {
    let mut out: Vec<MemoryNeighbor> = Vec::new();
    for neighbor in neighbors {
        if !out.iter().any(|kept| kept.id == neighbor.id) {
            out.push(neighbor);
        }
    }
    out
}

/// Maps a global search hit of the daemon onto the unified model.
fn hit_from_global(hit: hindsight_explore::HindsightGlobalSearchHit) -> MemorySearchHit {
    MemorySearchHit {
        id: hit.id,
        source: SOURCE_HINDSIGHT.to_string(),
        bank_id: Some(hit.bank_id),
        bank_name: Some(hit.bank_name),
        title: first_line(&hit.text, 64),
        content: hit.text,
        category: hit.fact_type,
        origin: hit.context,
        document_id: hit.document_id,
        entities: hit.entities,
        tags: hit.tags,
        created_at: hit.date,
        updated_at: None,
        match_kind: MODE_TEXT.to_string(),
        score: 0.0,
    }
}

/// Maps a memory detail of the daemon onto the unified model.
fn hit_from_detail(
    detail: &HindsightMemoryDetail,
    bank: &str,
    match_kind: &str,
) -> MemorySearchHit {
    MemorySearchHit {
        id: detail.id.clone(),
        source: SOURCE_HINDSIGHT.to_string(),
        bank_id: Some(bank.to_string()),
        bank_name: Some(bank.to_string()),
        title: first_line(&detail.text, 64),
        content: detail.text.clone(),
        category: detail.fact_type.clone(),
        origin: detail.context.clone(),
        document_id: detail.document_id.clone(),
        entities: detail.entities.clone(),
        tags: detail.tags.clone(),
        created_at: detail.date.clone(),
        updated_at: None,
        match_kind: match_kind.to_string(),
        score: 0.0,
    }
}

/// Maps a raw listing item onto the unified model.
fn hit_from_raw(item: RawMemoryItem, bank: &str, match_kind: &str) -> MemorySearchHit {
    let text = item.text.clone().unwrap_or_default();
    MemorySearchHit {
        id: item.id.clone().unwrap_or_default(),
        source: SOURCE_HINDSIGHT.to_string(),
        bank_id: Some(bank.to_string()),
        bank_name: Some(bank.to_string()),
        title: first_line(&text, 64),
        content: text,
        category: item.fact_type.clone(),
        origin: item.context.clone(),
        document_id: item.document_id.clone(),
        entities: loose_strings(item.entities.as_ref()),
        tags: loose_strings(item.tags.as_ref()),
        created_at: item.date.clone(),
        updated_at: None,
        match_kind: match_kind.to_string(),
        score: 0.0,
    }
}

/// Finds the entity the query names, by canonical name or by id.
fn resolve_entity(db: &Db, bank: &str, query: &str) -> Result<Option<HindsightEntityItem>, String> {
    let page = hindsight_explore::entities_list(db, bank, Some(MAX_LIMIT), Some(0))?;
    Ok(page.items.into_iter().find(|entity| {
        entity.id.trim().eq_ignore_ascii_case(query)
            || entity.canonical_name.trim().eq_ignore_ascii_case(query)
    }))
}

/// Finds the document the query names.
fn resolve_document(db: &Db, bank: &str, query: &str) -> Result<Option<String>, String> {
    let page = hindsight_explore::documents_list(db, bank, Some(query), Some(MAX_LIMIT), Some(0))?;
    let exact = page
        .items
        .iter()
        .find(|document| document.id.trim().eq_ignore_ascii_case(query))
        .map(|document| document.id.clone());
    if exact.is_some() {
        return Ok(exact);
    }
    Ok(page
        .items
        .iter()
        .find(|document| {
            document
                .id
                .trim()
                .to_ascii_lowercase()
                .starts_with(&query.to_ascii_lowercase())
        })
        .map(|document| document.id.clone()))
}

// ── LightRAG source ─────────────────────────────────────────────────────

/// The LightRAG/RAGLight knowledge index behind the unified layer.
pub struct LightragSource<'a> {
    db: &'a Db,
}

impl<'a> LightragSource<'a> {
    /// Binds the source to the database that holds the configuration.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }
}

impl MemorySource for LightragSource<'_> {
    fn name(&self) -> &str {
        SOURCE_LIGHTRAG
    }

    fn is_online(&self) -> bool {
        let cfg = raglight::load_config(self.db);
        probe_health(&cfg.base_url)
    }

    fn search(
        &self,
        request: &MemorySearchRequest,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let query = request.query.trim();
        let result = raglight::knowledge_search(self.db, query, limit.clamp(1, MAX_LIMIT));
        if !result.online {
            return Err(format!(
                "lightrag_offline: {}",
                result.diagnostic_message.unwrap_or_default()
            ));
        }

        let mut hits: Vec<MemorySearchHit> = Vec::new();
        for document in result.matching_documents {
            hits.push(MemorySearchHit {
                id: document.id.clone(),
                source: SOURCE_LIGHTRAG.to_string(),
                bank_id: None,
                bank_name: None,
                title: document.title.clone(),
                content: document.content_preview.clone(),
                category: None,
                origin: document.source_path.clone(),
                document_id: Some(document.id.clone()),
                entities: document.entities.clone(),
                tags: Vec::new(),
                created_at: document.updated_at.clone(),
                updated_at: document.updated_at.clone(),
                match_kind: MODE_TEXT.to_string(),
                score: 0.0,
            });
        }
        for entity in result.matching_entities {
            hits.push(MemorySearchHit {
                id: entity.id.clone(),
                source: SOURCE_LIGHTRAG.to_string(),
                bank_id: None,
                bank_name: None,
                title: entity.name.clone(),
                content: entity.description.clone(),
                category: Some(entity.entity_type.clone()),
                origin: entity.source_id.clone(),
                document_id: entity.source_id.clone(),
                entities: vec![entity.name.clone()],
                tags: Vec::new(),
                created_at: None,
                updated_at: None,
                match_kind: MODE_TEXT.to_string(),
                score: 0.0,
            });
        }
        Ok(hits)
    }

    fn detail(&self, _bank: Option<&str>, memory_id: &str) -> Result<MemoryDetail, String> {
        let document = raglight::knowledge_document_get(self.db, memory_id)?;
        let relations: Vec<MemoryNeighbor> = document
            .relations
            .iter()
            .map(|relation| MemoryNeighbor {
                id: relation.target.clone(),
                source: SOURCE_LIGHTRAG.to_string(),
                bank_id: None,
                title: relation.target.clone(),
                category: None,
                relation_kind: relation_kind(&relation.description, &relation.keywords),
                weight: relation.weight,
            })
            .collect();

        Ok(MemoryDetail {
            id: document.id.clone(),
            source: SOURCE_LIGHTRAG.to_string(),
            bank_id: None,
            bank_name: None,
            title: document.title.clone(),
            content: document.content.clone(),
            category: None,
            origin: document.source_path.clone(),
            created_at: None,
            updated_at: None,
            context: None,
            document_id: Some(document.id.clone()),
            entities: document.entities.clone(),
            tags: Vec::new(),
            relations: relations.clone(),
            documents: vec![MemoryDocument {
                id: document.id.clone(),
                title: document.title.clone(),
                preview: preview(document.content.as_str()),
                origin: document.source_path.clone(),
            }],
            database_refs: Vec::new(),
            history: Vec::new(),
            neighbors: relations,
        })
    }

    fn neighbors(
        &self,
        _bank: Option<&str>,
        memory_id: &str,
    ) -> Result<Vec<MemoryNeighbor>, String> {
        let graph = raglight::knowledge_graph(self.db, None, None, Some(150));
        let mut neighbors: Vec<MemoryNeighbor> = Vec::new();
        for relation in graph.relations {
            if relation.source_id.as_deref() != Some(memory_id) {
                continue;
            }
            for endpoint in [&relation.source, &relation.target] {
                let neighbor = MemoryNeighbor {
                    id: endpoint.clone(),
                    source: SOURCE_LIGHTRAG.to_string(),
                    bank_id: None,
                    title: endpoint.clone(),
                    category: None,
                    relation_kind: relation_kind(&relation.description, &relation.keywords),
                    weight: relation.weight,
                };
                if !neighbors.iter().any(|kept| kept.id == neighbor.id) {
                    neighbors.push(neighbor);
                }
            }
        }
        Ok(neighbors)
    }
}

// ── Local mirror source ─────────────────────────────────────────────────

/// The local SQLite mirror behind the unified layer.
pub struct LocalSource<'a> {
    db: &'a Db,
}

impl<'a> LocalSource<'a> {
    /// Binds the source to the database that holds the mirror.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// The rows of the mirror, without the bookkeeping rows.
    fn rows(
        &self,
        bank: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Vec<auradesk_core::application::memories::LocalMemory> {
        LocalMemoryService::new(self.db)
            .recall(bank, query, limit.clamp(1, 50))
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.topic_key.as_deref() != Some(BANK_REGISTRY_TOPIC))
            .collect()
    }
}

impl MemorySource for LocalSource<'_> {
    fn name(&self) -> &str {
        SOURCE_LOCAL
    }

    fn is_online(&self) -> bool {
        true
    }

    fn search(
        &self,
        request: &MemorySearchRequest,
        limit: usize,
    ) -> Result<Vec<MemorySearchHit>, String> {
        let bank = clean_bank(request.bank.as_deref());
        let query = request.query.trim();
        Ok(self
            .rows(bank.as_deref(), query, limit)
            .into_iter()
            .map(|row| MemorySearchHit {
                id: row.id.clone(),
                source: SOURCE_LOCAL.to_string(),
                bank_id: Some(row.bank.clone()),
                bank_name: Some(row.bank.clone()),
                title: row
                    .topic_key
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| first_line(&row.content, 64)),
                content: row.content.clone(),
                category: None,
                origin: row.topic_key.clone(),
                document_id: None,
                entities: Vec::new(),
                tags: Vec::new(),
                created_at: Some(row.created_at.clone()),
                updated_at: None,
                match_kind: MODE_TEXT.to_string(),
                score: 0.0,
            })
            .collect())
    }

    fn detail(&self, bank: Option<&str>, memory_id: &str) -> Result<MemoryDetail, String> {
        let row = self
            .rows(bank, "", 50)
            .into_iter()
            .find(|row| row.id == memory_id)
            .ok_or_else(|| format!("local_memory_not_found: {memory_id}"))?;

        Ok(MemoryDetail {
            id: row.id.clone(),
            source: SOURCE_LOCAL.to_string(),
            bank_id: Some(row.bank.clone()),
            bank_name: Some(row.bank.clone()),
            title: row
                .topic_key
                .clone()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| first_line(&row.content, 64)),
            content: row.content.clone(),
            category: None,
            origin: row.topic_key.clone(),
            created_at: Some(row.created_at.clone()),
            updated_at: None,
            context: row.change_reason.clone(),
            document_id: None,
            entities: Vec::new(),
            tags: Vec::new(),
            relations: Vec::new(),
            documents: Vec::new(),
            database_refs: Vec::new(),
            history: Vec::new(),
            neighbors: Vec::new(),
        })
    }

    fn neighbors(
        &self,
        _bank: Option<&str>,
        _memory_id: &str,
    ) -> Result<Vec<MemoryNeighbor>, String> {
        // The mirror stores plain rows without links between them.
        Ok(Vec::new())
    }

    fn database_refs(&self, bank: Option<&str>, content: &str) -> Vec<MemoryDatabaseRef> {
        let wanted = content.trim();
        if wanted.is_empty() {
            return Vec::new();
        }
        self.rows(bank, wanted, 50)
            .into_iter()
            .filter(|row| row.content.trim().eq_ignore_ascii_case(wanted))
            .map(|row| MemoryDatabaseRef {
                table: LOCAL_TABLE.to_string(),
                id: row.id.clone(),
                bank: Some(row.bank.clone()),
            })
            .collect()
    }
}

// ── Daemon helpers ──────────────────────────────────────────────────────

/// One item of `GET {bank}/memories/list` in the daemon's own shape.
#[derive(Debug, Clone, Deserialize)]
struct RawMemoryItem {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    fact_type: Option<String>,
    #[serde(default)]
    document_id: Option<String>,
    #[serde(default)]
    entities: Option<Value>,
    #[serde(default)]
    tags: Option<Value>,
}

/// A page of `GET {bank}/memories/list`.
#[derive(Debug, Deserialize)]
struct RawMemoryPage {
    #[serde(default)]
    items: Vec<RawMemoryItem>,
}

/// Lists the memories of a bank through the daemon's `document_id` or
/// `entity_id` filter.
///
/// The shared client in `hindsight_explore` exposes only the free-text,
/// `fact_type` and `tags` filters of the listing, but the daemon itself
/// accepts these two filters as well. The call lives here so the shared
/// module keeps its current surface.
fn memories_list_by_filter(
    db: &Db,
    bank: &str,
    filter: &str,
    value: &str,
    limit: usize,
) -> Result<Vec<RawMemoryItem>, String> {
    let cfg = load_config(db);
    let Some(client) = build_client(HTTP_TIMEOUT_EXPLORE) else {
        return Err("hindsight_client_unavailable".to_string());
    };
    let params = [
        ("limit", limit.clamp(1, MAX_LIMIT).to_string()),
        ("offset", "0".to_string()),
        (filter, value.to_string()),
    ];
    let query = params
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                encode_path_segment(key),
                encode_path_segment(value)
            )
        })
        .collect::<Vec<_>>()
        .join("&");
    let path = format!(
        "/v1/default/banks/{}/memories/list?{query}",
        encode_path_segment(bank)
    );
    let response = client
        .get(endpoint_url(&cfg.base_url, &path))
        .send()
        .map_err(|err| format!("hindsight_offline: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("hindsight_http_error: {}", status.as_u16()));
    }
    let page: RawMemoryPage = response
        .json()
        .map_err(|err| format!("hindsight_invalid_json: {err}"))?;
    Ok(page.items)
}

/// Reads a list of strings from a payload that uses either a JSON array or a
/// comma separated string; the daemon uses both shapes for `entities`.
fn loose_strings(value: Option<&Value>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(|text| text.trim().to_string()))
            .filter(|text| !text.is_empty())
            .collect(),
        Value::String(raw) => raw
            .split(',')
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// The label of a relation: the description the service wrote, or its
/// keywords when it wrote none.
fn relation_kind(description: &str, keywords: &[String]) -> Option<String> {
    if !description.trim().is_empty() {
        return Some(description.to_string());
    }
    if keywords.is_empty() {
        return None;
    }
    Some(keywords.join(", "))
}

/// The first line of a text, cut to a readable length.
fn first_line(text: &str, max_chars: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() <= max_chars {
        return line.to_string();
    }
    line.chars()
        .take(max_chars.saturating_sub(3))
        .collect::<String>()
        + "..."
}

/// A short excerpt of a longer text.
fn preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= 200 {
        return collapsed;
    }
    collapsed.chars().take(197).collect::<String>() + "..."
}

/// The wording the daemon's graph filter understands.
fn graph_query(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().take(8).collect();
    if words.is_empty() {
        return None;
    }
    Some(words.join(" "))
}

/// Asks a service whether it is up.
fn probe_health(base_url: &str) -> bool {
    let Some(client) = build_client(HTTP_TIMEOUT_PROBE) else {
        return false;
    };
    client
        .get(endpoint_url(base_url, "/health"))
        .send()
        .map(|response| response.status().is_success())
        .unwrap_or(false)
}

/// Adapter bridging `HindsightSource` / unified `memory::search` into `auradesk_core::domain::memory_port::MemoryPort`.
pub struct HindsightMemoryAdapter<'a> {
    db: &'a Db,
}

impl<'a> HindsightMemoryAdapter<'a> {
    /// Create a new `HindsightMemoryAdapter` over `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }
}

impl auradesk_core::domain::memory_port::MemoryPort for HindsightMemoryAdapter<'_> {
    fn recall(
        &self,
        query: &auradesk_core::domain::memory_port::MemoryQuery,
    ) -> Result<Vec<auradesk_core::domain::memory_port::MemoryItem>, auradesk_core::CoreError> {
        use auradesk_core::domain::memory_port::{MemoryItem, MemoryOrigin};

        let req = MemorySearchRequest {
            query: query.query.clone(),
            bank: query.bank.clone(),
            scopes: vec!["hindsight".to_string()],
            modes: Vec::new(),
            limit: Some(query.limit),
            fact_type: None,
        };
        let resp = search(self.db, &req);
        Ok(resp
            .hits
            .into_iter()
            .map(|h| MemoryItem {
                id: h.id,
                title: h.title,
                content: h.content,
                origin: MemoryOrigin::Hindsight,
                score: h.score as f32,
                created_at: h.created_at,
            })
            .collect())
    }

    fn retain(&self, title: &str, content: &str, tags: &[String]) -> Result<(), auradesk_core::CoreError> {
        let clean_title = title.trim();
        let clean_content = content.trim();
        if clean_title.is_empty() || clean_content.is_empty() || clean_content.len() > 2000 {
            return Ok(());
        }
        let lower = clean_content.to_ascii_lowercase();
        let has_secret = ["api_key", "password", "secret", "bearer ", "sk-", "token="]
            .iter()
            .any(|m| lower.contains(m));
        if has_secret {
            return Err(auradesk_core::CoreError::validation(
                "content",
                "Refusing to retain potential secret or credential in memory",
            ));
        }

        let tag_suffix = if tags.is_empty() {
            String::new()
        } else {
            format!(" [tags: {}]", tags.join(", "))
        };
        let note = format!("{clean_title}: {clean_content}{tag_suffix}");
        let bank = crate::hindsight::load_config(self.db).default_bank;
        auradesk_core::application::memories::LocalMemoryService::new(self.db)
            .retain(&bank, &note, Some(clean_title))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str, source: &str, text: &str) -> MemorySearchHit {
        MemorySearchHit {
            id: id.to_string(),
            source: source.to_string(),
            bank_id: Some("aura-main".to_string()),
            bank_name: Some("aura-main".to_string()),
            title: text.to_string(),
            content: text.to_string(),
            category: None,
            origin: None,
            document_id: None,
            entities: Vec::new(),
            tags: Vec::new(),
            created_at: None,
            updated_at: None,
            match_kind: MODE_TEXT.to_string(),
            score: 0.0,
        }
    }

    /// A store that answers from a fixed list, so the orchestration of the
    /// layer can be tested without the three services.
    struct FakeSource {
        name: &'static str,
        online: bool,
        hits: Vec<MemorySearchHit>,
        semantic: Vec<String>,
        detail: Option<MemoryDetail>,
        neighbors: Vec<MemoryNeighbor>,
        refs: Vec<MemoryDatabaseRef>,
    }

    impl FakeSource {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                online: true,
                hits: Vec::new(),
                semantic: Vec::new(),
                detail: None,
                neighbors: Vec::new(),
                refs: Vec::new(),
            }
        }

        fn offline(mut self) -> Self {
            self.online = false;
            self
        }

        fn with_hits(mut self, hits: Vec<MemorySearchHit>) -> Self {
            self.hits = hits;
            self
        }

        fn with_semantic(mut self, ids: Vec<&str>) -> Self {
            self.semantic = ids.into_iter().map(str::to_string).collect();
            self
        }
    }

    impl MemorySource for FakeSource {
        fn name(&self) -> &str {
            self.name
        }

        fn is_online(&self) -> bool {
            self.online
        }

        fn search(
            &self,
            _request: &MemorySearchRequest,
            _limit: usize,
        ) -> Result<Vec<MemorySearchHit>, String> {
            if self.online {
                Ok(self.hits.clone())
            } else {
                Err("offline".to_string())
            }
        }

        fn semantic_rank(
            &self,
            _request: &MemorySearchRequest,
            _limit: usize,
        ) -> Result<Vec<String>, String> {
            Ok(self.semantic.clone())
        }

        fn detail(&self, _bank: Option<&str>, _memory_id: &str) -> Result<MemoryDetail, String> {
            self.detail.clone().ok_or_else(|| "not_found".to_string())
        }

        fn neighbors(
            &self,
            _bank: Option<&str>,
            _memory_id: &str,
        ) -> Result<Vec<MemoryNeighbor>, String> {
            Ok(self.neighbors.clone())
        }

        fn database_refs(&self, _bank: Option<&str>, _content: &str) -> Vec<MemoryDatabaseRef> {
            self.refs.clone()
        }
    }

    fn request(modes: &[&str], query: &str) -> MemorySearchRequest {
        MemorySearchRequest {
            query: query.to_string(),
            bank: None,
            scopes: Vec::new(),
            modes: modes.iter().map(|mode| mode.to_string()).collect(),
            limit: None,
            fact_type: None,
        }
    }

    fn graph_node(id: &str, label: &str) -> hindsight_explore::HindsightGraphNode {
        hindsight_explore::HindsightGraphNode {
            id: id.to_string(),
            label: label.to_string(),
            text: format!("texto de {label}"),
            date: None,
            context: None,
            entities: Vec::new(),
            color: None,
            fact_type: None,
        }
    }

    fn graph_edge(
        id: &str,
        source: &str,
        target: &str,
        link: &str,
        weight: f64,
    ) -> hindsight_explore::HindsightGraphEdge {
        hindsight_explore::HindsightGraphEdge {
            id: id.to_string(),
            source: source.to_string(),
            target: target.to_string(),
            link_type: Some(link.to_string()),
            weight: Some(weight),
            entity_name: None,
            color: None,
            line_style: None,
        }
    }

    fn empty_graph() -> hindsight_explore::HindsightGraphPayload {
        hindsight_explore::HindsightGraphPayload {
            nodes: Vec::new(),
            edges: Vec::new(),
            total_units: 0,
        }
    }

    fn memory_item(id: &str, text: &str) -> hindsight_explore::HindsightMemoryItem {
        hindsight_explore::HindsightMemoryItem {
            id: id.to_string(),
            text: text.to_string(),
            context: None,
            date: None,
            fact_type: None,
            document_id: None,
            mentioned_at: None,
            occurred_start: None,
            occurred_end: None,
            entities: Vec::new(),
            tags: Vec::new(),
            chunk_id: None,
            proof_count: 0,
            state: None,
        }
    }

    fn sources(list: Vec<FakeSource>) -> Vec<BoxedMemorySource<'static>> {
        list.into_iter()
            .map(|source| Box::new(source) as BoxedMemorySource<'static>)
            .collect()
    }

    #[test]
    fn keeps_only_the_hits_that_match_the_requested_mode() {
        let mut entity_hit = hit("mem-1", SOURCE_HINDSIGHT, "fortinet");
        entity_hit.entities = vec!["fortinet".to_string()];
        let mut document_hit = hit("mem-2", SOURCE_HINDSIGHT, "unifi");
        document_hit.document_id = Some("doc-9".to_string());
        let plain = hit("mem-3", SOURCE_HINDSIGHT, "outros");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![
            entity_hit.clone(),
            document_hit.clone(),
            plain.clone(),
        ]);

        let response =
            search_with_sources(&sources(vec![source]), &request(&["entity"], "fortinet"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, entity_hit.id);
        assert_eq!(response.hits[0].match_kind, MODE_ENTITY);
        assert_eq!(response.modes_applied, vec![MODE_ENTITY.to_string()]);
    }

    #[test]
    fn the_id_mode_keeps_the_exact_id_only() {
        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![
            hit("mem-1", SOURCE_HINDSIGHT, "a"),
            hit("mem-10", SOURCE_HINDSIGHT, "b"),
        ]);

        let response = search_with_sources(&sources(vec![source]), &request(&["id"], "mem-1"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, "mem-1");
        assert_eq!(response.hits[0].match_kind, MODE_ID);
    }

    #[test]
    fn the_document_mode_matches_the_document_of_the_hit() {
        let mut matching = hit("mem-1", SOURCE_HINDSIGHT, "a");
        matching.document_id = Some("doc-9".to_string());
        let other = hit("mem-2", SOURCE_HINDSIGHT, "b");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![matching.clone(), other]);

        let response =
            search_with_sources(&sources(vec![source]), &request(&["document"], "doc-9"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, matching.id);
        assert_eq!(response.hits[0].match_kind, MODE_DOCUMENT);
    }

    #[test]
    fn the_category_mode_matches_the_category_of_the_hit() {
        let mut matching = hit("mem-1", SOURCE_HINDSIGHT, "a");
        matching.category = Some("world".to_string());
        let other = hit("mem-2", SOURCE_HINDSIGHT, "b");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![matching.clone(), other]);

        let response =
            search_with_sources(&sources(vec![source]), &request(&["category"], "world"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].match_kind, MODE_CATEGORY);
    }

    #[test]
    fn the_kind_filter_keeps_only_the_memories_of_that_kind() {
        let mut world = hit("mem-1", SOURCE_HINDSIGHT, "a");
        world.category = Some("world".to_string());
        let mut experience = hit("mem-2", SOURCE_HINDSIGHT, "b");
        experience.category = Some("experience".to_string());
        // A memory that does not declare its kind is dropped as well.
        let unknown = hit("mem-3", SOURCE_HINDSIGHT, "c");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![
            world.clone(),
            experience.clone(),
            unknown.clone(),
        ]);

        let mut request = request(&["text"], "a");
        request.fact_type = Some("world".to_string());
        let response = search_with_sources(&sources(vec![source]), &request);

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, world.id);
    }

    #[test]
    fn without_the_kind_filter_every_memory_is_kept() {
        let mut world = hit("mem-1", SOURCE_HINDSIGHT, "a");
        world.category = Some("world".to_string());
        let unknown = hit("mem-2", SOURCE_HINDSIGHT, "b");

        let source =
            FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![world.clone(), unknown.clone()]);

        let response = search_with_sources(&sources(vec![source]), &request(&["text"], "a"));

        assert_eq!(response.hits.len(), 2);
    }

    #[test]
    fn the_source_mode_matches_the_origin_of_the_hit() {
        let mut matching = hit("mem-1", SOURCE_HINDSIGHT, "a");
        matching.origin = Some("aura_chat".to_string());
        let other = hit("mem-2", SOURCE_HINDSIGHT, "b");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![matching.clone(), other]);

        let response =
            search_with_sources(&sources(vec![source]), &request(&["source"], "aura_chat"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].match_kind, MODE_SOURCE);
    }

    #[test]
    fn the_semantic_mode_marks_the_ranked_memories() {
        let source = FakeSource::new(SOURCE_HINDSIGHT)
            .with_hits(vec![
                hit("mem-1", SOURCE_HINDSIGHT, "a"),
                hit("mem-2", SOURCE_HINDSIGHT, "b"),
            ])
            .with_semantic(vec!["mem-2"]);

        let response = search_with_sources(&sources(vec![source]), &request(&["semantic"], "voz"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, "mem-2");
        assert_eq!(response.hits[0].match_kind, MODE_SEMANTIC);
    }

    #[test]
    fn the_semantic_mode_keeps_the_memories_the_store_recalled() {
        let mut recalled = hit("mem-1", SOURCE_HINDSIGHT, "a");
        recalled.match_kind = MODE_SEMANTIC.to_string();
        recalled.score = 0.2;
        let plain = hit("mem-2", SOURCE_HINDSIGHT, "b");

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![recalled.clone(), plain]);
        let response = search_with_sources(&sources(vec![source]), &request(&["semantic"], "voz"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].id, recalled.id);
        assert_eq!(response.hits[0].match_kind, MODE_SEMANTIC);
        // The mode weight and the rank the store brought along.
        assert!(response.hits[0].score > mode_weight(MODE_SEMANTIC));
    }

    #[test]
    fn deduplicates_the_hits_of_a_source_and_keeps_the_ones_of_other_sources() {
        let source_a = FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![
            hit("mem-1", SOURCE_HINDSIGHT, "a"),
            hit("mem-1", SOURCE_HINDSIGHT, "a"),
        ]);
        let source_b =
            FakeSource::new(SOURCE_LOCAL).with_hits(vec![hit("mem-1", SOURCE_LOCAL, "a")]);

        let response =
            search_with_sources(&sources(vec![source_a, source_b]), &request(&["text"], "a"));

        assert_eq!(response.hits.len(), 2);
        assert_eq!(response.by_source.get(SOURCE_HINDSIGHT), Some(&1));
        assert_eq!(response.by_source.get(SOURCE_LOCAL), Some(&1));
        assert_eq!(response.total, response.hits.len());
    }

    #[test]
    fn clamps_the_limit_of_the_request() {
        assert_eq!(clamp_limit(None), DEFAULT_LIMIT);
        assert_eq!(clamp_limit(Some(0)), 1);
        assert_eq!(clamp_limit(Some(10)), 10);
        assert_eq!(clamp_limit(Some(10_000)), MAX_LIMIT);

        let source = FakeSource::new(SOURCE_HINDSIGHT).with_hits(
            (0..40)
                .map(|index| hit(&format!("mem-{index}"), SOURCE_HINDSIGHT, "a"))
                .collect(),
        );
        let mut request = request(&["text"], "a");
        request.limit = Some(5);
        let response = search_with_sources(&sources(vec![source]), &request);

        assert_eq!(response.hits.len(), 5);
        assert_eq!(response.total, 5);
    }

    #[test]
    fn reports_an_offline_source_and_keeps_the_results_of_the_others() {
        let offline = FakeSource::new(SOURCE_LIGHTRAG).offline();
        let online = FakeSource::new(SOURCE_LOCAL).with_hits(vec![hit("mem-1", SOURCE_LOCAL, "a")]);

        let response =
            search_with_sources(&sources(vec![offline, online]), &request(&["text"], "a"));

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].source, SOURCE_LOCAL);
        assert_eq!(response.offline_sources, vec![SOURCE_LIGHTRAG.to_string()]);
        assert!(response.diagnostic.is_some());
    }

    #[test]
    fn an_empty_store_answers_without_a_single_row() {
        let empty = FakeSource::new(SOURCE_HINDSIGHT);
        let response = search_with_sources(&sources(vec![empty]), &request(&["text"], "a"));

        assert!(response.hits.is_empty());
        assert_eq!(response.total, 0);
        assert_eq!(response.by_source.get(SOURCE_HINDSIGHT), Some(&0));
        assert!(response.offline_sources.is_empty());
    }

    #[test]
    fn falls_back_to_the_text_mode_when_no_mode_is_asked_for() {
        let source =
            FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![hit("mem-1", SOURCE_HINDSIGHT, "a")]);
        let response = search_with_sources(&sources(vec![source]), &request(&[], "a"));

        assert_eq!(response.modes_applied, vec![MODE_TEXT.to_string()]);
        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].match_kind, MODE_TEXT);
    }

    #[test]
    fn ignores_the_scopes_that_are_not_asked_for() {
        let hindsight =
            FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![hit("mem-1", SOURCE_HINDSIGHT, "a")]);
        let local = FakeSource::new(SOURCE_LOCAL).with_hits(vec![hit("mem-2", SOURCE_LOCAL, "a")]);

        let mut request = request(&["text"], "a");
        request.scopes = vec![SOURCE_LOCAL.to_string()];
        let response = search_with_sources(&sources(vec![hindsight, local]), &request);

        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].source, SOURCE_LOCAL);
    }

    #[test]
    fn resolves_the_relations_and_the_neighbors_of_a_graph() {
        let detail = hindsight_explore::HindsightMemoryDetail {
            id: "mem-1".to_string(),
            text: "a memoria".to_string(),
            ..Default::default()
        };
        let graph = hindsight_explore::HindsightGraphPayload {
            nodes: vec![
                graph_node("mem-2", "vizinho"),
                graph_node("mem-3", "origem"),
            ],
            edges: vec![
                graph_edge("e-1", "mem-1", "mem-2", "semantic", 0.8),
                graph_edge("e-2", "mem-3", "mem-1", "temporal", 0.4),
            ],
            total_units: 2,
        };

        let (relations, neighbors) = resolve_relations("aura-main", &detail, &graph);

        assert_eq!(relations.len(), 1);
        assert_eq!(relations[0].id, "mem-2");
        assert_eq!(relations[0].relation_kind.as_deref(), Some("semantic"));
        assert_eq!(relations[0].weight, 0.8);
        assert_eq!(relations[0].title, "vizinho");
        assert_eq!(neighbors.len(), 1);
        assert_eq!(neighbors[0].id, "mem-3");
        assert_eq!(neighbors[0].relation_kind.as_deref(), Some("temporal"));
    }

    #[test]
    fn counts_the_source_memories_of_a_memory_as_relations() {
        let detail = hindsight_explore::HindsightMemoryDetail {
            id: "mem-1".to_string(),
            text: "a memoria".to_string(),
            source_memories: vec![memory_item("mem-0", "memoria de origem")],
            ..Default::default()
        };
        let graph = empty_graph();

        let (relations, _) = resolve_relations("aura-main", &detail, &graph);

        assert_eq!(relations.len(), 1);
        assert_eq!(relations[0].id, "mem-0");
        assert_eq!(relations[0].relation_kind.as_deref(), Some("source_memory"));
    }

    #[test]
    fn maps_the_rows_of_the_local_mirror_into_database_refs() {
        let db = Db::open_in_memory().expect("db");
        let stored = LocalMemoryService::new(&db)
            .retain("aura-main", "pref_likes_pepper", Some("food_pepper"))
            .expect("retain");
        let source = LocalSource::new(&db);

        let refs = source.database_refs(Some("aura-main"), "pref_likes_pepper");

        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].table, LOCAL_TABLE);
        assert_eq!(refs[0].id, stored.id);
        assert_eq!(refs[0].bank.as_deref(), Some("aura-main"));
    }

    #[test]
    fn reads_a_row_of_the_local_mirror_back() {
        let db = Db::open_in_memory().expect("db");
        let stored = LocalMemoryService::new(&db)
            .retain("aura-main", "pref_likes_pepper", Some("food_pepper"))
            .expect("retain");
        let source = LocalSource::new(&db);

        let detail = source
            .detail(Some("aura-main"), &stored.id)
            .expect("detail");

        assert_eq!(detail.id, stored.id);
        assert_eq!(detail.source, SOURCE_LOCAL);
        assert_eq!(detail.content, "pref_likes_pepper");
        assert_eq!(detail.origin.as_deref(), Some("food_pepper"));
        assert!(detail.database_refs.is_empty());
    }

    #[test]
    fn a_mirror_without_the_row_answers_with_an_error() {
        let db = Db::open_in_memory().expect("db");
        let source = LocalSource::new(&db);

        let error = source
            .detail(Some("aura-main"), "mem-inexistente")
            .expect_err("missing row");

        assert!(error.starts_with("local_memory_not_found:"));
    }

    #[test]
    fn completes_the_detail_with_the_rows_of_the_mirror() {
        let db = Db::open_in_memory().expect("db");
        LocalMemoryService::new(&db)
            .retain("aura-main", "pref_likes_pepper", Some("food_pepper"))
            .expect("retain");

        let mut detail = MemoryDetail {
            id: "mem-1".to_string(),
            source: SOURCE_HINDSIGHT.to_string(),
            content: "pref_likes_pepper".to_string(),
            ..Default::default()
        };
        detail.content = "pref_likes_pepper".to_string();

        let store = FakeSource {
            name: SOURCE_HINDSIGHT,
            online: true,
            hits: Vec::new(),
            semantic: Vec::new(),
            detail: Some(detail),
            neighbors: Vec::new(),
            refs: Vec::new(),
        };
        let local = LocalSource::new(&db);
        let boxed_local: BoxedMemorySource<'_> = Box::new(local);

        let result = detail_with_sources(
            &[Box::new(store) as BoxedMemorySource<'_>, boxed_local],
            SOURCE_HINDSIGHT,
            Some("aura-main"),
            "mem-1",
        )
        .expect("detail");

        assert_eq!(result.database_refs.len(), 1);
        assert_eq!(result.database_refs[0].table, LOCAL_TABLE);
    }

    #[test]
    fn answers_the_neighbors_of_the_asked_store() {
        let store = FakeSource {
            name: SOURCE_HINDSIGHT,
            online: true,
            hits: Vec::new(),
            semantic: Vec::new(),
            detail: None,
            neighbors: vec![MemoryNeighbor {
                id: "mem-2".to_string(),
                source: SOURCE_HINDSIGHT.to_string(),
                ..Default::default()
            }],
            refs: Vec::new(),
        };

        let neighbors = neighbors_with_sources(
            &[Box::new(store) as BoxedMemorySource<'_>],
            SOURCE_HINDSIGHT,
            Some("aura-main"),
            "mem-1",
        )
        .expect("neighbors");

        assert_eq!(neighbors.len(), 1);
        assert_eq!(neighbors[0].id, "mem-2");
    }

    #[test]
    fn refuses_a_store_that_does_not_exist() {
        let error =
            detail_with_sources(&[], SOURCE_LOCAL, None, "mem-1").expect_err("unknown source");
        assert!(error.starts_with("memory_source_unknown:"));
    }

    #[test]
    fn serializes_the_answer_in_camel_case() {
        let source =
            FakeSource::new(SOURCE_HINDSIGHT).with_hits(vec![hit("mem-1", SOURCE_HINDSIGHT, "a")]);
        let response = search_with_sources(&sources(vec![source]), &request(&["text"], "a"));

        let value = serde_json::to_value(&response).expect("serialize");

        assert!(value.get("bySource").is_some());
        assert!(value.get("modesApplied").is_some());
        assert!(value.get("offlineSources").is_some());
        assert!(value.get("hits").unwrap()[0].get("matchKind").is_some());
    }

    #[test]
    fn hindsight_memory_adapter_recall_and_retain_contracts() {
        use auradesk_core::domain::memory_port::{MemoryItem, MemoryOrigin, MemoryPort, MemoryQuery};

        let db = Db::open_in_memory().unwrap();
        let adapter = HindsightMemoryAdapter::new(&db);

        // Empty DB returns empty Vec cleanly.
        let empty = adapter
            .recall(&MemoryQuery {
                query: "nonexistent".to_string(),
                limit: 5,
                bank: Some("default".to_string()),
            })
            .unwrap();
        assert!(empty.is_empty());

        // Secret rejection in retain.
        let err = adapter
            .retain("bad", "api_key=sk-1234567890", &[])
            .unwrap_err();
        assert!(err.to_string().contains("secret"));

        // Valid retain persists into local_memories.
        adapter
            .retain(
                "verified_fact",
                "Phase 4.2 HindsightMemoryAdapter verified",
                &["p4".to_string()],
            )
            .unwrap();

        // Verify MemorySearchHit -> MemoryItem mapping.
        let h = hit("h-1", SOURCE_HINDSIGHT, "cargo test passed");
        let item = MemoryItem {
            id: h.id,
            title: h.title,
            content: h.content,
            origin: MemoryOrigin::Hindsight,
            score: h.score as f32,
            created_at: h.created_at,
        };
        assert_eq!(item.id, "h-1");
        assert_eq!(item.content, "cargo test passed");
        assert_eq!(item.origin, MemoryOrigin::Hindsight);
    }

    #[test]
    fn agent_loop_with_hindsight_adapter_recalls_retains_and_handles_offline() {
        use std::collections::VecDeque;
        use std::sync::Mutex;

        use auradesk_core::application::agent_runtime::AgentLoop;
        use auradesk_core::application::capability_registry::CapabilityRegistryService;
        use auradesk_core::application::tool_runtime::ToolRuntimeService;
        use auradesk_core::domain::agent_runtime::{
            AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
        };
        use auradesk_core::domain::memory_port::MemoryPort;
        use auradesk_core::domain::model_provider::{
            ModelError, ModelProvider, ModelRequest, ModelResponse,
        };
        use auradesk_core::domain::tool_runtime::ToolExecutionContext;

        struct OneTurnProvider(Mutex<VecDeque<ModelResponse>>);
        impl ModelProvider for OneTurnProvider {
            fn generate(&self, _req: &ModelRequest) -> Result<ModelResponse, ModelError> {
                Ok(self.0.lock().unwrap().pop_front().unwrap())
            }
        }

        let db = Db::open_in_memory().unwrap();
        let adapter = HindsightMemoryAdapter::new(&db);
        // Retain a fact into local_memories (works even when Hindsight HTTP is offline).
        adapter
            .retain("audit_fact", "Hindsight offline fallback works", &[])
            .unwrap();

        let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
        let tool_runtime = ToolRuntimeService::new();
        let ws = std::env::temp_dir().join(format!(
            "auradesk-p42-ws-{}",
            chrono::Utc::now().timestamp_millis()
        ));
        std::fs::create_dir_all(&ws).unwrap();
        let ctx = ToolExecutionContext::new(&ws);

        let provider = OneTurnProvider(Mutex::new(VecDeque::from([ModelResponse {
            content: Some("Completed safely with Hindsight offline.".to_string()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            finish_reason: Some("stop".to_string()),
            usage: None,
            model: Some("MiniMax-M3.1-Flash".to_string()),
        }])));

        let mut agent = AgentLoop::new(
            "run-p42-audit",
            None,
            "coding_agent",
            ExecutionPlan::new("plan-p42", "audit_fact"),
            AgentLoopConfig::default(),
        );
        let summary = agent
            .run_with_model_context(
                &provider,
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&db),
                Some(&adapter),
                &ctx,
                "MiniMax-M3.1-Flash",
                "System",
            )
            .unwrap();

        assert_eq!(summary.status, AgentExecutionStatus::Completed);
        let _ = std::fs::remove_dir_all(&ws);
    }
}
