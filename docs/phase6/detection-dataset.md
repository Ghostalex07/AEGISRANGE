# Phase 6.3 — Controlled Detection Dataset and Rule Set

**Status:** Synthetic fixture documentation (2026-12-18). All files are synthetic; no real personal data, hostnames or credentials are present.

## 1. Files

- `fixtures/phase6_3/raw.jsonl` — 6 original JSONL events (login success/failure, root event, two evil commands, benign process).
- `fixtures/phase6_3/collector.jsonl` — 6 events after a controlled field rename: `User` → `username`; values/order preserved.
- `fixtures/phase6_3/indexer.jsonl` — 6 events after normalization: `CommandLine` of the first evil event is truncated to `evi`; the second evil event is removed; root/bob records are reordered; a benign event is explicitly duplicated (two records sharing one explicit link key); the field rename remains.
- `fixtures/phase6_3/rules.yml` — one YAML file with five native Sigma rules (multi-document file supported by Zircolite):
  - `10000000-0000-0000-0000-000000000001` Evil CommandLine (`CommandLine|contains: evil`)
  - `10000000-0000-0000-0000-000000000002` Root User Activity (`User: root`)
  - `10000000-0000-0000-0000-000000000003` Bob User Activity (`User: bob`)
  - `10000000-0000-0000-0000-000000000004` Normalized Bob Username (`username: bob`)
  - `10000000-0000-0000-0000-000000000005` Login Failure (`action: login_failure`)

The rules are deliberately simple synthetic Sigma rules for feasibility validation; they are not a production detection set and do not validate Sigma rule quality or correctness.

## 2. Pipeline correspondence

Create three existing AEGIS stores/ingestions for the three JSONL files (`raw`, `collector`, `indexer`). Build a standard `aegis.capture.bundle/v2` linear bundle with two boundaries:

- `raw-to-collector`: keys `k0..k5` map record `i → i`.
- `collector-to-indexer`:
  - `k0`: 0 → 0 (alice)
  - `k2`: 2 → 1 (root reordered)
  - `k1`: 1 → 2 (bob reordered)
  - `k3`: 3 → 3 (evil command truncated)
  - `k4`: 4 → 4 **and** 4 → 5 (explicit one-to-many duplication source record 4; two targets)
  - collector record 5 (evil cleanup) has no outgoing link (disappearance observation)

All links are explicit opaque correspondence claims. AEGIS does not match payloads or positions.

## 3. Real Zircolite observed outcome

Using Zircolite v4.11.0 (release SHA-256 of the Linux x64 archive `461ff87d74f820d19ccd73a32dedfebd66232b30dcd165ce8ca1804209a5d55a`; backend adapter verified `--version`):

| Stage | Complete | Rule matches (0-based record indices) |
|---|---|---|
| raw | 4 rules, 5 matches | Evil [3,5]; Root [2]; Bob [1]; LoginFailure [1] |
| collector | 3 rules, 4 matches | Evil [3,5]; Normalized Bob [1]; LoginFailure [1] |
| indexer | 2 rules, 2 matches | Normalized Bob [2]; LoginFailure [2] |

Comparison report summary:
- boundaries: 2; changed rule-boundary entries: 4; preserved matches: 5; lost matches: 3; gained matches: 1; lost-without-correspondence: 1; gained-without-correspondence: 0; ambiguous correspondence: 0.
- `raw-to-collector`: Root/Bob rules lose matches (unexpected field rename observed); Normalized Bob gains (unexpected field addition); Evil and LoginFailure preserved.
- `collector-to-indexer`: Evil loses 2 matches — one matched record truncated unexpectedly and one disappeared (unlinked correspondence); Normalized Bob and LoginFailure preserved despite record reordering.
- Phase 6.2 earliest observed divergence: `raw-to-collector`.

Real observed hashes from the reproduction run:
- experiment id `det_45cb7f5cca1127d5f1e026cfaf4d8313`
- experiment hash `blake3:3c72016d035e6351ee3b6236326063f08f68b78532d94a75bed19ea1bbd6a4b5`
- ruleset hash `blake3:d6bb9ac3c324bf4d08fc66619db63ab1172d316e2c14076675b44a3c95648729`
- raw outcome repeat SHA-256 `8ad725c8019ae4d6410a6ee0af415b1dce5ba8d423311e4b123c36323daabd74` (byte-identical across repeats)
- comparison JSON SHA-256 `854b0f923d0c911c3fd9d1d0ac08c4510e25e0a3473fced74cd3123ff6f9df4f`.

## 4. Reproduction method

Build tools:

```bash
cargo build --release --locked --bins \
  --example capture_pipeline_bundle_seal \
  --example detection_experiment_seal
```

In a temporary directory outside the repository (e.g. `WORK=$(mktemp -d)`):

1. For each of `raw`, `collector`, `indexer`: run `target/release/aegis store init "$WORK/$stage.db"` and `target/release/aegis ingest --root fixtures/phase6_3 --store "$WORK/$stage.db" --format json "$stage.jsonl"`. Record the returned `ingestion_id`.
2. Write a v2 pipeline body referencing `raw.db`, `collector.db`, `indexer.db` by relative filename and the links above with `contract_version: aegis.capture.contract/v1`, `rules: []`; seal it with `target/release/examples/capture_pipeline_bundle_seal pipeline-body.json "$WORK/pipeline.json"`.
3. Get the validated `bundle_id`/`bundle_hash` with `aegis capture validate "$WORK/pipeline.json" --format json`, copy `fixtures/phase6_3/rules.yml` to `$WORK/rules.yml`, and get `ruleset_hash` from `detection_experiment_seal ruleset "$WORK/rules.yml"`.
4. Write the experiment body (see `detection-experiment-contract.md`), seal with `detection_experiment_seal experiment experiment-body.json "$WORK/experiment.json"`, and validate with `aegis detection validate "$WORK/experiment.json" --format json`.
5. Run Zircolite for each stage:

```bash
ZIRC=/path/to/extracted/Zircolite-4.11.0-linux-x64/Zircolite
mkdir -p "$WORK/outcomes"
for STAGE in raw collector indexer; do
  target/release/aegis detection run "$WORK/experiment.json" \
    --stage "$STAGE" --backend "$ZIRC" \
    --outcome "$WORK/outcomes/$STAGE.json" --format json
done
```

6. Compare and repeat:

```bash
target/release/aegis detection compare "$WORK/experiment.json" \
  --outcome raw="$WORK/outcomes/raw.json" \
  --outcome collector="$WORK/outcomes/collector.json" \
  --outcome indexer="$WORK/outcomes/indexer.json" --format json
```

Expected: validate status `valid`; each run status `complete`; repeated raw outcome bytes identical; comparison deterministic; source store/rule/experiment hashes unchanged; no SQLite `-wal/-shm/-journal` sidecars; no `zircolite.log` in the repository (adapter runs backend in a private temporary cwd and cleans it).

## 5. Limitations

The dataset is a small controlled feasibility fixture, not a representative production corpus. Zircolite conversion/matching semantics and pySigma behavior remain external; matching changes show observed outcomes for this fixture/rules/backend version and are not proof of a security incident, false-negative rate or rule correctness.
