use crate::capture::{
    CaptureByteSummary, CaptureContractStatusCounts, CaptureError, CaptureStageSummary,
    CaptureValidationReport, ContractRule, CoverageIndex, Lookup, StageSpec, bounded_pointer,
    ensure_regular_store, evaluate_rule, expect_object, expect_string, expect_u64, is_ascii_id,
    lookup_at, open_verified_stage, parse_contract, parse_link_key, parse_record_payload,
    parse_stage, read_bundle_file, reject_unknown_fields, require_field, resolve_store_path,
    summarize_value, value_length, value_type, walk_differences,
};
use crate::experiment_contract::{JsonValue, canonicalize_json_value, parse_json_value};
use crate::experiment_verify::{equivalent_path, store_sidecars};
use crate::hashing::{capture_pipeline_bundle_hash, capture_pipeline_bundle_id, payload_hash};
use crate::replay::{ReplayRecord, ReplaySource};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const CAPTURE_PIPELINE_BUNDLE_CONTRACT: &str = "aegis.capture.bundle/v2";
pub const CAPTURE_PIPELINE_VALIDATION_REPORT_CONTRACT: &str = "aegis.capture.validation-report/v2";
pub const CAPTURE_DIAGNOSIS_REPORT_CONTRACT: &str = "aegis.capture.diagnosis-report/v1";
pub const MAX_PIPELINE_STAGES: usize = 16;
const MAX_PIPELINE_LINKS: usize = 100_000;
const MAX_PIPELINE_RULES: usize = 256;
const MAX_PIPELINE_RECORD_DETAILS: usize = 500;
const MAX_PIPELINE_FINDINGS: usize = 500;
const MAX_PIPELINE_RESTORATIONS: usize = 500;
const MAX_PIPELINE_REPORT_BYTES: usize = 4 * 1024 * 1024;
const MAX_RESTORATION_VISITS: u64 = 1_000_000;

const PIPELINE_LIMITATIONS: &[&str] = &[
    "Evidence is limited to the explicitly declared and verified captures; observed boundaries do not prove the cause of a change or the behavior of an unobserved component.",
    "Correspondence is only the explicit opaque link-key claims supplied in the bundle; content, hashes, timestamps, positions and ordering are never used to infer identity.",
    "Ambiguous, conflicting or unlinked records are reported conservatively and are not reconnected by heuristic matching.",
    "Malformed or non-JSON payloads are reported as unsupported rather than semantically compared.",
    "Migrated legacy evidence remains legacy_migrated_internal_only and is never upgraded by diagnosis.",
    "Unkeyed BLAKE3 hashes and bundle IDs provide consistency/tamper-evidence, not authenticity against a coherent local rewriter.",
    "Empty-line frames are counted at stage level but are not paired across stages.",
    "No detection execution, Sigma/SIEM integration, live capture or root-cause claim is implemented.",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CapturePipelineRecordStatusCounts {
    pub matched_unchanged: u64,
    pub matched_representation_only: u64,
    pub matched_expected_change: u64,
    pub matched_unexpected_change: u64,
    pub matched_unknown: u64,
    pub unsupported: u64,
    pub unlinked: u64,
    pub ambiguous: u64,
    pub explicit_duplication_source: u64,
}

impl CapturePipelineRecordStatusCounts {
    fn increment(&mut self, classification: &str) {
        match classification {
            "matched_unchanged" => self.matched_unchanged += 1,
            "matched_representation_only" => self.matched_representation_only += 1,
            "matched_expected_change" => self.matched_expected_change += 1,
            "matched_unexpected_change" => self.matched_unexpected_change += 1,
            "matched_unknown" => self.matched_unknown += 1,
            "unsupported" => self.unsupported += 1,
            "unlinked" => self.unlinked += 1,
            "ambiguous" => self.ambiguous += 1,
            "explicit_duplication_source" => self.explicit_duplication_source += 1,
            _ => unreachable!("closed pipeline classification vocabulary"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureBoundaryCounts {
    pub link_declarations: u64,
    pub unique_link_keys: u64,
    pub unambiguous_links: u64,
    pub ambiguous_links: u64,
    pub explicit_duplication_groups: u64,
    pub duplicated_target_records: u64,
    pub from_statuses: CapturePipelineRecordStatusCounts,
    pub to_statuses: CapturePipelineRecordStatusCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureBoundaryReport {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub contract_version: String,
    pub counts: CaptureBoundaryCounts,
    pub byte_comparison: CaptureByteSummary,
    pub contract_statuses: CaptureContractStatusCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureStageCounts {
    pub stage_id: String,
    pub record_count: u64,
    pub empty_line_count: u64,
    pub incoming_statuses: Option<CapturePipelineRecordStatusCounts>,
    pub outgoing_statuses: Option<CapturePipelineRecordStatusCounts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureDiagnosisCounts {
    pub stage_count: u64,
    pub boundary_count: u64,
    pub link_declarations: u64,
    pub unique_link_keys: u64,
    pub unambiguous_links: u64,
    pub ambiguous_links: u64,
    pub explicit_duplication_groups: u64,
    pub duplicated_target_records: u64,
    pub disappearance_observations: u64,
    pub appearance_without_continuity_observations: u64,
    pub restoration_observations: u64,
    pub pairs_unchanged: u64,
    pub pairs_representation_only: u64,
    pub pairs_expected_change: u64,
    pub pairs_unexpected_change: u64,
    pub pairs_unknown: u64,
    pub pairs_unsupported: u64,
    pub pairs_ambiguous: u64,
    pub contract_statuses: CaptureContractStatusCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureBoundaryObservation {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub from_record_index: Option<u64>,
    pub to_record_index: Option<u64>,
    pub classification: String,
    pub reason_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct CaptureFirstObservations {
    pub expected_transformation: Option<CaptureBoundaryObservation>,
    pub unexpected_transformation: Option<CaptureBoundaryObservation>,
    pub disappearance: Option<CaptureBoundaryObservation>,
    pub duplication: Option<CaptureBoundaryObservation>,
    pub ambiguity: Option<CaptureBoundaryObservation>,
    pub unsupported_transformation: Option<CaptureBoundaryObservation>,
    pub unevaluable_boundary: Option<CaptureBoundaryObservation>,
    pub appearance_without_continuity: Option<CaptureBoundaryObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureRestorationObservation {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub from_record_index: u64,
    pub to_record_index: u64,
    pub restored_to_stage_id: String,
    pub first_divergence_boundary_id: String,
    pub pointer: String,
    pub pointer_truncated: bool,
    pub reason_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturePipelineFinding {
    pub boundary_id: String,
    pub from_record_index: u64,
    pub to_record_index: u64,
    pub rule_id: Option<String>,
    pub op: String,
    pub status: String,
    pub reason_code: String,
    pub pointer: String,
    pub pointer_truncated: bool,
    pub related_pointer: Option<String>,
    pub related_pointer_truncated: Option<bool>,
    pub before_type: Option<String>,
    pub after_type: Option<String>,
    pub before_length: Option<u64>,
    pub after_length: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturePipelineRecordDetail {
    pub boundary_id: String,
    pub classification: String,
    pub from_record_index: Option<u64>,
    pub to_record_index: Option<u64>,
    pub from_line_number: Option<u64>,
    pub to_line_number: Option<u64>,
    pub reason_code: Option<String>,
    pub payload_bytes_equal: Option<bool>,
    pub payload_byte_difference_count: Option<u64>,
    pub from_payload_hash: Option<String>,
    pub to_payload_hash: Option<String>,
    pub from_payload_bytes: Option<u64>,
    pub to_payload_bytes: Option<u64>,
    pub from_terminator: Option<String>,
    pub to_terminator: Option<String>,
    pub terminator_equal: Option<bool>,
    pub structural_equal: Option<bool>,
    pub structural_difference_count: Option<u64>,
    pub representation_only: Option<bool>,
    pub rule_evaluations: Option<u64>,
    pub findings_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureDiagnosisReport {
    pub report_contract: String,
    pub status: String,
    pub bundle_id: String,
    pub bundle_hash: String,
    pub pipeline_id: String,
    pub contract_version: String,
    pub stages: Vec<CaptureStageSummary>,
    pub stage_counts: Vec<CaptureStageCounts>,
    pub boundaries: Vec<CaptureBoundaryReport>,
    pub counts: CaptureDiagnosisCounts,
    pub earliest_observed_divergence: Option<CaptureBoundaryObservation>,
    pub first_observations: CaptureFirstObservations,
    pub restoration_observations: Vec<CaptureRestorationObservation>,
    pub restoration_observations_truncated: bool,
    pub findings: Vec<CapturePipelineFinding>,
    pub findings_truncated: bool,
    pub record_details: Vec<CapturePipelineRecordDetail>,
    pub record_details_truncated: bool,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturePipelineValidationReport {
    pub report_contract: String,
    pub status: String,
    pub bundle_id: String,
    pub bundle_hash: String,
    pub pipeline_id: String,
    pub contract_version: String,
    pub stages: Vec<CaptureStageSummary>,
    pub boundary_count: u64,
    pub link_declarations: u64,
    pub unique_link_keys: u64,
    pub unambiguous_links: u64,
    pub ambiguous_links: u64,
    pub explicit_duplication_groups: u64,
    pub duplicated_target_records: u64,
    pub rule_count: u64,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureValidationOutcome {
    TwoStage(Box<CaptureValidationReport>),
    MultiStage(Box<CapturePipelineValidationReport>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PipelineLink {
    key: String,
    from_record: u64,
    to_record: u64,
}

#[derive(Debug, Clone)]
struct PipelineBoundary {
    boundary_id: String,
    from_stage: String,
    to_stage: String,
    links: Vec<PipelineLink>,
    contract_version: String,
    rules: Vec<ContractRule>,
}

#[derive(Debug, Clone)]
struct ParsedPipeline {
    bundle_id: String,
    bundle_hash: String,
    pipeline_id: String,
    contract_version: String,
    stages: Vec<StageSpec>,
    boundaries: Vec<PipelineBoundary>,
}

struct StageData {
    source: ReplaySource,
    summary: CaptureStageSummary,
}

struct PreparedPipeline {
    parsed: ParsedPipeline,
    stages: Vec<StageData>,
}

fn parse_pipeline_link(value: &JsonValue, context: &str) -> Result<PipelineLink, CaptureError> {
    let object = expect_object(value, context)?;
    reject_unknown_fields(object, &["key", "from_record", "to_record"], context)?;
    let key = parse_link_key(
        require_field(object, "key", context)?,
        &format!("{context}.key"),
    )?;
    let from_record = expect_u64(object, "from_record", context)?;
    let to_record = expect_u64(object, "to_record", context)?;
    Ok(PipelineLink {
        key,
        from_record,
        to_record,
    })
}

fn parse_boundary(
    value: &JsonValue,
    index: usize,
    expected_from: &str,
    expected_to: &str,
    total_links: &mut usize,
) -> Result<PipelineBoundary, CaptureError> {
    let context = format!("boundaries[{index}]");
    let object = expect_object(value, &context)?;
    reject_unknown_fields(
        object,
        &["boundary_id", "from_stage", "to_stage", "links", "contract"],
        &context,
    )?;
    let boundary_id = expect_string(object, "boundary_id", &context)?.to_owned();
    if !is_ascii_id(&boundary_id) {
        return Err(CaptureError::invalid(format!(
            "boundary_id in {context} must be 1..=64 characters from [A-Za-z0-9._:-]"
        )));
    }
    let from_stage = expect_string(object, "from_stage", &context)?.to_owned();
    let to_stage = expect_string(object, "to_stage", &context)?.to_owned();
    if from_stage != expected_from || to_stage != expected_to {
        return Err(CaptureError::invalid(format!(
            "boundary {index} must connect {expected_from} to {expected_to} in declared stage order"
        )));
    }
    let links_value = require_field(object, "links", &context)?;
    let links_array = links_value
        .as_array()
        .ok_or_else(|| CaptureError::invalid(format!("{context}.links must be an array")))?;
    *total_links = total_links
        .checked_add(links_array.len())
        .ok_or_else(|| CaptureError::invalid("pipeline link count overflow"))?;
    if *total_links > MAX_PIPELINE_LINKS {
        return Err(CaptureError::invalid(format!(
            "pipeline link declarations exceed maximum of {MAX_PIPELINE_LINKS}"
        )));
    }

    let mut seen_pairs = BTreeSet::new();
    let mut seen_to = BTreeSet::new();
    let mut from_keys: BTreeMap<u64, String> = BTreeMap::new();
    let mut links = Vec::with_capacity(links_array.len());
    for (link_index, link_value) in links_array.iter().enumerate() {
        let link_context = format!("{context}.links[{link_index}]");
        let link = parse_pipeline_link(link_value, &link_context)?;
        if !seen_pairs.insert((link.from_record, link.to_record, link.key.clone())) {
            return Err(CaptureError::invalid(format!(
                "{link_context} duplicates an existing link declaration"
            )));
        }
        if !seen_to.insert(link.to_record) {
            return Err(CaptureError::invalid(format!(
                "{link_context} violates one-to-one target correspondence: many-to-one links are unsupported"
            )));
        }
        if let Some(existing) = from_keys.get(&link.from_record) {
            if existing != &link.key {
                return Err(CaptureError::invalid(format!(
                    "{link_context} conflicts with a different link key already declared for source record {}",
                    link.from_record
                )));
            }
        } else {
            from_keys.insert(link.from_record, link.key.clone());
        }
        links.push(link);
    }

    let (contract_version, rules) = parse_contract(require_field(object, "contract", &context)?)?;
    Ok(PipelineBoundary {
        boundary_id,
        from_stage,
        to_stage,
        links,
        contract_version,
        rules,
    })
}

fn parse_pipeline_bundle(bytes: &[u8]) -> Result<ParsedPipeline, CaptureError> {
    let root = parse_json_value(bytes)
        .map_err(|error| CaptureError::invalid(format!("invalid bundle JSON: {error}")))?;
    let object = expect_object(&root, "capture pipeline bundle")?;
    reject_unknown_fields(
        object,
        &[
            "bundle_contract",
            "bundle_id",
            "pipeline_id",
            "stages",
            "boundaries",
        ],
        "capture pipeline bundle",
    )?;
    let contract = expect_string(object, "bundle_contract", "capture pipeline bundle")?;
    if contract != CAPTURE_PIPELINE_BUNDLE_CONTRACT {
        return Err(CaptureError::invalid(format!(
            "unsupported bundle_contract; expected {CAPTURE_PIPELINE_BUNDLE_CONTRACT}"
        )));
    }
    let declared_bundle_id =
        expect_string(object, "bundle_id", "capture pipeline bundle")?.to_owned();
    let pipeline_id = expect_string(object, "pipeline_id", "capture pipeline bundle")?.to_owned();
    if !is_ascii_id(&pipeline_id) {
        return Err(CaptureError::invalid(
            "pipeline_id must be 1..=64 characters from [A-Za-z0-9._:-]",
        ));
    }

    let stages_value = require_field(object, "stages", "capture pipeline bundle")?;
    let stages_array = stages_value
        .as_array()
        .ok_or_else(|| CaptureError::invalid("stages must be an array"))?;
    if stages_array.len() < 3 || stages_array.len() > MAX_PIPELINE_STAGES {
        return Err(CaptureError::invalid(format!(
            "stages must contain between 3 and {MAX_PIPELINE_STAGES} pipeline stages"
        )));
    }
    let mut stages = Vec::with_capacity(stages_array.len());
    let mut stage_ids = BTreeSet::new();
    for (index, stage_value) in stages_array.iter().enumerate() {
        let stage = parse_stage(stage_value, &format!("stages[{index}]"))?;
        if !stage_ids.insert(stage.stage_id.clone()) {
            return Err(CaptureError::invalid(format!(
                "duplicate stage_id '{}'",
                stage.stage_id
            )));
        }
        stages.push(stage);
    }

    let boundaries_value = require_field(object, "boundaries", "capture pipeline bundle")?;
    let boundaries_array = boundaries_value
        .as_array()
        .ok_or_else(|| CaptureError::invalid("boundaries must be an array"))?;
    if boundaries_array.len() != stages.len() - 1 {
        return Err(CaptureError::invalid(format!(
            "strict linear pipelines require exactly {} boundaries for {} stages",
            stages.len() - 1,
            stages.len()
        )));
    }
    let mut total_links = 0usize;
    let mut boundary_ids = BTreeSet::new();
    let mut total_rules = 0usize;
    let mut boundaries = Vec::with_capacity(boundaries_array.len());
    for (index, boundary_value) in boundaries_array.iter().enumerate() {
        let boundary = parse_boundary(
            boundary_value,
            index,
            &stages[index].stage_id,
            &stages[index + 1].stage_id,
            &mut total_links,
        )?;
        if !boundary_ids.insert(boundary.boundary_id.clone()) {
            return Err(CaptureError::invalid(format!(
                "duplicate boundary_id '{}'",
                boundary.boundary_id
            )));
        }
        total_rules = total_rules
            .checked_add(boundary.rules.len())
            .ok_or_else(|| CaptureError::invalid("pipeline rule count overflow"))?;
        if total_rules > MAX_PIPELINE_RULES {
            return Err(CaptureError::invalid(format!(
                "total pipeline contract rules exceed maximum of {MAX_PIPELINE_RULES}"
            )));
        }
        boundaries.push(boundary);
    }
    let contract_version = boundaries
        .first()
        .map(|boundary| boundary.contract_version.clone())
        .ok_or_else(|| CaptureError::invalid("pipeline has no boundaries"))?;

    let mut body_map = root
        .as_object()
        .expect("validated pipeline bundle root object")
        .clone();
    body_map.remove("bundle_id");
    let canonical_body = canonicalize_json_value(&JsonValue::Object(body_map))
        .map_err(|error| CaptureError::invalid(format!("cannot canonicalize bundle: {error}")))?;
    if canonical_body.len() > 16 * 1024 * 1024 {
        return Err(CaptureError::invalid(format!(
            "canonical bundle body exceeds maximum size of {} bytes",
            16 * 1024 * 1024
        )));
    }
    let bundle_hash = capture_pipeline_bundle_hash(&canonical_body);
    let expected_bundle_id = capture_pipeline_bundle_id(&bundle_hash);
    if declared_bundle_id != expected_bundle_id {
        return Err(CaptureError::invalid(format!(
            "bundle_id mismatch; recomputed {expected_bundle_id}"
        )));
    }
    Ok(ParsedPipeline {
        bundle_id: declared_bundle_id,
        bundle_hash,
        pipeline_id,
        contract_version,
        stages,
        boundaries,
    })
}

fn check_pipeline_paths(bundle_path: &Path, stores: &[PathBuf]) -> Result<(), CaptureError> {
    for (index, store) in stores.iter().enumerate() {
        ensure_regular_store(store, &format!("stage {index}"))?;
    }
    let mut canonical = Vec::with_capacity(stores.len());
    let mut sidecars = Vec::with_capacity(stores.len());
    for store in stores {
        let path = std::fs::canonicalize(store).map_err(|error| {
            CaptureError::io(format!("cannot resolve stage store path: {error}"))
        })?;
        sidecars.push(store_sidecars(&path));
        canonical.push(path);
    }
    for left in 0..stores.len() {
        for right in (left + 1)..stores.len() {
            if canonical[left] == canonical[right] || equivalent_path(&stores[left], &stores[right])
            {
                return Err(CaptureError::conflict(format!(
                    "stage {left} and stage {right} store paths must resolve to distinct files"
                )));
            }
        }
    }
    for (index, store) in stores.iter().enumerate() {
        for (other, sidecars_for_other) in sidecars.iter().enumerate() {
            for sidecar in sidecars_for_other {
                if other != index && equivalent_path(store, sidecar) {
                    return Err(CaptureError::conflict(format!(
                        "stage {index} store path must not resolve to stage {other}'s SQLite sidecar"
                    )));
                }
                if equivalent_path(bundle_path, sidecar) {
                    return Err(CaptureError::conflict(
                        "bundle path must not resolve to a captured store's SQLite sidecar",
                    ));
                }
            }
        }
        if equivalent_path(bundle_path, store) {
            return Err(CaptureError::conflict(format!(
                "bundle path must not resolve to stage {index} store"
            )));
        }
    }
    Ok(())
}

fn prepare_pipeline_bytes(path: &Path, bytes: &[u8]) -> Result<PreparedPipeline, CaptureError> {
    let parsed = parse_pipeline_bundle(bytes)?;
    let stores: Vec<PathBuf> = parsed
        .stages
        .iter()
        .map(|stage| resolve_store_path(path, &stage.store_path))
        .collect();
    check_pipeline_paths(path, &stores)?;
    let mut stages = Vec::with_capacity(parsed.stages.len());
    for (stage, store) in parsed.stages.iter().zip(stores.iter()) {
        let (source, summary) = open_verified_stage(store, stage)?;
        stages.push(StageData { source, summary });
    }
    for (index, boundary) in parsed.boundaries.iter().enumerate() {
        let from_count = stages[index].summary.record_count;
        let to_count = stages[index + 1].summary.record_count;
        for link in &boundary.links {
            if link.from_record >= from_count {
                return Err(CaptureError::invalid(format!(
                    "boundary '{}' link references from_record {} outside verified record count {}",
                    boundary.boundary_id, link.from_record, from_count
                )));
            }
            if link.to_record >= to_count {
                return Err(CaptureError::invalid(format!(
                    "boundary '{}' link references to_record {} outside verified record count {}",
                    boundary.boundary_id, link.to_record, to_count
                )));
            }
        }
    }
    Ok(PreparedPipeline { parsed, stages })
}

fn prepare_pipeline(path: &Path) -> Result<PreparedPipeline, CaptureError> {
    let bytes = read_bundle_file(path)?;
    prepare_pipeline_bytes(path, &bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkStats {
    link_declarations: u64,
    unique_link_keys: u64,
    unambiguous_links: u64,
    ambiguous_links: u64,
    explicit_duplication_groups: u64,
    duplicated_target_records: u64,
}

fn link_stats(links: &[PipelineLink]) -> LinkStats {
    let mut key_sources: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
    let mut by_from: BTreeMap<u64, Vec<&PipelineLink>> = BTreeMap::new();
    for link in links {
        key_sources
            .entry(link.key.as_str())
            .or_default()
            .insert(link.from_record);
        by_from.entry(link.from_record).or_default().push(link);
    }
    let ambiguous_keys: BTreeSet<&str> = key_sources
        .iter()
        .filter(|(_, sources)| sources.len() > 1)
        .map(|(key, _)| *key)
        .collect();
    let ambiguous_links = links
        .iter()
        .filter(|link| ambiguous_keys.contains(link.key.as_str()))
        .count() as u64;
    let mut explicit_duplication_groups = 0u64;
    let mut duplicated_target_records = 0u64;
    for group in by_from.values() {
        if group.len() > 1 && !ambiguous_keys.contains(group[0].key.as_str()) {
            explicit_duplication_groups += 1;
            duplicated_target_records += (group.len() - 1) as u64;
        }
    }
    LinkStats {
        link_declarations: links.len() as u64,
        unique_link_keys: key_sources.len() as u64,
        unambiguous_links: links.len() as u64 - ambiguous_links,
        ambiguous_links,
        explicit_duplication_groups,
        duplicated_target_records,
    }
}

fn limitations() -> Vec<String> {
    PIPELINE_LIMITATIONS
        .iter()
        .map(|value| (*value).to_owned())
        .collect()
}

/// Strictly validate a v2 linear pipeline bundle already read once from `path`.
pub(crate) fn validate_pipeline_bundle_bytes(
    path: &Path,
    bytes: &[u8],
) -> Result<CapturePipelineValidationReport, CaptureError> {
    let prepared = prepare_pipeline_bytes(path, bytes)?;
    let mut total = LinkStats {
        link_declarations: 0,
        unique_link_keys: 0,
        unambiguous_links: 0,
        ambiguous_links: 0,
        explicit_duplication_groups: 0,
        duplicated_target_records: 0,
    };
    let mut rule_count = 0u64;
    for boundary in &prepared.parsed.boundaries {
        let stats = link_stats(&boundary.links);
        total.link_declarations += stats.link_declarations;
        total.unique_link_keys += stats.unique_link_keys;
        total.unambiguous_links += stats.unambiguous_links;
        total.ambiguous_links += stats.ambiguous_links;
        total.explicit_duplication_groups += stats.explicit_duplication_groups;
        total.duplicated_target_records += stats.duplicated_target_records;
        rule_count += boundary.rules.len() as u64;
    }
    let stages: Vec<CaptureStageSummary> = prepared
        .stages
        .into_iter()
        .map(|stage| stage.summary)
        .collect();
    Ok(CapturePipelineValidationReport {
        report_contract: CAPTURE_PIPELINE_VALIDATION_REPORT_CONTRACT.to_owned(),
        status: "valid".to_owned(),
        bundle_id: prepared.parsed.bundle_id,
        bundle_hash: prepared.parsed.bundle_hash,
        pipeline_id: prepared.parsed.pipeline_id,
        contract_version: prepared.parsed.contract_version,
        boundary_count: prepared.parsed.boundaries.len() as u64,
        stages,
        link_declarations: total.link_declarations,
        unique_link_keys: total.unique_link_keys,
        unambiguous_links: total.unambiguous_links,
        ambiguous_links: total.ambiguous_links,
        explicit_duplication_groups: total.explicit_duplication_groups,
        duplicated_target_records: total.duplicated_target_records,
        rule_count,
        limitations: limitations(),
    })
}

/// Strictly validate a v2 linear pipeline bundle and all referenced read-only stores.
pub fn validate_pipeline_bundle(
    path: &Path,
) -> Result<CapturePipelineValidationReport, CaptureError> {
    let bytes = read_bundle_file(path)?;
    validate_pipeline_bundle_bytes(path, &bytes)
}

#[derive(Debug, Clone)]
pub(crate) struct DetectionStageInfo {
    pub stage_id: String,
    pub store_path: PathBuf,
    pub ingestion_id: String,
    pub summary: CaptureStageSummary,
}

#[derive(Debug, Clone)]
pub(crate) struct DetectionLinkInfo {
    pub from_record: u64,
    pub to_record: u64,
    pub ambiguous: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct DetectionBoundaryInfo {
    pub boundary_id: String,
    pub from_stage_id: String,
    pub to_stage_id: String,
    pub links: Vec<DetectionLinkInfo>,
}

#[derive(Debug, Clone)]
pub(crate) struct DetectionPipelineInfo {
    pub bundle_id: String,
    pub bundle_hash: String,
    pub pipeline_id: String,
    pub stages: Vec<DetectionStageInfo>,
    pub boundaries: Vec<DetectionBoundaryInfo>,
}

pub(crate) fn inspect_pipeline_for_detection(
    path: &Path,
) -> Result<DetectionPipelineInfo, CaptureError> {
    let prepared = prepare_pipeline(path)?;
    let stages = prepared
        .parsed
        .stages
        .iter()
        .zip(prepared.stages.iter())
        .map(|(spec, data)| DetectionStageInfo {
            stage_id: spec.stage_id.clone(),
            store_path: resolve_store_path(path, &spec.store_path),
            ingestion_id: spec.ingestion_id.clone(),
            summary: data.summary.clone(),
        })
        .collect();
    let boundaries = prepared
        .parsed
        .boundaries
        .iter()
        .map(|boundary| {
            let mut key_sources: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
            for link in &boundary.links {
                key_sources
                    .entry(link.key.as_str())
                    .or_default()
                    .insert(link.from_record);
            }
            let ambiguous_keys: BTreeSet<&str> = key_sources
                .iter()
                .filter(|(_, sources)| sources.len() > 1)
                .map(|(key, _)| *key)
                .collect();
            let links = boundary
                .links
                .iter()
                .map(|link| DetectionLinkInfo {
                    from_record: link.from_record,
                    to_record: link.to_record,
                    ambiguous: ambiguous_keys.contains(link.key.as_str()),
                })
                .collect();
            DetectionBoundaryInfo {
                boundary_id: boundary.boundary_id.clone(),
                from_stage_id: boundary.from_stage.clone(),
                to_stage_id: boundary.to_stage.clone(),
                links,
            }
        })
        .collect();
    Ok(DetectionPipelineInfo {
        bundle_id: prepared.parsed.bundle_id,
        bundle_hash: prepared.parsed.bundle_hash,
        pipeline_id: prepared.parsed.pipeline_id,
        stages,
        boundaries,
    })
}

/// Auto-detect a v1 two-stage or v2 multi-stage bundle from a single read.
pub fn validate_capture_bundle_any(path: &Path) -> Result<CaptureValidationOutcome, CaptureError> {
    let bytes = read_bundle_file(path)?;
    let root = parse_json_value(&bytes)
        .map_err(|error| CaptureError::invalid(format!("invalid bundle JSON: {error}")))?;
    let object = expect_object(&root, "capture bundle")?;
    let contract = expect_string(object, "bundle_contract", "capture bundle")?;
    match contract {
        "aegis.capture.bundle/v1" => Ok(CaptureValidationOutcome::TwoStage(Box::new(
            crate::capture::validate_capture_bundle_bytes(path, &bytes)?,
        ))),
        CAPTURE_PIPELINE_BUNDLE_CONTRACT => Ok(CaptureValidationOutcome::MultiStage(Box::new(
            validate_pipeline_bundle_bytes(path, &bytes)?,
        ))),
        _ => Err(CaptureError::invalid(
            "unsupported bundle_contract in capture bundle",
        )),
    }
}

fn get_record(
    source: &ReplaySource,
    index: u64,
    label: &str,
) -> Result<ReplayRecord, CaptureError> {
    source
        .record_at(index)
        .map_err(CaptureError::Evidence)?
        .ok_or_else(|| CaptureError::ComparisonFailed {
            message: format!("verified {label} record {index} disappeared from snapshot"),
        })
}

fn push_finding(
    findings: &mut Vec<CapturePipelineFinding>,
    truncated: &mut bool,
    finding: CapturePipelineFinding,
) {
    if findings.len() >= MAX_PIPELINE_FINDINGS {
        *truncated = true;
    } else {
        findings.push(finding);
    }
}

fn push_detail(
    details: &mut Vec<CapturePipelineRecordDetail>,
    truncated: &mut bool,
    detail: CapturePipelineRecordDetail,
) {
    if details.len() >= MAX_PIPELINE_RECORD_DETAILS {
        *truncated = true;
    } else {
        details.push(detail);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_rule_finding(
    findings: &mut Vec<CapturePipelineFinding>,
    findings_truncated: &mut bool,
    boundary_contract: &mut CaptureContractStatusCounts,
    global_contract: &mut CaptureContractStatusCounts,
    boundary_id: &str,
    from_record: u64,
    to_record: u64,
    rule: &ContractRule,
    spec: &crate::capture::RuleSpec<'_>,
) {
    boundary_contract.increment(spec.status);
    global_contract.increment(spec.status);
    if !spec.detail {
        return;
    }
    let (primary, secondary) = rule.op.pointers();
    let (pointer, pointer_truncated) = bounded_pointer(primary);
    let (related_pointer, related_pointer_truncated) = match secondary {
        Some(pointer) => {
            let (bounded, truncated) = bounded_pointer(pointer);
            (Some(bounded), Some(truncated))
        }
        None => (None, None),
    };
    let (before_type, before_length) = summarize_value(spec.before);
    let (after_type, after_length) = summarize_value(spec.after);
    push_finding(
        findings,
        findings_truncated,
        CapturePipelineFinding {
            boundary_id: boundary_id.to_owned(),
            from_record_index: from_record,
            to_record_index: to_record,
            rule_id: Some(rule.id.clone()),
            op: rule.op.name().to_owned(),
            status: spec.status.to_owned(),
            reason_code: spec.reason.to_owned(),
            pointer,
            pointer_truncated,
            related_pointer,
            related_pointer_truncated,
            before_type,
            after_type,
            before_length,
            after_length,
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_undeclared_finding(
    findings: &mut Vec<CapturePipelineFinding>,
    findings_truncated: &mut bool,
    boundary_contract: &mut CaptureContractStatusCounts,
    global_contract: &mut CaptureContractStatusCounts,
    boundary_id: &str,
    from_record: u64,
    to_record: u64,
    pointer: &str,
    kind: &str,
    before: Option<(&str, Option<u64>)>,
    after: Option<(&str, Option<u64>)>,
) {
    boundary_contract.increment("undeclared_change");
    global_contract.increment("undeclared_change");
    let (pointer, pointer_truncated) = bounded_pointer(pointer);
    push_finding(
        findings,
        findings_truncated,
        CapturePipelineFinding {
            boundary_id: boundary_id.to_owned(),
            from_record_index: from_record,
            to_record_index: to_record,
            rule_id: None,
            op: "observed".to_owned(),
            status: "undeclared_change".to_owned(),
            reason_code: kind.to_owned(),
            pointer,
            pointer_truncated,
            related_pointer: None,
            related_pointer_truncated: None,
            before_type: before.map(|(kind, _)| kind.to_owned()),
            after_type: after.map(|(kind, _)| kind.to_owned()),
            before_length: before.and_then(|(_, length)| length),
            after_length: after.and_then(|(_, length)| length),
        },
    );
}

struct PairOutcome {
    classification: &'static str,
    byte_summary_payload_equal: bool,
    terminator_equal: bool,
    byte_diff_count: u64,
    structural_equal: Option<bool>,
    structural_diff_count: Option<u64>,
    representation_only: Option<bool>,
    rule_evaluations: Option<u64>,
    findings_count: u64,
    has_unknown: bool,
    has_unsupported: bool,
}

struct PairContext<'a> {
    boundary_id: &'a str,
    from_record: u64,
    to_record: u64,
    rules: &'a [ContractRule],
    coverage: &'a CoverageIndex,
    findings: &'a mut Vec<CapturePipelineFinding>,
    findings_truncated: &'a mut bool,
    boundary_contract: &'a mut CaptureContractStatusCounts,
    global_contract: &'a mut CaptureContractStatusCounts,
    byte_summary: &'a mut CaptureByteSummary,
}

fn evaluate_pair(
    context: PairContext<'_>,
    from_record: &ReplayRecord,
    to_record: &ReplayRecord,
) -> Result<PairOutcome, CaptureError> {
    let payload_equal = from_record.payload == to_record.payload;
    let terminator_equal = from_record.terminator == to_record.terminator;
    let byte_diff_count =
        crate::capture::payload_difference_count(&from_record.payload, &to_record.payload);
    context.byte_summary.linked_pairs_compared += 1;
    if payload_equal {
        context.byte_summary.payload_byte_identical_pairs += 1;
    } else {
        context.byte_summary.payload_byte_different_pairs += 1;
    }
    context.byte_summary.payload_byte_difference_count = context
        .byte_summary
        .payload_byte_difference_count
        .checked_add(byte_diff_count)
        .ok_or_else(|| CaptureError::ComparisonFailed {
            message: "payload byte difference count overflow".to_owned(),
        })?;
    if terminator_equal {
        context.byte_summary.terminator_identical_pairs += 1;
    } else {
        context.byte_summary.terminator_different_pairs += 1;
    }

    let a_json = parse_record_payload(from_record);
    let b_json = parse_record_payload(to_record);
    let (
        structural_equal,
        structural_diff_count,
        classification,
        findings_count,
        rule_evaluations,
        has_unknown,
        has_unsupported,
    ) = match (a_json, b_json) {
        (Ok(a_value), Ok(b_value)) => {
            let structural_equal = a_value == b_value;
            let mut pair_findings_count = 0u64;
            let mut violated = 0u64;
            let mut unknown = 0u64;
            let mut unsupported = 0u64;
            for rule in context.rules {
                let spec = evaluate_rule(rule, &a_value, &b_value);
                emit_rule_finding(
                    context.findings,
                    context.findings_truncated,
                    context.boundary_contract,
                    context.global_contract,
                    context.boundary_id,
                    context.from_record,
                    context.to_record,
                    rule,
                    &spec,
                );
                if spec.detail {
                    pair_findings_count += 1;
                }
                match spec.status {
                    "declared_but_violated" => violated += 1,
                    "unknown" => unknown += 1,
                    "unsupported" => unsupported += 1,
                    _ => {}
                }
            }
            let mut structural_diff_count = 0u64;
            let mut undeclared = 0u64;
            walk_differences(
                &a_value,
                &b_value,
                "",
                &mut |pointer, kind, before, after| {
                    structural_diff_count += 1;
                    if !context.coverage.covers(pointer) {
                        undeclared += 1;
                        emit_undeclared_finding(
                            context.findings,
                            context.findings_truncated,
                            context.boundary_contract,
                            context.global_contract,
                            context.boundary_id,
                            context.from_record,
                            context.to_record,
                            pointer,
                            kind,
                            before.map(|value| (value_type(value), value_length(value))),
                            after.map(|value| (value_type(value), value_length(value))),
                        );
                        pair_findings_count += 1;
                    }
                },
            );
            if structural_equal {
                context.byte_summary.structural_equal_pairs += 1;
            } else {
                context.byte_summary.structural_different_pairs += 1;
            }
            context.byte_summary.structural_difference_count = context
                .byte_summary
                .structural_difference_count
                .checked_add(structural_diff_count)
                .ok_or_else(|| CaptureError::ComparisonFailed {
                    message: "structural difference count overflow".to_owned(),
                })?;
            if structural_equal && (!payload_equal || !terminator_equal) {
                context.byte_summary.representation_only_pairs += 1;
            }
            let classification = if violated > 0 || undeclared > 0 {
                "matched_unexpected_change"
            } else if unknown > 0 {
                "matched_unknown"
            } else if unsupported > 0 {
                "unsupported"
            } else if !structural_equal {
                "matched_expected_change"
            } else if payload_equal && terminator_equal {
                "matched_unchanged"
            } else {
                "matched_representation_only"
            };
            (
                Some(structural_equal),
                Some(structural_diff_count),
                classification,
                pair_findings_count,
                Some(context.rules.len() as u64),
                unknown > 0,
                unsupported > 0,
            )
        }
        _ => {
            push_finding(
                context.findings,
                context.findings_truncated,
                CapturePipelineFinding {
                    boundary_id: context.boundary_id.to_owned(),
                    from_record_index: context.from_record,
                    to_record_index: context.to_record,
                    rule_id: None,
                    op: "parse".to_owned(),
                    status: "unsupported".to_owned(),
                    reason_code: "record_json_unsupported".to_owned(),
                    pointer: String::new(),
                    pointer_truncated: false,
                    related_pointer: None,
                    related_pointer_truncated: None,
                    before_type: None,
                    after_type: None,
                    before_length: None,
                    after_length: None,
                },
            );
            context.boundary_contract.increment("unsupported");
            context.global_contract.increment("unsupported");
            (None, None, "unsupported", 1, None, false, true)
        }
    };
    let representation_only =
        structural_equal.map(|equal| equal && (!payload_equal || !terminator_equal));
    Ok(PairOutcome {
        classification,
        byte_summary_payload_equal: payload_equal,
        terminator_equal,
        byte_diff_count,
        structural_equal,
        structural_diff_count,
        representation_only,
        rule_evaluations,
        findings_count,
        has_unknown,
        has_unsupported,
    })
}

fn increment_global_pair(counts: &mut CaptureDiagnosisCounts, classification: &str) {
    match classification {
        "matched_unchanged" => counts.pairs_unchanged += 1,
        "matched_representation_only" => counts.pairs_representation_only += 1,
        "matched_expected_change" => counts.pairs_expected_change += 1,
        "matched_unexpected_change" => counts.pairs_unexpected_change += 1,
        "matched_unknown" => counts.pairs_unknown += 1,
        "unsupported" => counts.pairs_unsupported += 1,
        "ambiguous" => counts.pairs_ambiguous += 1,
        _ => unreachable!("closed pair classification"),
    }
}

struct FirstCollector {
    expected: Option<(Key, CaptureBoundaryObservation)>,
    unexpected: Option<(Key, CaptureBoundaryObservation)>,
    disappearance: Option<(Key, CaptureBoundaryObservation)>,
    duplication: Option<(Key, CaptureBoundaryObservation)>,
    ambiguity: Option<(Key, CaptureBoundaryObservation)>,
    unsupported: Option<(Key, CaptureBoundaryObservation)>,
    unevaluable: Option<(Key, CaptureBoundaryObservation)>,
    appearance: Option<(Key, CaptureBoundaryObservation)>,
    earliest: Option<(Key, CaptureBoundaryObservation)>,
}

type Key = (usize, u64, u64, u8);

fn observation_key(
    boundary_index: usize,
    observation: &CaptureBoundaryObservation,
    rank: u8,
) -> Key {
    (
        boundary_index,
        observation.from_record_index.unwrap_or(u64::MAX),
        observation.to_record_index.unwrap_or(u64::MAX),
        rank,
    )
}

impl FirstCollector {
    fn default() -> Self {
        Self {
            expected: None,
            unexpected: None,
            disappearance: None,
            duplication: None,
            ambiguity: None,
            unsupported: None,
            unevaluable: None,
            appearance: None,
            earliest: None,
        }
    }

    fn finish(self) -> (CaptureFirstObservations, Option<CaptureBoundaryObservation>) {
        (
            CaptureFirstObservations {
                expected_transformation: self.expected.map(|(_, observation)| observation),
                unexpected_transformation: self.unexpected.map(|(_, observation)| observation),
                disappearance: self.disappearance.map(|(_, observation)| observation),
                duplication: self.duplication.map(|(_, observation)| observation),
                ambiguity: self.ambiguity.map(|(_, observation)| observation),
                unsupported_transformation: self.unsupported.map(|(_, observation)| observation),
                unevaluable_boundary: self.unevaluable.map(|(_, observation)| observation),
                appearance_without_continuity: self.appearance.map(|(_, observation)| observation),
            },
            self.earliest.map(|(_, observation)| observation),
        )
    }
}

fn observation_for(
    boundary_id: &str,
    from_stage_id: &str,
    to_stage_id: &str,
    from_record_index: Option<u64>,
    to_record_index: Option<u64>,
    classification: &str,
    reason_code: &str,
) -> CaptureBoundaryObservation {
    CaptureBoundaryObservation {
        boundary_id: boundary_id.to_owned(),
        from_stage_id: from_stage_id.to_owned(),
        to_stage_id: to_stage_id.to_owned(),
        from_record_index,
        to_record_index,
        classification: classification.to_owned(),
        reason_code: Some(reason_code.to_owned()),
    }
}

#[allow(clippy::too_many_arguments)]
fn pair_detail(
    boundary_id: &str,
    classification: &str,
    from_index: u64,
    to_index: u64,
    from_record: &ReplayRecord,
    to_record: &ReplayRecord,
    outcome: &PairOutcome,
    reason_code: Option<&str>,
) -> CapturePipelineRecordDetail {
    CapturePipelineRecordDetail {
        boundary_id: boundary_id.to_owned(),
        classification: classification.to_owned(),
        from_record_index: Some(from_index),
        to_record_index: Some(to_index),
        from_line_number: Some(from_record.line_number),
        to_line_number: Some(to_record.line_number),
        reason_code: reason_code.map(str::to_owned),
        payload_bytes_equal: Some(outcome.byte_summary_payload_equal),
        payload_byte_difference_count: Some(outcome.byte_diff_count),
        from_payload_hash: Some(payload_hash(&from_record.payload)),
        to_payload_hash: Some(payload_hash(&to_record.payload)),
        from_payload_bytes: Some(from_record.payload.len() as u64),
        to_payload_bytes: Some(to_record.payload.len() as u64),
        from_terminator: Some(from_record.terminator.as_str().to_owned()),
        to_terminator: Some(to_record.terminator.as_str().to_owned()),
        terminator_equal: Some(outcome.terminator_equal),
        structural_equal: outcome.structural_equal,
        structural_difference_count: outcome.structural_diff_count,
        representation_only: outcome.representation_only,
        rule_evaluations: outcome.rule_evaluations,
        findings_count: outcome.findings_count,
    }
}

fn ambiguous_detail(
    boundary_id: &str,
    from_index: u64,
    to_index: u64,
    from_record: &ReplayRecord,
    to_record: &ReplayRecord,
) -> CapturePipelineRecordDetail {
    CapturePipelineRecordDetail {
        boundary_id: boundary_id.to_owned(),
        classification: "ambiguous".to_owned(),
        from_record_index: Some(from_index),
        to_record_index: Some(to_index),
        from_line_number: Some(from_record.line_number),
        to_line_number: Some(to_record.line_number),
        reason_code: Some("duplicate_link_key".to_owned()),
        payload_bytes_equal: None,
        payload_byte_difference_count: None,
        from_payload_hash: Some(payload_hash(&from_record.payload)),
        to_payload_hash: Some(payload_hash(&to_record.payload)),
        from_payload_bytes: Some(from_record.payload.len() as u64),
        to_payload_bytes: Some(to_record.payload.len() as u64),
        from_terminator: Some(from_record.terminator.as_str().to_owned()),
        to_terminator: Some(to_record.terminator.as_str().to_owned()),
        terminator_equal: None,
        structural_equal: None,
        structural_difference_count: None,
        representation_only: None,
        rule_evaluations: None,
        findings_count: 0,
    }
}

fn unlinked_detail(
    boundary_id: &str,
    side: &str,
    index: u64,
    record: &ReplayRecord,
    reason_code: &str,
) -> CapturePipelineRecordDetail {
    CapturePipelineRecordDetail {
        boundary_id: boundary_id.to_owned(),
        classification: "unlinked".to_owned(),
        from_record_index: (side == "from").then_some(index),
        to_record_index: (side == "to").then_some(index),
        from_line_number: (side == "from").then_some(record.line_number),
        to_line_number: (side == "to").then_some(record.line_number),
        reason_code: Some(reason_code.to_owned()),
        payload_bytes_equal: None,
        payload_byte_difference_count: None,
        from_payload_hash: (side == "from").then(|| payload_hash(&record.payload)),
        to_payload_hash: (side == "to").then(|| payload_hash(&record.payload)),
        from_payload_bytes: (side == "from").then_some(record.payload.len() as u64),
        to_payload_bytes: (side == "to").then_some(record.payload.len() as u64),
        from_terminator: (side == "from").then(|| record.terminator.as_str().to_owned()),
        to_terminator: (side == "to").then(|| record.terminator.as_str().to_owned()),
        terminator_equal: None,
        structural_equal: None,
        structural_difference_count: None,
        representation_only: None,
        rule_evaluations: None,
        findings_count: 0,
    }
}

/// Build a deterministic multi-stage diagnosis report from a v2 linear bundle.
pub fn diagnose_capture_bundle(path: &Path) -> Result<CaptureDiagnosisReport, CaptureError> {
    let prepared = prepare_pipeline(path)?;
    let mut findings = Vec::new();
    let mut findings_truncated = false;
    let mut record_details = Vec::new();
    let mut record_details_truncated = false;
    let mut boundary_reports = Vec::with_capacity(prepared.parsed.boundaries.len());
    let mut counts = CaptureDiagnosisCounts {
        stage_count: prepared.stages.len() as u64,
        boundary_count: prepared.parsed.boundaries.len() as u64,
        ..CaptureDiagnosisCounts::default()
    };
    let mut global_contracts = CaptureContractStatusCounts::default();
    let mut first = FirstCollector::default();
    let mut edge_classes: Vec<BTreeMap<(u64, u64), String>> =
        vec![BTreeMap::new(); prepared.parsed.boundaries.len()];

    for (boundary_index, boundary) in prepared.parsed.boundaries.iter().enumerate() {
        let from_stage = &prepared.stages[boundary_index];
        let to_stage = &prepared.stages[boundary_index + 1];
        let stats = link_stats(&boundary.links);
        counts.link_declarations += stats.link_declarations;
        counts.unique_link_keys += stats.unique_link_keys;
        counts.unambiguous_links += stats.unambiguous_links;
        counts.ambiguous_links += stats.ambiguous_links;
        counts.explicit_duplication_groups += stats.explicit_duplication_groups;
        counts.duplicated_target_records += stats.duplicated_target_records;

        let mut boundary_counts = CaptureBoundaryCounts {
            link_declarations: stats.link_declarations,
            unique_link_keys: stats.unique_link_keys,
            unambiguous_links: stats.unambiguous_links,
            ambiguous_links: stats.ambiguous_links,
            explicit_duplication_groups: stats.explicit_duplication_groups,
            duplicated_target_records: stats.duplicated_target_records,
            from_statuses: CapturePipelineRecordStatusCounts::default(),
            to_statuses: CapturePipelineRecordStatusCounts::default(),
        };
        let mut boundary_byte_summary = CaptureByteSummary {
            empty_line_count_equal: from_stage.summary.empty_line_count
                == to_stage.summary.empty_line_count,
            ..CaptureByteSummary::default()
        };
        let mut boundary_contracts = CaptureContractStatusCounts::default();

        let mut key_sources: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
        let mut by_from: BTreeMap<u64, Vec<&PipelineLink>> = BTreeMap::new();
        for link in &boundary.links {
            key_sources
                .entry(link.key.as_str())
                .or_default()
                .insert(link.from_record);
            by_from.entry(link.from_record).or_default().push(link);
        }
        let ambiguous_keys: BTreeSet<&str> = key_sources
            .iter()
            .filter(|(_, sources)| sources.len() > 1)
            .map(|(key, _)| *key)
            .collect();
        let explicit_duplication_sources: BTreeSet<u64> = by_from
            .iter()
            .filter(|(_, group)| group.len() > 1 && !ambiguous_keys.contains(group[0].key.as_str()))
            .map(|(from, _)| *from)
            .collect();
        let mut links_sorted: Vec<&PipelineLink> = boundary.links.iter().collect();
        links_sorted.sort_by(|left, right| {
            (left.from_record, left.to_record, left.key.as_str()).cmp(&(
                right.from_record,
                right.to_record,
                right.key.as_str(),
            ))
        });

        let coverage = CoverageIndex::from_rules(&boundary.rules);
        let mut ambiguous_sources_seen = BTreeSet::new();
        let mut duplication_sources_seen = BTreeSet::new();
        for link in links_sorted {
            let from_record = get_record(&from_stage.source, link.from_record, "from")?;
            let to_record = get_record(&to_stage.source, link.to_record, "to")?;
            if ambiguous_keys.contains(link.key.as_str()) {
                increment_global_pair(&mut counts, "ambiguous");
                boundary_counts.to_statuses.increment("ambiguous");
                if ambiguous_sources_seen.insert(link.from_record) {
                    boundary_counts.from_statuses.increment("ambiguous");
                }
                let observation = observation_for(
                    &boundary.boundary_id,
                    &boundary.from_stage,
                    &boundary.to_stage,
                    Some(link.from_record),
                    Some(link.to_record),
                    "ambiguous_correspondence",
                    "duplicate_link_key",
                );
                let rank = 6u8;
                let key = observation_key(boundary_index, &observation, rank);
                if first
                    .ambiguity
                    .as_ref()
                    .is_none_or(|(current, _)| key < *current)
                {
                    first.ambiguity = Some((key, observation.clone()));
                }
                if first
                    .earliest
                    .as_ref()
                    .is_none_or(|(current, _)| key < *current)
                {
                    first.earliest = Some((key, observation));
                }
                push_detail(
                    &mut record_details,
                    &mut record_details_truncated,
                    ambiguous_detail(
                        &boundary.boundary_id,
                        link.from_record,
                        link.to_record,
                        &from_record,
                        &to_record,
                    ),
                );
                continue;
            }

            if explicit_duplication_sources.contains(&link.from_record)
                && duplication_sources_seen.insert(link.from_record)
            {
                boundary_counts
                    .from_statuses
                    .increment("explicit_duplication_source");
                let observation = observation_for(
                    &boundary.boundary_id,
                    &boundary.from_stage,
                    &boundary.to_stage,
                    Some(link.from_record),
                    None,
                    "explicit_duplication",
                    "explicit_one_to_many_duplication",
                );
                let rank = 7u8;
                let key = observation_key(boundary_index, &observation, rank);
                if first
                    .duplication
                    .as_ref()
                    .is_none_or(|(current, _)| key < *current)
                {
                    first.duplication = Some((key, observation));
                }
            }

            let outcome = evaluate_pair(
                PairContext {
                    boundary_id: &boundary.boundary_id,
                    from_record: link.from_record,
                    to_record: link.to_record,
                    rules: &boundary.rules,
                    coverage: &coverage,
                    findings: &mut findings,
                    findings_truncated: &mut findings_truncated,
                    boundary_contract: &mut boundary_contracts,
                    global_contract: &mut global_contracts,
                    byte_summary: &mut boundary_byte_summary,
                },
                &from_record,
                &to_record,
            )?;
            let classification = outcome.classification;
            boundary_counts.to_statuses.increment(classification);
            if !explicit_duplication_sources.contains(&link.from_record) {
                boundary_counts.from_statuses.increment(classification);
            }
            increment_global_pair(&mut counts, classification);
            let observed_difference = !outcome.byte_summary_payload_equal
                || !outcome.terminator_equal
                || outcome.structural_equal == Some(false);
            edge_classes[boundary_index].insert(
                (link.from_record, link.to_record),
                if observed_difference {
                    classification.to_owned()
                } else {
                    "matched_unchanged".to_owned()
                },
            );
            let mut candidate_observations: Vec<(&'static str, u8, &'static str)> = Vec::new();
            if observed_difference {
                if classification == "matched_expected_change" {
                    candidate_observations.push(("expected_transformation", 0, "declared_change"));
                }
                if classification == "matched_unexpected_change" {
                    candidate_observations.push((
                        "unexpected_transformation",
                        1,
                        "unexpected_or_violated_change",
                    ));
                }
                if outcome.has_unknown {
                    candidate_observations.push((
                        "evidence_insufficient",
                        2,
                        "indeterminate_contract_applicability",
                    ));
                }
                if outcome.has_unsupported {
                    candidate_observations.push((
                        "unsupported_transformation",
                        3,
                        "unsupported_comparison",
                    ));
                }
            }
            for (obs_class, rank, reason) in candidate_observations {
                let observation = observation_for(
                    &boundary.boundary_id,
                    &boundary.from_stage,
                    &boundary.to_stage,
                    Some(link.from_record),
                    Some(link.to_record),
                    obs_class,
                    reason,
                );
                let key = observation_key(boundary_index, &observation, rank);
                let slot = match obs_class {
                    "expected_transformation" => &mut first.expected,
                    "unexpected_transformation" => &mut first.unexpected,
                    "evidence_insufficient" => &mut first.unevaluable,
                    "unsupported_transformation" => &mut first.unsupported,
                    _ => unreachable!("closed candidate vocabulary"),
                };
                if slot.as_ref().is_none_or(|(current, _)| key < *current) {
                    *slot = Some((key, observation.clone()));
                }
                if matches!(
                    obs_class,
                    "unexpected_transformation"
                        | "evidence_insufficient"
                        | "unsupported_transformation"
                ) && first
                    .earliest
                    .as_ref()
                    .is_none_or(|(current, _)| key < *current)
                {
                    first.earliest = Some((key, observation));
                }
            }
            let detail_reason = match classification {
                "matched_unexpected_change" => Some("unexpected_or_violated_change"),
                "matched_unknown" => Some("indeterminate_contract_applicability"),
                "unsupported" => Some("unsupported_comparison"),
                "matched_representation_only" => Some("representation_only_change"),
                "matched_expected_change" => Some("declared_change"),
                _ => None,
            };
            push_detail(
                &mut record_details,
                &mut record_details_truncated,
                pair_detail(
                    &boundary.boundary_id,
                    classification,
                    link.from_record,
                    link.to_record,
                    &from_record,
                    &to_record,
                    &outcome,
                    detail_reason,
                ),
            );
        }

        let referenced_from: BTreeSet<u64> =
            boundary.links.iter().map(|link| link.from_record).collect();
        let referenced_to: BTreeSet<u64> =
            boundary.links.iter().map(|link| link.to_record).collect();
        for index in 0..from_stage.summary.record_count {
            if referenced_from.contains(&index) {
                continue;
            }
            boundary_counts.from_statuses.increment("unlinked");
            counts.disappearance_observations += 1;
            let observation = observation_for(
                &boundary.boundary_id,
                &boundary.from_stage,
                &boundary.to_stage,
                Some(index),
                None,
                "disappearance",
                "no_explicit_outgoing_link",
            );
            let key = observation_key(boundary_index, &observation, 4);
            if first
                .disappearance
                .as_ref()
                .is_none_or(|(current, _)| key < *current)
            {
                first.disappearance = Some((key, observation.clone()));
            }
            if first
                .earliest
                .as_ref()
                .is_none_or(|(current, _)| key < *current)
            {
                first.earliest = Some((key, observation));
            }
            let record = get_record(&from_stage.source, index, "from")?;
            push_detail(
                &mut record_details,
                &mut record_details_truncated,
                unlinked_detail(
                    &boundary.boundary_id,
                    "from",
                    index,
                    &record,
                    "no_explicit_outgoing_link",
                ),
            );
        }
        for index in 0..to_stage.summary.record_count {
            if referenced_to.contains(&index) {
                continue;
            }
            boundary_counts.to_statuses.increment("unlinked");
            counts.appearance_without_continuity_observations += 1;
            let observation = observation_for(
                &boundary.boundary_id,
                &boundary.from_stage,
                &boundary.to_stage,
                None,
                Some(index),
                "appearance_without_continuity",
                "no_explicit_incoming_link",
            );
            let key = observation_key(boundary_index, &observation, 5);
            if first
                .appearance
                .as_ref()
                .is_none_or(|(current, _)| key < *current)
            {
                first.appearance = Some((key, observation));
            }
            let record = get_record(&to_stage.source, index, "to")?;
            push_detail(
                &mut record_details,
                &mut record_details_truncated,
                unlinked_detail(
                    &boundary.boundary_id,
                    "to",
                    index,
                    &record,
                    "no_explicit_incoming_link",
                ),
            );
        }

        boundary_reports.push(CaptureBoundaryReport {
            boundary_id: boundary.boundary_id.clone(),
            from_stage_id: boundary.from_stage.clone(),
            to_stage_id: boundary.to_stage.clone(),
            contract_version: boundary.contract_version.clone(),
            counts: boundary_counts,
            byte_comparison: boundary_byte_summary,
            contract_statuses: boundary_contracts,
        });
    }

    let mut stage_counts = Vec::with_capacity(prepared.stages.len());
    for index in 0..prepared.stages.len() {
        let incoming = if index == 0 {
            None
        } else {
            Some(boundary_reports[index - 1].counts.to_statuses.clone())
        };
        let outgoing = if index + 1 == prepared.stages.len() {
            None
        } else {
            Some(boundary_reports[index].counts.from_statuses.clone())
        };
        stage_counts.push(CaptureStageCounts {
            stage_id: prepared.stages[index].summary.stage_id.clone(),
            record_count: prepared.stages[index].summary.record_count,
            empty_line_count: prepared.stages[index].summary.empty_line_count,
            incoming_statuses: incoming,
            outgoing_statuses: outgoing,
        });
    }

    // Restoration observations over explicit unambiguous chains. Ambiguous links
    // and unlinked appearance nodes never establish continuity across a gap.
    let mut restorations = Vec::new();
    let mut restorations_truncated = false;
    let mut adjacency: Vec<BTreeMap<u64, Vec<u64>>> =
        vec![BTreeMap::new(); prepared.parsed.boundaries.len()];
    let mut incoming_nodes: BTreeSet<(usize, u64)> = BTreeSet::new();
    for boundary_index in 0..edge_classes.len() {
        for &(from_record, to_record) in edge_classes[boundary_index].keys() {
            adjacency[boundary_index]
                .entry(from_record)
                .or_default()
                .push(to_record);
            incoming_nodes.insert((boundary_index + 1, to_record));
        }
        for targets in adjacency[boundary_index].values_mut() {
            targets.sort_unstable();
            targets.dedup();
        }
    }
    let mut seen_restorations: BTreeSet<(String, u64, u64, String)> = BTreeSet::new();
    let mut visits = 0u64;

    fn decode_generated_pointer(pointer: &str) -> Option<Vec<String>> {
        if pointer.is_empty() {
            return Some(Vec::new());
        }
        if !pointer.starts_with('/') {
            return None;
        }
        let mut tokens = Vec::new();
        for raw in pointer[1..].split('/') {
            let mut token = String::new();
            let mut chars = raw.chars();
            while let Some(character) = chars.next() {
                if character == '~' {
                    match chars.next() {
                        Some('0') => token.push('~'),
                        Some('1') => token.push('/'),
                        _ => return None,
                    }
                } else {
                    token.push(character);
                }
            }
            tokens.push(token);
        }
        Some(tokens)
    }

    #[allow(clippy::too_many_arguments)]
    fn dfs_restoration(
        prepared: &PreparedPipeline,
        adjacency: &[BTreeMap<u64, Vec<u64>>],
        edge_classes: &[BTreeMap<(u64, u64), String>],
        node: (usize, u64),
        path: &mut Vec<(usize, u64)>,
        parsed_values: &mut Vec<Option<JsonValue>>,
        first_divergence: Option<usize>,
        restorations: &mut Vec<CaptureRestorationObservation>,
        seen_restorations: &mut BTreeSet<(String, u64, u64, String)>,
        restorations_truncated: &mut bool,
        visits: &mut u64,
    ) -> Result<(), CaptureError> {
        if *restorations_truncated || node.0 + 1 >= prepared.stages.len() {
            return Ok(());
        }
        let Some(targets) = adjacency[node.0].get(&node.1) else {
            return Ok(());
        };
        for &to_record in targets {
            if *restorations_truncated {
                return Ok(());
            }
            *visits += 1;
            if *visits > MAX_RESTORATION_VISITS {
                *restorations_truncated = true;
                return Ok(());
            }
            let classification = edge_classes[node.0]
                .get(&(node.1, to_record))
                .map(String::as_str)
                .unwrap_or("matched_unchanged");
            let current_node = (node.0 + 1, to_record);
            let current_record = get_record(
                &prepared.stages[current_node.0].source,
                current_node.1,
                "stage node",
            )?;
            let current_parsed = parse_record_payload(&current_record).ok();
            path.push(current_node);
            parsed_values.push(current_parsed);
            if let Some(first_divergence_index) = first_divergence {
                let previous_index = path.len() - 2;
                let current_index = path.len() - 1;
                let boundary = &prepared.parsed.boundaries[node.0];
                if path.len() >= 3
                    && let (Some(previous_value), Some(current_value)) = (
                        parsed_values[previous_index].as_ref(),
                        parsed_values[current_index].as_ref(),
                    )
                {
                    walk_differences(
                        previous_value,
                        current_value,
                        "",
                        &mut |pointer, _kind, _before, _after| {
                            if *restorations_truncated {
                                return;
                            }
                            let dedup_key = (
                                boundary.boundary_id.clone(),
                                path[previous_index].1,
                                path[current_index].1,
                                pointer.to_owned(),
                            );
                            if seen_restorations.contains(&dedup_key) {
                                return;
                            }
                            let Some(tokens) = decode_generated_pointer(pointer) else {
                                return;
                            };
                            let current_lookup = lookup_at(current_value, &tokens);
                            let mut restored_to = None;
                            for earlier_index in (0..path.len() - 2).rev() {
                                let Some(earlier_value) = parsed_values[earlier_index].as_ref()
                                else {
                                    continue;
                                };
                                let earlier_lookup = lookup_at(earlier_value, &tokens);
                                let equal = match (&current_lookup, &earlier_lookup) {
                                    (Lookup::Found(a), Lookup::Found(b)) => a == b,
                                    (Lookup::Absent, Lookup::Absent) => true,
                                    _ => false,
                                };
                                if equal {
                                    restored_to = Some(path[earlier_index]);
                                    break;
                                }
                            }
                            let Some(restored_to) = restored_to else {
                                return;
                            };
                            if restorations.len() >= MAX_PIPELINE_RESTORATIONS {
                                *restorations_truncated = true;
                                return;
                            }
                            seen_restorations.insert(dedup_key);
                            let (bounded, truncated) = bounded_pointer(pointer);
                            restorations.push(CaptureRestorationObservation {
                                boundary_id: boundary.boundary_id.clone(),
                                from_stage_id: prepared.stages[path[previous_index].0]
                                    .summary
                                    .stage_id
                                    .clone(),
                                to_stage_id: prepared.stages[path[current_index].0]
                                    .summary
                                    .stage_id
                                    .clone(),
                                from_record_index: path[previous_index].1,
                                to_record_index: path[current_index].1,
                                restored_to_stage_id: prepared.stages[restored_to.0]
                                    .summary
                                    .stage_id
                                    .clone(),
                                first_divergence_boundary_id: prepared.parsed.boundaries
                                    [first_divergence_index]
                                    .boundary_id
                                    .clone(),
                                pointer: bounded,
                                pointer_truncated: truncated,
                                reason_code: "value_matches_earlier_capture".to_owned(),
                            });
                        },
                    );
                }
            }
            if *restorations_truncated {
                path.pop();
                parsed_values.pop();
                return Ok(());
            }
            let next_first = first_divergence.or_else(|| {
                matches!(
                    classification,
                    "matched_unexpected_change" | "matched_unknown" | "unsupported"
                )
                .then_some(node.0)
            });
            dfs_restoration(
                prepared,
                adjacency,
                edge_classes,
                current_node,
                path,
                parsed_values,
                next_first,
                restorations,
                seen_restorations,
                restorations_truncated,
                visits,
            )?;
            path.pop();
            parsed_values.pop();
        }
        Ok(())
    }

    for stage_index in 0..prepared.stages.len() {
        if restorations_truncated {
            break;
        }
        for record_index in 0..prepared.stages[stage_index].summary.record_count {
            if restorations_truncated {
                break;
            }
            if stage_index > 0 && incoming_nodes.contains(&(stage_index, record_index)) {
                continue;
            }
            let record = get_record(
                &prepared.stages[stage_index].source,
                record_index,
                "root stage node",
            )?;
            let mut path = vec![(stage_index, record_index)];
            let mut parsed_values = vec![parse_record_payload(&record).ok()];
            dfs_restoration(
                &prepared,
                &adjacency,
                &edge_classes,
                (stage_index, record_index),
                &mut path,
                &mut parsed_values,
                None,
                &mut restorations,
                &mut seen_restorations,
                &mut restorations_truncated,
                &mut visits,
            )?;
        }
    }

    counts.restoration_observations = restorations.len() as u64;
    counts.contract_statuses = global_contracts;
    let (first_observations, earliest_observed_divergence) = first.finish();

    let stages: Vec<CaptureStageSummary> = prepared
        .stages
        .into_iter()
        .map(|stage| stage.summary)
        .collect();
    let report = CaptureDiagnosisReport {
        report_contract: CAPTURE_DIAGNOSIS_REPORT_CONTRACT.to_owned(),
        status: "diagnosed".to_owned(),
        bundle_id: prepared.parsed.bundle_id,
        bundle_hash: prepared.parsed.bundle_hash,
        pipeline_id: prepared.parsed.pipeline_id,
        contract_version: prepared.parsed.contract_version,
        stages,
        stage_counts,
        boundaries: boundary_reports,
        counts,
        earliest_observed_divergence,
        first_observations,
        restoration_observations: restorations,
        restoration_observations_truncated: restorations_truncated,
        findings,
        findings_truncated,
        record_details,
        record_details_truncated,
        limitations: limitations(),
    };
    let rendered = serde_json::to_vec(&report).map_err(|error| CaptureError::ComparisonFailed {
        message: format!("cannot render diagnosis report: {error}"),
    })?;
    if rendered.len() > MAX_PIPELINE_REPORT_BYTES {
        return Err(CaptureError::ComparisonFailed {
            message: format!(
                "rendered diagnosis report exceeds maximum size of {MAX_PIPELINE_REPORT_BYTES} bytes"
            ),
        });
    }
    Ok(report)
}
