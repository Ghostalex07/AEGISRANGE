# Phase 6.0 — Architecture Options

**Status:** Proposed design research only (2026-12-17). Names such as `aegis.pipeline.capture.v1`, proposed CLI verbs and exit codes are design candidates, not implemented contracts. No Phase 5 contract or schema is changed here. All repository references point to the inspected Phase 5.7 source tree.

## 1. Shared constraints and reusable Phase 5 boundary

Any viable option must respect the existing implementation:

- **Synchronous local Rust monolith, SQLite `aegis.store/v1`, no unsafe code, minimal dependencies.** Evidence is stored in existing tables (`schema_meta`, `ingestions`, `checkpoints`, `records`, `empty_lines`, `source_identities`, `legacy_source_ingestions`) with raw bytes, framing and hashes ([`src/store.rs`](../../../src/store.rs); [schema description](../../phase3/persistence-schema.md)). Do not add a migration for metadata unless a concrete need survives the alternatives.
- **Read-only evidence access is already hardened.** `ReplaySource::open` and Phase 4 verification check schema/orphans/metadata/checkpoints/source identity read-only; `verify_experiment`/`compare_experiment` rely on that gate. Verification levels and legacy behavior must stay explicit ([`src/replay.rs`](../../../src/replay.rs), [`src/reconstruct.rs`](../../../src/reconstruct.rs), [`src/experiment_verify.rs`](../../../src/experiment_verify.rs)).
- **Exact bytes and strict JSON are already modeled.** Input frames preserve record payload, LF/CRLF/NONE/empty-line framing and source provenance (`src/transform.rs`, `src/jsonl.rs`); canonical JSON and strict depth/duplicate/size limits are established (`src/experiment_contract.rs`, `src/validation.rs`).
- **AEGIS can create controlled derived captures deterministically.** `aegis.experiment/v0.2` and its nine operations can synthesize a stage output from a base capture with a verifiable manifest ([Phase 5 contract](../../phase5/experiment-contract.md)). External captures can also be ingested as ordinary evidence with the existing `aegis ingest --store`.
- **Existing compare is a one-pipeline observation, not cross-capture diagnosis.** `experiment compare` has an in-process trace of the transforms AEGIS itself executed; it cannot know what a real Fluent Bit/Vector/Wazuh stage did between two independent captures ([`src/experiment_compare.rs`](../../../src/experiment_compare.rs); [comparison model](../../phase5/comparison-model.md)).
- **Trust limits remain.** Unkeyed BLAKE3 is consistency/integrity, not authenticity; parent directories and TOCTOU are operator-trusted; temporary files can leave plaintext residue; shared reexecution is not independent detection validation ([ADR-0023](../../decisions/0023-experiment-provenance-verification-and-comparison.md)).

## 2. Common semantic model (for all options)

### 2.1 Captures and stages

A **stage capture** is an immutable JSONL snapshot at a declared pipeline boundary (for example `raw-source`, `collector-output`, `normalized-output`). A capture is stored as an existing AEGIS ingestion; a **capture descriptor** names its stage, implementation/version metadata if supplied, and binding to the verified ingestion. Multiple captures may live in separate existing stores or separate ingestions in one store; either way `ReplaySource` already verifies one ingestion at a time.

A **capture bundle** is a new bounded canonical sidecar manifest declaring the stages, their order/edges, the capture descriptors and the correspondence data. It is not an evidence store and contains no raw payloads. It is itself content-hashed.

A capture is only a *snapshot*: transitions that happen between unobserved stages, or events dropped before the first capture, are outside its visibility. Validation must record this scope.

### 2.2 Correspondence

Content equality, canonical value hashes and file position are not reliable identity across independent pipeline stages:

- Dropped/duplicated/reordered records break positional matching.
- Two distinct source events can have identical payloads.
- Content-derived IDs change when content changes; malicious or accidental token collisions must not silently merge events.

Therefore every stage record participating in record-level diagnosis must have an explicit **capture link key** supplied by the capture harness or a pipeline that propagates an opaque token. The bundle declares:

- a bounded key per captured record index (with limits on key length/count and strict duplicate/collision handling);
- a declared **capture protocol**: for example `explicit_opaque_token`, `harness_issued_pairing`, or a deliberately limited `declared_linear_harness` mode. The first implementation candidate should support only explicit opaque tokens/links; order-only coupling, if ever allowed, must refuse record alignment when insert/drop/reorder is possible and must label aggregate-only observations as such;
- scope and limitations of the protocol. Keys are *claims of correspondence under that protocol*, not proof of source authenticity. A key present twice in one stage is a duplicate observation; a baseline key absent in a later stage is a missing/removed observation; a later key with no baseline is unlinked (`no_baseline_link`) rather than automatically called a new event. If any collision, malformed key, missing link table or unparseable payload prevents confident pairing, that record becomes `ambiguous`/`unlinked`; no content-based fallback is permitted.

### 2.3 Declared semantic expectations

A **pipeline contract** is a separate bounded, versioned, closed-vocabulary declaration associated with a stage edge. It states what the capture harness expects between captures. It is not executable script and AEGIS never uses it to transform telemetry.

Candidate closed predicates (not an approved schema) are: preserve field/value; permit field rename with preserved value; permit field removal; permit addition of a declared literal/default; permit type conversion under a declared exact relation; permit timestamp normalization preserving a declared instant relation/precision policy; permit bounded string truncation with declared prefix rule; and expected/declared record drop/duplication/reordering policies. Each rule carries an ID, source/target stage edge and JSON Pointer target where applicable. Anything not covered is `undeclared_change`; relations outside the vocabulary are `unsupported`/`unknown`. A contract may declare an intentionally lossy operation (for example drop a secret field) as expected; that is different from inferring loss from bytes.

**Classification vocabulary:** `unchanged`, `declared_expected`, `undeclared_change`, `representation_only`, `ambiguous`, `unsupported`/`unknown`. Labels such as "accidental", "incorrect", "malicious" or "leaked" are interpretations outside the evidence and must not be emitted as facts.

### 2.4 Comparison and attribution

For each linked record and field, compare strict JSON values under the declared canonicalization policy; report framing differences separately. For every observed difference report the **first captured boundary** where it is observable, any later reversion/return to baseline, and contract status. For AEGIS-generated transformations only, existing Phase 5 trace may additionally attribute the responsible AEGIS step; for external captured stages, report **stage-boundary localization**, never a named unseen transform or proven causality.

Comparison is a read-only operation over verified captures and declarations. It yields an ephemeral canonical report (and optional caller-chosen publication in a later design); it does not write evidence, contracts or reports into SQLite.

### 2.5 Detection outcomes (later, optional layer)

If extended to Direction B, AEGIS consumes a bounded **detection outcome manifest** produced by a pinned external integration: rule bundle/backend versions/config hashes, input evidence binding, observed per-rule outcomes or alerts, and explicit unknown/error status. AEGIS can validate binding, compare baseline versus after outcomes and juxtapose the concomitant stage diff. It cannot turn this into detection correctness, a false-negative claim without ground truth, or proof of backend execution unless the backend execution is part of a trusted/reproducible workflow. See [detection-impact-analysis.md](detection-impact-analysis.md).

## 3. Option A — Sidecar capture bundles over unchanged Phase 5 evidence (recommended)

### Components and data flow

```text
pipeline boundary S0 ──capture──► existing ingest/store A (aegis.store/v1)
pipeline boundary S1 ──capture──► existing ingest/store B (aegis.store/v1)
pipeline boundary S2 ──capture──► existing ingest/store C (aegis.store/v1)
          + capture descriptor / opaque link keys / declared stage contract
                             │
                             ▼
       bounded canonical capture bundle (read-only sidecar manifest)
                             │
          operator invokes proposed pipeline compare (read-only)
                             │
      verify each ingestion via Phase 4/5 read-only evidence gate
                             │
      strict parse bundle/contracts, validate links, align records
                             │
      streaming semantic/framing/field comparison vs closed contract
                             │
      deterministic report: evidence IDs/hashes, observations, statuses,
      first observed boundary, limitations, unknowns
```

No new storage tables, no collector plugin and no live daemon. The bundle and contract are external files in the same family as Phase 4/5 manifests; their size/format/version are strictly bounded and parsed without `unsafe`.

### Key properties

- **Evidence model:** existing AEGIS raw evidence (exact bytes/framing/checkpoint/source identity) plus sidecar capture bundle and contract bindings; derived stage captures are still ordinary evidence, never overwriting originals.
- **Identity:** explicit opaque link keys only; collisions/duplicates/missing links handled as uncertainty. Never content or position guessing after possible mutation.
- **Provenance:** declared capture edges/tokens and verified ingestion hashes; stage metadata is claimed context, not authenticated fact. Unkeyed hashes remain consistency/integrity.
- **Transformation contracts:** closed declarative vocabulary, no evaluation/script engine; unsupported changes are reported as such.
- **Storage:** unchanged `aegis.store/v1`; one or more existing stores/ingestions; sidecar manifests outside DB. Avoids schema/migration and duplicate raw payloads beyond the existing captures.
- **Replay:** read-only `ReplaySource` verifies each capture; no re-execution of external pipeline is claimed. Controlled AEGIS-generated captures may also use existing experiment manifests/reexecution as an additional exact-byte binding.
- **Verification:** rerun the report from verified captures/bundle instead of trusting a saved report; strict binding prevents using a bundle with the wrong store/ingestion/evidence hashes.
- **Comparison:** streaming record/field diff reusing canonical JSON and JSON Pointer concepts; bounded detail vectors; multiple passes over captures if needed with explicit limits; report is reproducible/canonical.
- **Detection integration:** optional later sidecar detection result binding; not part of the core first slice.
- **CLI surface (proposed only):** read-only `aegis pipeline compare ...` (and possibly `inspect`); exact arguments/exit codes require a separate accepted contract/ADR. Existing 0, 2–31 codes are not renumbered; new failures would be additive if approved.
- **Resources:** bounded bundle/contract/field counts/detail caps; O(records across captures + links + contract rules) metadata, one record at a time; streaming field/byte reads where possible. Phase 5 caps/limits patterns apply; benchmark validation is required before claiming scaling.
- **Security/failure handling:** path alias/symlink/regular-file checks like Phase 5 read-only commands; no execution of captured data or contract expressions; malformed/oversized/inconsistent bundle fails closed with no partial confident report; missing/inconsistent link data yields `ambiguous` or verified failure, never silent fallback; legacy captures preserve their existing verification level and are never upgraded.
- **Compatibility:** maximal. Reuses `aegis.store/v1`, read-only source/replay/verify checks, framing and canonical JSON libraries, Phase 5 experiment capture synthesis. New sidecar contracts are additive/versioned; no existing manifest/golden vector/hash domain changes.

### Advantages / limitations

**Advantages:** smallest safe hypothesis, no schema migration, no runtime collector dependency, laptop-local, independently verifiable, fits existing threat model and audit style.

**Limitations:** requires operators to capture stage snapshots and supply explicit linker metadata/contracts; cannot observe live/intermediate changes; duplicate payload data across stage captures consumes disk; sidecar files must be managed by callers; legacy stores only offer their existing limited verification; capturing malformed/non-JSON output requires a future raw-capture contract beyond existing strict ingestion assumptions.

## 4. Option B — Storage-native multi-stage evidence graph (deferred; not first slice)

### Components and data flow

Add a schema/version migration and new tables/records linking captures, stages, contracts and links inside a single SQLite database (for example stage captures, correspondence keys, expectation suites and result rows); optionally extend ingestion to accept capture metadata alongside evidence. New commands query and verify the graph transactionally.

### Key properties

- **Advantages:** one transactional database, queryable history/catalog of stage comparisons, easier cross-stage retention/GC, integrated index for many captures and contracts; could share transactions with checkpoints.
- **Disadvantages:** requires a SQLite schema contract change/migration (against the explicit "don't migrate for metadata" constraint), new integrity/orphan/verification machinery (all five orphan checks and schema validation patterns would need expansion), couples capture metadata to store lifecycle and migration legacy paths, and increases risk of two sources of truth with external evidence files. Durable result tables would require retention/privacy policy for potentially sensitive diffs. Doesn't solve correspondence or semantic contracts by itself.
- **Compatibility:** significant schema/migration/audit work; existing store v1 queries and golden vectors would need careful preservation/versioning.

**Disposition:** not justified until Option A has validated user demand for queryable multi-run history and a concrete operational need (for example hundreds of captures with retention). If later needed, a separate ADR must define an additive schema version and migration, not a silent extension of `aegis.store/v1`.

## 5. Option C — Live capture adapter daemon / collector plugin ecosystem (rejected for now)

### Components and data flow

Deploy a long-running local service or plugins for Fluent Bit/Vector/OpenTelemetry Collector/Wazuh that intercept events at configured boundaries, attach/preserve correlation tokens, buffer/export capture batches, and optionally query detection backends in real time.

### Key properties

- **Advantages:** automatic capture and linkage in real pipelines, potentially real-time diagnosis and fewer operator snapshots; correlation tokens could be propagated natively.
- **Disadvantages:** multiplies language/toolchain support (C Plugin API, Go Collector components, Rust/Vector sinks, Elastic/Splunk integrations), introduces a network/daemon trust boundary, buffering/backpressure and sensitive temp data, raises compatibility/maintenance burden, and moves the project toward a live telemetry-platform feature with distributed failure modes. It also cannot be verified on the laptop without deploying representative infrastructure, contradicting the local-first minimal-dependency constraint.
- **Compatibility:** breaks the current single-binary/SQLite/local-first model unless built as a separate optional project; does not preserve the Phase 5 verified artifact workflow naturally.

**Disposition:** reject for the Phase 6 first slice. If snapshot-based diagnosis demonstrates value, a thin local capture helper (not a privileged daemon) could be evaluated later, with its own threat model/ADR.

## 6. Comparison and recommendation

| Criterion | Option A: sidecar bundles | Option B: storage-native graph | Option C: live adapters |
|---|---|---|---|
| Preserves `aegis.store/v1` and Phase 5 contracts | Yes | No (migration) | Mostly, plus new runtime surface |
| Scope of first implementation | Small/medium | Large | Very large |
| Local laptop feasibility | High (existing binary/SQLite) | High storage/reasoning cost, migration risk | Requires realistic live test infra |
| Evidence integrity model | Reuses ReadSource/Phase 5 verification + sidecar binding | New schema/orphan/verification surface | New collection/daemon trust boundary |
| Correspondence rigor | Explicit keys; ambiguity visible | Same problem, easier catalog | Easier if pipeline propagates tokens, but adoption cost high |
| Detection integration | Clean optional later sidecar boundary | Could persist outcomes, adds sensitive durable history | Could call live engines, adds heavy/cloud dependencies |
| Time to falsify/validate hypothesis | Fastest | Slow | Very slow |

**Recommendation:** choose **Option A** for a narrow vertical slice. It is the only option that tests the actual hypothesis — whether exact captured-stage evidence + explicit correspondence + closed contracts yields a defensible, reproducible diagnosis report — without committing to a schema migration or a new live platform. Its success criteria and risks are specified in [benchmark-and-validation-plan.md](benchmark-and-validation-plan.md) and [implementation-roadmap.md](implementation-roadmap.md).

## 7. Interface sketch and export commitments (for later ADR, not built now)

- **Inputs:** one or more existing verified captures (store/ingestion pairs), a bounded capture bundle with stage/edge and link declarations, and a bounded contract. Existing capture evidence is opened strictly read-only.
- **Output:** deterministic canonical JSON or text report with contract versions, evidence bindings (ingestion IDs, verification levels, source/input hashes), declared protocol, coverage/unlinked counts, record/field/order observations, contract statuses (`declared_expected`, `undeclared_change`, `representation_only`, `ambiguous`, `unknown`), first observed boundary, reversion notes, and fixed limitations. No timestamps/environment paths/hostnames/raw values beyond bounded shapes; detail caps with aggregate counts.
- **Verification:** recompute from captures and bundle; never trust report claims; never repair/rewrite/migrate stores; missing/legacy-ineligible evidence fails as existing read-only rules require.
- **Preserved APIs/contracts:** `aegis.store/v1` read-only verification and `ReplaySource` frames; `aegis.raw.*` domains and framing; `aegis.replay.*`/`experiment.*` formats unchanged; canonical JSON and strict parser/caps; read-only safety/non-regular file checks; existing exit codes 0, 2–31 unchanged. Any new contract/version/exit codes require implementation-phase ADR and tests; no hash domain reuse with changed meaning.
