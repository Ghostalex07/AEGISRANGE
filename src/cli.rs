use crate::capture::{
    CaptureCompareReport, CaptureDiagnosisReport, CapturePipelineValidationReport,
    CaptureValidationOutcome, CaptureValidationReport, compare_capture_bundle,
    diagnose_capture_bundle, validate_capture_bundle_any,
};
use crate::detection::{
    DetectionComparisonReport, DetectionExperimentSummary, DetectionIsolationLimits,
    DetectionIsolationMode, DetectionOutcome, DetectionRunOptions, detection_compare,
    detection_run_with_options, detection_validate_experiment,
};
use crate::experiment::{ExperimentRunReport, run_experiment};
use crate::experiment_compare::{
    ExperimentCompareFailureReport, ExperimentCompareReport, compare_experiment,
};
use crate::experiment_contract::{
    CANONICAL_JSON_CONTRACT, ExperimentDefinition, ExperimentDefinitionError,
    validate_experiment_file,
};
use crate::experiment_verify::{ExperimentVerifyReport, verify_experiment};
use crate::hashing::STORE_SCHEMA_VERSION;
use crate::ingest::{IngestIssue, IngestReport, IngestStatus, ingest_reader};
use crate::jsonl::{
    DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_RECORD_BYTES, DEFAULT_MAX_RECORDS, JsonlLimits, Terminator,
};
use crate::publication::{AtomicNewFile, build_and_publish_replay_pair};
use crate::reconstruct::{Phase4Error, reconstruct_to_writer};
use crate::replay::{OutputComparison, replay_to_writer, verify_replay_manifest_detailed};
use crate::replay_manifest::MAX_MANIFEST_BYTES;
use crate::safe_path::DatasetRoot;
use crate::store::{
    CheckpointView, Store, StoreError, StoreIngestOutcome, StoreInspection, VerifyReport,
};
use crate::validation::{
    EXIT_CAPTURE_COMPARISON_FAILED, EXIT_EXPERIMENT_VERIFICATION_FAILED, EXIT_IO, EXIT_OK,
    MAX_DOCUMENT_BYTES, validate_file,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(name = "aegis", version, about = "AEGISRANGE local validation CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate an event or experiment JSON document
    Validate {
        /// Path to the JSON document
        #[arg(value_name = "FILE")]
        path: PathBuf,

        /// Maximum accepted file size in bytes
        #[arg(long, value_name = "BYTES", default_value_t = MAX_DOCUMENT_BYTES)]
        max_bytes: u64,
    },

    /// Ingest a JSONL dataset under an explicit dataset root
    Ingest {
        /// Explicit trusted directory containing datasets
        #[arg(long, value_name = "DIR")]
        root: PathBuf,

        /// Optional initialized SQLite evidence store
        #[arg(long, value_name = "STORE")]
        store: Option<PathBuf>,

        /// Relative path to the JSONL dataset inside --root
        #[arg(value_name = "REL_PATH")]
        path: String,

        /// Maximum bytes in the whole file, including framing
        #[arg(long, value_name = "BYTES", default_value_t = DEFAULT_MAX_FILE_BYTES)]
        max_file_bytes: u64,

        /// Maximum bytes in one record payload, excluding its terminator
        #[arg(long, value_name = "BYTES", default_value_t = DEFAULT_MAX_RECORD_BYTES)]
        max_record_bytes: u64,

        /// Maximum non-empty records processed
        #[arg(long, value_name = "N", default_value_t = DEFAULT_MAX_RECORDS)]
        max_records: u64,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Validate or run experimental evidence transformations
    Experiment {
        #[command(subcommand)]
        command: ExperimentCommand,
    },

    /// Manage a persistent SQLite evidence store
    Store {
        #[command(subcommand)]
        command: StoreCommand,
    },

    /// Validate, compare or diagnose captured telemetry pipeline stages
    Capture {
        #[command(subcommand)]
        command: CaptureCommand,
    },

    /// Validate detection experiments, execute a pinned local backend and compare outcomes
    Detection {
        #[command(subcommand)]
        command: DetectionCommand,
    },
}

#[derive(Debug, Subcommand)]
enum CaptureCommand {
    /// Strictly validate a capture bundle (v1 two-stage or v2 linear pipeline) and its evidence
    Validate {
        /// Path to the capture bundle JSON file
        #[arg(value_name = "BUNDLE")]
        bundle: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Compare two verified capture stages using explicit links and a closed contract
    Compare {
        /// Path to the capture bundle JSON file
        #[arg(value_name = "BUNDLE")]
        bundle: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Diagnose three or more verified linear capture stages deterministically
    Diagnose {
        /// Path to the v2 capture pipeline bundle JSON file
        #[arg(value_name = "BUNDLE")]
        bundle: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DetectionIsolationArg {
    Trusted,
    Isolated,
}

impl From<DetectionIsolationArg> for DetectionIsolationMode {
    fn from(value: DetectionIsolationArg) -> Self {
        match value {
            DetectionIsolationArg::Trusted => DetectionIsolationMode::Trusted,
            DetectionIsolationArg::Isolated => DetectionIsolationMode::Isolated,
        }
    }
}

#[derive(Debug, Subcommand)]
enum DetectionCommand {
    /// Validate a detection experiment, pipeline bundle and ruleset without executing any backend
    Validate {
        /// Path to the detection experiment JSON file
        #[arg(value_name = "EXPERIMENT")]
        experiment: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Execute the pinned local backend on one verified capture stage and publish an outcome manifest
    Run {
        /// Path to the detection experiment JSON file
        #[arg(value_name = "EXPERIMENT")]
        experiment: PathBuf,

        /// Pipeline stage identifier to execute
        #[arg(long, value_name = "STAGE")]
        stage: String,

        /// New output path for the canonical outcome manifest
        #[arg(long, value_name = "OUTCOME")]
        outcome: PathBuf,

        /// Trusted local pinned Zircolite executable path
        #[arg(long, value_name = "BACKEND")]
        backend: PathBuf,

        /// Backend execution isolation mode; isolated fails closed when prerequisites are unavailable
        #[arg(long, value_enum, default_value_t = DetectionIsolationArg::Trusted)]
        isolation: DetectionIsolationArg,

        /// Wall-clock timeout for backend execution in seconds
        #[arg(long, value_name = "SECONDS", default_value_t = 120, value_parser = clap::value_parser!(u64).range(1..=3600))]
        timeout_seconds: u64,

        /// Isolated-mode address-space limit in MiB
        #[arg(long, value_name = "MIB", default_value_t = 1024, value_parser = clap::value_parser!(u64).range(128..=4096))]
        sandbox_memory_mib: u64,

        /// Isolated-mode CPU time limit in seconds
        #[arg(long, value_name = "SECONDS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..=3600))]
        sandbox_cpu_seconds: u64,

        /// Isolated-mode per-file size limit in MiB
        #[arg(long, value_name = "MIB", default_value_t = 32, value_parser = clap::value_parser!(u64).range(1..=256))]
        sandbox_file_size_mib: u64,

        /// Isolated-mode open file descriptor limit
        #[arg(long, value_name = "COUNT", default_value_t = 256, value_parser = clap::value_parser!(u64).range(32..=4096))]
        sandbox_open_files: u64,

        /// Isolated-mode process limit inside the sandbox
        #[arg(long, value_name = "COUNT", default_value_t = 256, value_parser = clap::value_parser!(u64).range(32..=4096))]
        sandbox_max_processes: u64,

        /// Isolated-mode writable workspace byte limit in MiB
        #[arg(long, value_name = "MIB", default_value_t = 64, value_parser = clap::value_parser!(u64).range(4..=1024))]
        sandbox_workspace_mib: u64,

        /// Isolated-mode writable workspace file count limit
        #[arg(long, value_name = "COUNT", default_value_t = 256, value_parser = clap::value_parser!(u64).range(16..=4096))]
        sandbox_max_workspace_files: u64,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Compare bound stage outcomes and correlate observed rule changes with pipeline diagnosis
    Compare {
        /// Path to the detection experiment JSON file
        #[arg(value_name = "EXPERIMENT")]
        experiment: PathBuf,

        /// Outcome file for a stage, repeated as STAGE=FILE
        #[arg(long = "outcome", value_name = "STAGE=FILE", required = true)]
        outcomes: Vec<String>,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
}

#[derive(Debug, Subcommand)]
enum ExperimentCommand {
    /// Validate an experiment definition without executing it
    Validate {
        /// Path to the experiment definition JSON file
        #[arg(value_name = "EXPERIMENT")]
        path: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Independently verify an experiment manifest and derived output (read-only)
    Verify {
        /// Path to the experiment manifest JSON file
        #[arg(value_name = "MANIFEST")]
        manifest: PathBuf,

        /// Path to the derived JSONL output file
        #[arg(long, value_name = "OUTPUT")]
        output: PathBuf,

        /// Optional SQLite evidence store for source provenance verification (read-only)
        #[arg(long, value_name = "STORE")]
        store: Option<PathBuf>,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Compare verified original evidence with recomputed derived output (read-only, observational)
    Compare {
        /// Path to the SQLite evidence store (opened read-only)
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Path to the experiment manifest JSON file
        #[arg(value_name = "MANIFEST")]
        manifest: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Run an experiment against read-only stored evidence and publish output plus manifest
    Run {
        /// Path to the experiment definition JSON file
        #[arg(value_name = "EXPERIMENT")]
        experiment: PathBuf,

        /// Path to the SQLite evidence store (opened read-only)
        #[arg(long, value_name = "STORE")]
        store: PathBuf,

        /// New derived JSONL output file (refuses existing targets)
        #[arg(long, value_name = "OUTPUT")]
        output: PathBuf,

        /// New canonical experiment manifest file (refuses existing targets)
        #[arg(long, value_name = "MANIFEST")]
        manifest: PathBuf,

        /// Output format for the run report
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
}

#[derive(Debug, Subcommand)]
enum StoreCommand {
    /// Initialize a new evidence store, or accept an existing compatible store
    Init {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,
    },

    /// Reconstruct the exact original byte stream from stored evidence
    Reconstruct {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Exact ingestion identifier (ing_...)
        #[arg(value_name = "INGESTION_ID")]
        ingestion_id: String,

        /// Optional new output file (refuses existing targets)
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
    },

    /// Replay exact stored bytes with semantic revalidation and optional manifest
    Replay {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Exact ingestion identifier (ing_...)
        #[arg(value_name = "INGESTION_ID")]
        ingestion_id: String,

        /// Optional new replay output file (refuses existing targets)
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,

        /// Optional new canonical manifest file published last as commit marker
        #[arg(long, value_name = "FILE")]
        manifest: Option<PathBuf>,
    },

    /// Independently verify a replay manifest and optional output file
    VerifyReplay {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Path to the canonical replay manifest file
        #[arg(value_name = "MANIFEST")]
        manifest: PathBuf,

        /// Optional existing output file to compare byte-for-byte
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Explicitly migrate a legacy store to the current source identity schema
    Migrate {
        /// Path to the existing SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,
    },

    /// Verify stored evidence, metadata and checkpoints
    Verify {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Inspect stored ingestion metadata without dumping payloads
    Inspect {
        /// Path to the SQLite store file
        #[arg(value_name = "STORE")]
        store: PathBuf,

        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
}

/// Runs the CLI and returns the process exit code.
pub fn run_from<I, T>(args: I) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    run_from_with_io(args, &mut stdout, &mut stderr)
}

fn run_from_with_io<I, T, O, E>(args: I, stdout: &mut O, stderr: &mut E) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    O: Write,
    E: Write,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            let exit_code = error.exit_code();
            let rendered_exit = u8::try_from(exit_code).unwrap_or(1);
            return match error.print() {
                Ok(()) => rendered_exit,
                Err(write_error) if write_error.kind() == io::ErrorKind::BrokenPipe => {
                    rendered_exit
                }
                Err(_) if rendered_exit == EXIT_OK => EXIT_IO,
                Err(_) => rendered_exit,
            };
        }
    };

    match cli.command {
        Command::Validate { path, max_bytes } => match validate_file(&path, max_bytes) {
            Ok(document) => match write_success(stdout, &document) {
                Ok(()) => EXIT_OK,
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => EXIT_OK,
                Err(error) => {
                    if let Some(exit_code) = capture_render_error_exit(&error) {
                        let _ = write_validation_error(
                            stderr,
                            "CAPTURE_COMPARISON_FAILED",
                            &error.to_string(),
                        );
                        exit_code
                    } else {
                        let _ = write_stdout_failure(stderr, &error);
                        EXIT_IO
                    }
                }
            },
            Err(error) => {
                let exit_code = error.exit_code();
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                exit_code
            }
        },
        Command::Ingest {
            root,
            path,
            store,
            max_file_bytes,
            max_record_bytes,
            max_records,
            format,
        } => run_ingest_command(
            stdout,
            stderr,
            &root,
            &path,
            store.as_deref(),
            JsonlLimits {
                max_file_bytes,
                max_record_bytes,
                max_records,
                ..JsonlLimits::default()
            },
            format,
        ),
        Command::Experiment { command } => run_experiment_command(stdout, stderr, command),
        Command::Store { command } => run_store_command(stdout, stderr, command),
        Command::Capture { command } => run_capture_command(stdout, stderr, command),
        Command::Detection { command } => run_detection_command(stdout, stderr, command),
    }
}

#[derive(Serialize)]
struct ExperimentValidationIssue {
    code: String,
    message: String,
}

#[derive(Serialize)]
struct ExperimentValidationReport<'a> {
    valid: bool,
    status: &'a str,
    schema_version: Option<&'a str>,
    transform_contract: Option<&'a str>,
    canonical_json_contract: &'a str,
    experiment_id: Option<&'a str>,
    definition_hash: Option<&'a str>,
    transformation_count: Option<usize>,
    issues: Vec<ExperimentValidationIssue>,
}

fn experiment_success_report(def: &ExperimentDefinition) -> ExperimentValidationReport<'_> {
    ExperimentValidationReport {
        valid: true,
        status: "valid",
        schema_version: Some(def.schema_version()),
        transform_contract: Some(def.transform_contract()),
        canonical_json_contract: CANONICAL_JSON_CONTRACT,
        experiment_id: Some(def.experiment_id()),
        definition_hash: Some(def.definition_hash()),
        transformation_count: Some(def.transformation_count()),
        issues: Vec::new(),
    }
}

fn experiment_failure_report(
    error: &ExperimentDefinitionError,
    status: &'static str,
) -> ExperimentValidationReport<'static> {
    ExperimentValidationReport {
        valid: false,
        status,
        schema_version: None,
        transform_contract: None,
        canonical_json_contract: CANONICAL_JSON_CONTRACT,
        experiment_id: None,
        definition_hash: None,
        transformation_count: None,
        issues: vec![ExperimentValidationIssue {
            code: error.code().to_owned(),
            message: error.to_string(),
        }],
    }
}

fn render_experiment_validation_report(
    format: OutputFormat,
    report: &ExperimentValidationReport<'_>,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {}", report.status).map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "schema_version: {}",
                report.schema_version.unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "transform_contract: {}",
                report.transform_contract.unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "canonical_json_contract: {}",
                report.canonical_json_contract
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "experiment_id: {}",
                report.experiment_id.unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "definition_hash: {}",
                report.definition_hash.unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            match report.transformation_count {
                Some(count) => {
                    writeln!(&mut rendered, "transformation_count: {count}")
                        .map_err(io::Error::other)?;
                }
                None => {
                    writeln!(&mut rendered, "transformation_count: none")
                        .map_err(io::Error::other)?;
                }
            }
            writeln!(&mut rendered, "issues:").map_err(io::Error::other)?;
            if report.issues.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for issue in &report.issues {
                    writeln!(&mut rendered, "  - [{}] {}", issue.code, issue.message)
                        .map_err(io::Error::other)?;
                }
            }
            Ok(rendered)
        }
    }
}

fn run_experiment_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    command: ExperimentCommand,
) -> u8 {
    match command {
        ExperimentCommand::Validate { path, format } => {
            run_experiment_validate_command(stdout, stderr, &path, format)
        }
        ExperimentCommand::Compare {
            store,
            manifest,
            format,
        } => run_experiment_compare_command(stdout, stderr, &store, &manifest, format),
        ExperimentCommand::Run {
            experiment,
            store,
            output,
            manifest,
            format,
        } => run_experiment_run_command(
            stdout,
            stderr,
            &experiment,
            &store,
            &output,
            &manifest,
            format,
        ),
        ExperimentCommand::Verify {
            manifest,
            output,
            store,
            format,
        } => run_experiment_verify_command(
            stdout,
            stderr,
            &manifest,
            &output,
            store.as_deref(),
            format,
        ),
    }
}

fn run_experiment_verify_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    manifest: &Path,
    output: &Path,
    store: Option<&Path>,
    format: OutputFormat,
) -> u8 {
    let (report, exit_code) = match verify_experiment(manifest, output, store) {
        Ok(report) => {
            let exit_code = if report.verified {
                EXIT_OK
            } else {
                EXIT_EXPERIMENT_VERIFICATION_FAILED
            };
            (report, exit_code)
        }
        Err(error) => {
            let exit_code = error.exit_code();
            let report = error.to_report(store.is_some());
            (report, exit_code)
        }
    };
    match render_experiment_verify_report(format, &report) {
        Ok(rendered) => write_rendered_output(stdout, stderr, exit_code, &rendered),
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            EXIT_IO
        }
    }
}

fn render_experiment_verify_report(
    format: OutputFormat,
    report: &ExperimentVerifyReport,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {}", report.status).map_err(io::Error::other)?;
            writeln!(&mut rendered, "verified: {}", report.verified).map_err(io::Error::other)?;
            writeln!(&mut rendered, "scope: {}", report.scope).map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "canonical_format: {}",
                report
                    .canonical_format
                    .map(|value| value.to_string())
                    .as_deref()
                    .unwrap_or("unknown")
            )
            .map_err(io::Error::other)?;
            for (label, value) in [
                ("experiment_id", report.experiment_id.as_deref()),
                ("definition_hash", report.definition_hash.as_deref()),
                ("run_id", report.run_id.as_deref()),
                ("manifest_hash", report.manifest_hash.as_deref()),
                ("ingestion_id", report.ingestion_id.as_deref()),
                ("ingestion_state", report.ingestion_state.as_deref()),
                ("verification_level", report.verification_level.as_deref()),
                ("source_contract", report.source_contract.as_deref()),
                ("full_source_hash", report.full_source_hash.as_deref()),
                ("input_evidence_hash", report.input_evidence_hash.as_deref()),
                ("output_stream_hash", report.output_stream_hash.as_deref()),
                (
                    "actual_output_stream_hash",
                    report.actual_output_stream_hash.as_deref(),
                ),
                ("output_status", report.output_status.as_deref()),
            ] {
                writeln!(&mut rendered, "{label}: {}", value.unwrap_or("none"))
                    .map_err(io::Error::other)?;
            }
            for (label, value) in [
                ("input_byte_count", report.input_byte_count),
                ("input_record_count", report.input_record_count),
                ("input_empty_line_count", report.input_empty_line_count),
                ("output_byte_count", report.output_byte_count),
                ("output_record_count", report.output_record_count),
                ("output_empty_line_count", report.output_empty_line_count),
                ("actual_output_byte_count", report.actual_output_byte_count),
                (
                    "actual_output_record_count",
                    report.actual_output_record_count,
                ),
                (
                    "actual_output_empty_line_count",
                    report.actual_output_empty_line_count,
                ),
            ] {
                writeln!(
                    &mut rendered,
                    "{label}: {}",
                    value
                        .map(|value| value.to_string())
                        .as_deref()
                        .unwrap_or("none")
                )
                .map_err(io::Error::other)?;
            }
            if let Some(offset) = report.output_first_difference_offset {
                writeln!(&mut rendered, "output_first_difference_offset: {offset}")
                    .map_err(io::Error::other)?;
            }
            writeln!(
                &mut rendered,
                "output_expected_byte: {}",
                report
                    .output_expected_byte
                    .map(|byte| format!("0x{byte:02x}"))
                    .as_deref()
                    .unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "output_actual_byte: {}",
                report
                    .output_actual_byte
                    .map(|byte| format!("0x{byte:02x}"))
                    .as_deref()
                    .unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            for (label, value) in [
                ("source_evidence_verified", report.source_evidence_verified),
                ("steps_consistent", report.steps_consistent),
                ("steps_verified", report.steps_verified),
                ("reexecution_verified", report.reexecution_verified),
                ("output_verified", report.output_verified),
            ] {
                writeln!(&mut rendered, "{label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(&mut rendered, "issues:").map_err(io::Error::other)?;
            if report.issues.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for issue in &report.issues {
                    writeln!(
                        &mut rendered,
                        "  - [{}] {}",
                        sanitize_report_text(&issue.code),
                        sanitize_report_text(&issue.message)
                    )
                    .map_err(io::Error::other)?;
                }
            }
            writeln!(&mut rendered, "limitations:").map_err(io::Error::other)?;
            if report.limitations.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for limitation in &report.limitations {
                    writeln!(&mut rendered, "  - {}", sanitize_report_text(limitation))
                        .map_err(io::Error::other)?;
                }
            }
            Ok(rendered)
        }
    }
}

fn sanitize_report_text(text: &str) -> String {
    use std::fmt::Write as _;

    let mut rendered = String::new();
    for character in text.chars().take(512) {
        match character {
            '\n' => rendered.push_str("\\n"),
            '\r' => rendered.push_str("\\r"),
            '\t' => rendered.push_str("\\t"),
            character if character.is_control() => {
                let _ = write!(&mut rendered, "\\u{{{:x}}}", character as u32);
            }
            character => rendered.push(character),
        }
    }
    if text.chars().count() > 512 {
        rendered.push_str("...");
    }
    rendered
}

fn run_experiment_compare_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    store: &Path,
    manifest: &Path,
    format: OutputFormat,
) -> u8 {
    let (rendered, exit_code) = match compare_experiment(store, manifest) {
        Ok(report) => (render_experiment_compare_report(format, &report), EXIT_OK),
        Err(error) => {
            let exit_code = error.exit_code();
            let failure = error.to_failure_report();
            (
                render_experiment_compare_failure(format, &failure),
                exit_code,
            )
        }
    };
    match rendered {
        Ok(rendered) => write_rendered_output(stdout, stderr, exit_code, &rendered),
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            EXIT_IO
        }
    }
}

fn attribution_text(attribution: &crate::experiment_compare::AttributionReport) -> String {
    let format_step = |step: &Option<crate::experiment_compare::StepAttribution>| {
        step.as_ref()
            .map(|step| {
                format!(
                    "{}:{}:{}",
                    step.step_index,
                    sanitize_report_text(&step.transform_id),
                    sanitize_report_text(&step.op)
                )
            })
            .unwrap_or_else(|| "none".to_owned())
    };
    format!(
        "status={} first_observed={} first_responsible={} last_affecting={} reason={}",
        sanitize_report_text(&attribution.status),
        format_step(&attribution.first_observed_divergence),
        format_step(&attribution.first_responsible_transformation),
        format_step(&attribution.last_affecting_transformation),
        attribution
            .reason
            .as_deref()
            .map(sanitize_report_text)
            .unwrap_or_else(|| "none".to_owned())
    )
}

fn render_experiment_compare_report(
    format: OutputFormat,
    report: &ExperimentCompareReport,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(
                &mut rendered,
                "status: {}",
                sanitize_report_text(&report.status)
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "verified: {}", report.verified).map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "verification_status: {}",
                sanitize_report_text(&report.verification_status)
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "scope: {}",
                sanitize_report_text(&report.scope)
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "verification_level: {}",
                sanitize_report_text(&report.verification_level)
            )
            .map_err(io::Error::other)?;
            for (label, value) in [
                ("experiment_id", Some(report.experiment_id.as_str())),
                ("definition_hash", Some(report.definition_hash.as_str())),
                ("run_id", Some(report.run_id.as_str())),
                ("manifest_hash", Some(report.manifest_hash.as_str())),
                ("ingestion_id", Some(report.ingestion_id.as_str())),
                ("ingestion_state", Some(report.ingestion_state.as_str())),
                ("source_contract", report.source_contract.as_deref()),
                ("full_source_hash", report.full_source_hash.as_deref()),
                (
                    "input_evidence_hash",
                    Some(report.input_evidence_hash.as_str()),
                ),
                (
                    "baseline_stream_hash",
                    Some(report.baseline_stream_hash.as_str()),
                ),
                (
                    "derived_stream_hash",
                    Some(report.derived_stream_hash.as_str()),
                ),
            ] {
                writeln!(
                    &mut rendered,
                    "{label}: {}",
                    value.map(sanitize_report_text).as_deref().unwrap_or("none")
                )
                .map_err(io::Error::other)?;
            }
            for (label, value) in [
                ("input_byte_count", report.input_byte_count),
                ("input_record_count", report.input_record_count),
                ("input_empty_line_count", report.input_empty_line_count),
                ("output_byte_count", report.output_byte_count),
                ("output_record_count", report.output_record_count),
                ("output_empty_line_count", report.output_empty_line_count),
                ("byte_difference_count", report.byte_difference_count),
            ] {
                writeln!(&mut rendered, "{label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(&mut rendered, "byte_identical: {}", report.byte_identical)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "framing:").map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  baseline_empty_line_count: {}",
                report.framing.baseline_empty_line_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  derived_empty_line_count: {}",
                report.framing.derived_empty_line_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  empty_line_count_identical: {}",
                report.framing.empty_line_count_identical
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  record_terminator_changes: {}",
                report.framing.record_terminator_changes
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  framing_only_records: {}",
                report.framing.framing_only_records
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "  framing_identical: {}",
                report.framing.framing_identical
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "first_difference:").map_err(io::Error::other)?;
            if let Some(difference) = &report.first_difference {
                writeln!(&mut rendered, "  offset: {}", difference.offset)
                    .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "  kind: {}",
                    sanitize_report_text(&difference.kind)
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "  expected_byte: {}",
                    difference
                        .expected_byte
                        .map(|byte| format!("0x{byte:02x}"))
                        .unwrap_or_else(|| "none".to_owned())
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "  actual_byte: {}",
                    difference
                        .actual_byte
                        .map(|byte| format!("0x{byte:02x}"))
                        .unwrap_or_else(|| "none".to_owned())
                )
                .map_err(io::Error::other)?;
                for (label, value) in [
                    (
                        "baseline_component",
                        difference.baseline_component.as_deref(),
                    ),
                    ("derived_component", difference.derived_component.as_deref()),
                ] {
                    writeln!(
                        &mut rendered,
                        "  {label}: {}",
                        value.map(sanitize_report_text).as_deref().unwrap_or("none")
                    )
                    .map_err(io::Error::other)?;
                }
                for (label, value) in [
                    ("baseline_record_index", difference.baseline_record_index),
                    ("derived_working_index", difference.derived_working_index),
                    ("source_record_index", difference.source_record_index),
                ] {
                    writeln!(
                        &mut rendered,
                        "  {label}: {}",
                        value
                            .map(|value| value.to_string())
                            .as_deref()
                            .unwrap_or("none")
                    )
                    .map_err(io::Error::other)?;
                }
                writeln!(
                    &mut rendered,
                    "  attribution: {}",
                    attribution_text(&difference.attribution)
                )
                .map_err(io::Error::other)?;
            } else {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            }
            let records = &report.record_changes;
            writeln!(&mut rendered, "record_changes:").map_err(io::Error::other)?;
            for (label, value) in [
                ("baseline_records", records.baseline_records),
                ("derived_records", records.derived_records),
                ("matched_originals", records.matched_originals),
                ("unchanged", records.unchanged),
                ("modified", records.modified),
                ("framing_only", records.framing_only),
                ("representation_only", records.representation_only),
                ("removed", records.removed),
                ("removed_copies", records.removed_copies),
                ("duplicated", records.duplicated),
                ("reordered", records.reordered),
                ("new_without_provenance", records.new_without_provenance),
                ("ambiguous", records.ambiguous),
                ("moved_records", records.moved_records),
                ("payload_changed_records", records.payload_changed_records),
                ("framing_changed_records", records.framing_changed_records),
                (
                    "structural_changed_records",
                    records.structural_changed_records,
                ),
            ] {
                writeln!(&mut rendered, "  {label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(
                &mut rendered,
                "record_change_details_truncated: {}",
                report.record_change_details_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "record_change_details:").map_err(io::Error::other)?;
            if report.record_change_details.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for detail in &report.record_change_details {
                    writeln!(
                        &mut rendered,
                        "  - status={} source_record_index={} source_line_number={} copy_ordinal={} baseline_working_index={} derived_working_index={} baseline_terminator={} derived_terminator={} payload_bytes_equal={} json_structure_equal={} moved={} framing_changed={} duplicated={} removed={} new_without_provenance={} attribution=[{}]{}",
                        sanitize_report_text(&detail.status),
                        detail.source_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.source_line_number.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.copy_ordinal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.baseline_working_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.derived_working_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.baseline_terminator.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.derived_terminator.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.payload_bytes_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.json_structure_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                        detail.moved,
                        detail.framing_changed,
                        detail.duplicated,
                        detail.removed,
                        detail.new_without_provenance,
                        attribution_text(&detail.attribution),
                        detail.note.as_deref().map(|note| format!(" note={}", sanitize_report_text(note))).unwrap_or_default(),
                    )
                    .map_err(io::Error::other)?;
                }
            }
            let fields = &report.field_changes;
            writeln!(&mut rendered, "field_changes:").map_err(io::Error::other)?;
            for (label, value) in [
                ("total", fields.total),
                ("field_added", fields.field_added),
                ("field_removed", fields.field_removed),
                ("type_changed", fields.type_changed),
                ("value_changed", fields.value_changed),
                ("string_truncated", fields.string_truncated),
                ("timestamp_shifted", fields.timestamp_shifted),
            ] {
                writeln!(&mut rendered, "  {label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(
                &mut rendered,
                "field_change_details_truncated: {}",
                report.field_change_details_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "field_change_details:").map_err(io::Error::other)?;
            if report.field_change_details.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for detail in &report.field_change_details {
                    writeln!(
                        &mut rendered,
                        "  - classification={} pointer={} pointer_truncated={} source_record_index={} source_line_number={} baseline_working_index={} derived_working_index={} baseline_type={} derived_type={} before_summary={} after_summary={} observed_as_rename={} attribution=[{}]",
                        sanitize_report_text(&detail.classification),
                        sanitize_report_text(&detail.pointer),
                        detail.pointer_truncated,
                        detail.source_record_index,
                        detail.source_line_number,
                        detail.baseline_working_index,
                        detail.derived_working_index,
                        detail.baseline_type.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.derived_type.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.before_summary.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.after_summary.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                        detail.observed_as_rename,
                        attribution_text(&detail.attribution),
                    )
                    .map_err(io::Error::other)?;
                }
            }
            writeln!(&mut rendered, "steps:").map_err(io::Error::other)?;
            if report.steps.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for step in &report.steps {
                    writeln!(
                        &mut rendered,
                        "  - step_index={} transform_id={} op={} affected_record_count={} changed_from_previous={} changed_from_baseline={} removed_records={} before_stream_hash={} after_stream_hash={} output_byte_count={} output_record_count={} output_empty_line_count={}",
                        step.step_index,
                        sanitize_report_text(&step.transform_id),
                        sanitize_report_text(&step.op),
                        step.affected_record_count,
                        step.changed_from_previous,
                        step.changed_from_baseline,
                        step.removed_records,
                        sanitize_report_text(&step.before_stream_hash),
                        sanitize_report_text(&step.after_stream_hash),
                        step.output_byte_count,
                        step.output_record_count,
                        step.output_empty_line_count,
                    )
                    .map_err(io::Error::other)?;
                }
            }
            writeln!(
                &mut rendered,
                "provenance_changes_observed: {}",
                report.provenance_changes_observed
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "provenance_divergence_observed: {}",
                report.provenance_divergence_observed
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "limitations:").map_err(io::Error::other)?;
            for limitation in &report.limitations {
                writeln!(&mut rendered, "  - {}", sanitize_report_text(limitation))
                    .map_err(io::Error::other)?;
            }
            Ok(rendered)
        }
    }
}

fn render_experiment_compare_failure(
    format: OutputFormat,
    report: &ExperimentCompareFailureReport,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(
                &mut rendered,
                "status: {}",
                sanitize_report_text(&report.status)
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "verified: {}", report.verified).map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "scope: {}",
                sanitize_report_text(&report.scope)
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "error_code: {}",
                sanitize_report_text(&report.error_code)
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "error_message: {}",
                sanitize_report_text(&report.error_message)
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "issues:").map_err(io::Error::other)?;
            if report.issues.is_empty() {
                writeln!(&mut rendered, "  (none)").map_err(io::Error::other)?;
            } else {
                for issue in &report.issues {
                    writeln!(
                        &mut rendered,
                        "  - [{}] {}",
                        sanitize_report_text(&issue.code),
                        sanitize_report_text(&issue.message)
                    )
                    .map_err(io::Error::other)?;
                }
            }
            writeln!(&mut rendered, "limitations:").map_err(io::Error::other)?;
            for limitation in &report.limitations {
                writeln!(&mut rendered, "  - {}", sanitize_report_text(limitation))
                    .map_err(io::Error::other)?;
            }
            Ok(rendered)
        }
    }
}

fn run_experiment_run_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    experiment: &Path,
    store: &Path,
    output: &Path,
    manifest: &Path,
    format: OutputFormat,
) -> u8 {
    match run_experiment(experiment, store, output, manifest) {
        Ok(report) => match render_experiment_run_report(format, &report) {
            Ok(rendered) => write_rendered_output(stdout, stderr, EXIT_OK, &rendered),
            Err(error) => {
                let _ = write_stdout_failure(stderr, &error);
                EXIT_IO
            }
        },
        Err(error) => {
            let exit_code = error.exit_code();
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            exit_code
        }
    }
}

fn render_experiment_run_report(
    format: OutputFormat,
    report: &ExperimentRunReport,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {}", report.status).map_err(io::Error::other)?;
            writeln!(&mut rendered, "experiment_id: {}", report.experiment_id)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "definition_hash: {}", report.definition_hash)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "run_id: {}", report.run_id).map_err(io::Error::other)?;
            writeln!(&mut rendered, "manifest_hash: {}", report.manifest_hash)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "ingestion_id: {}", report.ingestion_id)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "ingestion_state: {}", report.ingestion_state)
                .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "verification_level: {}",
                report.verification_level
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "source_contract: {}",
                report.source_contract.as_deref().unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "full_source_hash: {}",
                report.full_source_hash.as_deref().unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "input_evidence_hash: {}",
                report.input_evidence_hash
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "input_byte_count: {}",
                report.input_byte_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "input_record_count: {}",
                report.input_record_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "input_empty_line_count: {}",
                report.input_empty_line_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "output_stream_hash: {}",
                report.output_stream_hash
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "output_byte_count: {}",
                report.output_byte_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "output_record_count: {}",
                report.output_record_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "output_empty_line_count: {}",
                report.output_empty_line_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "transformation_count: {}",
                report.transformation_count
            )
            .map_err(io::Error::other)?;
            Ok(rendered)
        }
    }
}

fn run_experiment_validate_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    path: &Path,
    format: OutputFormat,
) -> u8 {
    let result = validate_experiment_file(path);
    let exit_code = match &result {
        Ok(_) => EXIT_OK,
        Err(error) => error.exit_code(),
    };
    let rendered = match &result {
        Ok(def) => {
            let report = experiment_success_report(def);
            render_experiment_validation_report(format, &report)
        }
        Err(error) => {
            let status = if error.exit_code() == EXIT_IO {
                "error"
            } else {
                "invalid"
            };
            let report = experiment_failure_report(error, status);
            render_experiment_validation_report(format, &report)
        }
    };
    match rendered {
        Ok(text) => write_rendered_output(stdout, stderr, exit_code, &text),
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            EXIT_IO
        }
    }
}

fn run_ingest_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    root: &Path,
    relative: &str,
    store_path: Option<&Path>,
    limits: JsonlLimits,
    format: OutputFormat,
) -> u8 {
    let dataset_root = match DatasetRoot::open(root) {
        Ok(dataset_root) => dataset_root,
        Err(error) => {
            let code = error.exit_code();
            let _ = write_validation_error(stderr, error.code().as_str(), &error.to_string());
            return code;
        }
    };
    let mut file = match dataset_root.open_file(relative) {
        Ok(file) => file,
        Err(error) => {
            let code = error.exit_code();
            let _ = write_validation_error(stderr, error.code().as_str(), &error.to_string());
            return code;
        }
    };

    if let Some(store_path) = store_path {
        if same_physical_file(&file, store_path) {
            let error = StoreError::DatasetConflict {
                message: "store path resolves to the dataset file being ingested".to_owned(),
            };
            let code = error.exit_code();
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            return code;
        }
        let store = match Store::open(store_path) {
            Ok(store) => store,
            Err(error) => {
                let code = error.exit_code();
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                return code;
            }
        };
        let initial_size = match file.metadata() {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                let _ = write_validation_error(
                    stderr,
                    "STORE_IO_ERROR",
                    &format!("cannot inspect dataset metadata: {error}"),
                );
                return EXIT_IO;
            }
        };
        let outcome = match store.ingest_file(&mut file, initial_size, relative, limits) {
            Ok(outcome) => outcome,
            Err(error) => {
                let code = error.exit_code();
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                return code;
            }
        };
        let exit_code = outcome.exit_code();
        let rendered = match render_store_ingest(format, &outcome) {
            Ok(rendered) => rendered,
            Err(error) => {
                let _ = write_stdout_failure(stderr, &error);
                return EXIT_IO;
            }
        };
        return write_rendered_output(stdout, stderr, exit_code, &rendered);
    }

    let report = match ingest_reader(file, limits) {
        Ok(report) => report,
        Err(error) => {
            let code = error.exit_code();
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            return code;
        }
    };

    let exit_code = report.exit_code();
    match write_ingest_report(stdout, format, &report) {
        Ok(()) => exit_code,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
            if exit_code == EXIT_OK {
                EXIT_OK
            } else {
                exit_code
            }
        }
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            EXIT_IO
        }
    }
}

#[cfg(unix)]
fn same_physical_file(file: &std::fs::File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(left), Ok(right)) => left.dev() == right.dev() && left.ino() == right.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_physical_file(_file: &std::fs::File, _path: &Path) -> bool {
    false
}

fn run_store_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    command: StoreCommand,
) -> u8 {
    match command {
        StoreCommand::Init { store } => match Store::init(&store) {
            Ok(_) => {
                let rendered = format!("OK store {STORE_SCHEMA_VERSION}\n");
                write_rendered_output(stdout, stderr, EXIT_OK, &rendered)
            }
            Err(error) => {
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                error.exit_code()
            }
        },
        StoreCommand::Reconstruct {
            store,
            ingestion_id,
            output,
        } => run_reconstruct_command(stdout, stderr, &store, &ingestion_id, output.as_deref()),
        StoreCommand::Replay {
            store,
            ingestion_id,
            output,
            manifest,
        } => run_replay_command(
            stdout,
            stderr,
            &store,
            &ingestion_id,
            output.as_deref(),
            manifest.as_deref(),
        ),
        StoreCommand::VerifyReplay {
            store,
            manifest,
            output,
            format,
        } => {
            run_verify_replay_command(stdout, stderr, &store, &manifest, output.as_deref(), format)
        }
        StoreCommand::Migrate { store } => match Store::migrate(&store) {
            Ok(()) => {
                let rendered = format!("OK store migrated {STORE_SCHEMA_VERSION}\n");
                write_rendered_output(stdout, stderr, EXIT_OK, &rendered)
            }
            Err(error) => {
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                error.exit_code()
            }
        },
        StoreCommand::Verify { store, format } => {
            let report = match Store::open(&store).and_then(|opened| opened.verify()) {
                Ok(report) => report,
                Err(error) => VerifyReport::from_store_error(&error),
            };
            let exit_code = report.exit_code();
            let rendered = match render_verify_report(format, &report) {
                Ok(rendered) => rendered,
                Err(error) => {
                    let _ = write_stdout_failure(stderr, &error);
                    return EXIT_IO;
                }
            };
            write_rendered_output(stdout, stderr, exit_code, &rendered)
        }
        StoreCommand::Inspect { store, format } => {
            let inspection = match Store::open(&store).and_then(|opened| opened.inspect()) {
                Ok(inspection) => inspection,
                Err(error) => {
                    let _ = write_validation_error(stderr, error.code(), &error.to_string());
                    return error.exit_code();
                }
            };
            let rendered = match render_inspection(format, &inspection) {
                Ok(rendered) => rendered,
                Err(error) => {
                    let _ = write_stdout_failure(stderr, &error);
                    return EXIT_IO;
                }
            };
            write_rendered_output(stdout, stderr, EXIT_OK, &rendered)
        }
    }
}

fn run_reconstruct_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    store: &Path,
    ingestion_id: &str,
    output: Option<&Path>,
) -> u8 {
    if let Some(target) = output {
        let mut atomic = match AtomicNewFile::create(target, store) {
            Ok(atomic) => atomic,
            Err(error) => {
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                return error.exit_code();
            }
        };
        if let Err(error) = reconstruct_to_writer(store, ingestion_id, atomic.writer()) {
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            return error.exit_code();
        }
        match atomic.sync_and_publish() {
            Ok(()) => EXIT_OK,
            Err(error) => {
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                error.exit_code()
            }
        }
    } else {
        match reconstruct_to_writer(store, ingestion_id, stdout) {
            Ok(_) => EXIT_OK,
            Err(error) if error.write_error_kind() == Some(io::ErrorKind::BrokenPipe) => EXIT_OK,
            Err(error) => {
                let _ = write_validation_error(stderr, error.code(), &error.to_string());
                error.exit_code()
            }
        }
    }
}

fn report_phase4_error(stderr: &mut impl Write, error: &Phase4Error) -> u8 {
    let exit_code = error.exit_code();
    let _ = write_validation_error(stderr, error.code(), &error.to_string());
    exit_code
}

fn run_replay_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    store: &Path,
    ingestion_id: &str,
    output: Option<&Path>,
    manifest: Option<&Path>,
) -> u8 {
    match (output, manifest) {
        (Some(output_target), Some(manifest_target)) => {
            let result = build_and_publish_replay_pair(
                output_target,
                manifest_target,
                store,
                |writer| replay_to_writer(store, ingestion_id, writer),
                |writer, report| {
                    let bytes = report.manifest.canonical_bytes();
                    writer.write_all(&bytes).map_err(|error| Phase4Error::Io {
                        message: format!("cannot write temporary manifest file: {error}"),
                    })
                },
            );
            match result {
                Ok(()) => EXIT_OK,
                Err(error) => report_phase4_error(stderr, &error),
            }
        }
        (Some(output_target), None) => {
            let mut atomic = match AtomicNewFile::create(output_target, store) {
                Ok(atomic) => atomic,
                Err(error) => return report_phase4_error(stderr, &error),
            };
            if let Err(error) = replay_to_writer(store, ingestion_id, atomic.writer()) {
                return report_phase4_error(stderr, &error);
            }
            match atomic.sync_and_publish() {
                Ok(()) => EXIT_OK,
                Err(error) => report_phase4_error(stderr, &error),
            }
        }
        (None, None) => match replay_to_writer(store, ingestion_id, stdout) {
            Ok(_) => EXIT_OK,
            Err(error) if error.write_error_kind() == Some(io::ErrorKind::BrokenPipe) => EXIT_OK,
            Err(error) => report_phase4_error(stderr, &error),
        },
        (None, Some(manifest_target)) => {
            run_replay_stdout_with_manifest(stdout, stderr, store, ingestion_id, manifest_target)
        }
    }
}

fn run_replay_stdout_with_manifest(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    store: &Path,
    ingestion_id: &str,
    manifest_target: &Path,
) -> u8 {
    let mut manifest_file = match AtomicNewFile::create_manifest(manifest_target, store) {
        Ok(file) => file,
        Err(error) => return report_phase4_error(stderr, &error),
    };
    let report = match replay_to_writer(store, ingestion_id, stdout) {
        Ok(report) => report,
        Err(error) if error.write_error_kind() == Some(io::ErrorKind::BrokenPipe) => {
            let incomplete = Phase4Error::PublicationIncomplete {
                message: format!(
                    "stdout closed before manifest '{}' publication; manifest was not published and stdout cannot be rolled back",
                    manifest_target.display()
                ),
            };
            return report_phase4_error(stderr, &incomplete);
        }
        Err(error) => return report_phase4_error(stderr, &error),
    };

    let bytes = report.manifest.canonical_bytes();
    if let Err(error) = manifest_file.writer().write_all(&bytes) {
        let incomplete = Phase4Error::PublicationIncomplete {
            message: format!(
                "replay output was written to stdout but manifest '{}' temporary write failed: {error}; manifest was not published",
                manifest_target.display()
            ),
        };
        return report_phase4_error(stderr, &incomplete);
    }
    if let Err(error) = manifest_file.prepare() {
        let incomplete = Phase4Error::PublicationIncomplete {
            message: format!(
                "replay output was written to stdout but manifest '{}' temporary sync failed: {error}; manifest was not published",
                manifest_target.display()
            ),
        };
        return report_phase4_error(stderr, &incomplete);
    }
    if let Err(error) = manifest_file.publish() {
        let incomplete = Phase4Error::PublicationIncomplete {
            message: format!(
                "replay output was written to stdout but manifest '{}' could not be published: {error}; stdout cannot be rolled back",
                manifest_target.display()
            ),
        };
        return report_phase4_error(stderr, &incomplete);
    }
    if let Err(error) = manifest_file.sync_parent() {
        let incomplete = Phase4Error::PublicationIncomplete {
            message: format!(
                "manifest '{}' was published after stdout replay but parent directory sync failed; durable commit not confirmed: {error}",
                manifest_target.display()
            ),
        };
        return report_phase4_error(stderr, &incomplete);
    }
    EXIT_OK
}

#[derive(Serialize)]
struct VerifyReplayIssueJson {
    code: String,
    message: String,
}

#[derive(Serialize)]
struct VerifyReplayReportJson {
    status: String,
    verified: bool,
    canonical_format: Option<bool>,
    manifest_hash: Option<String>,
    replay_id: Option<String>,
    ingestion_id: Option<String>,
    ingestion_state: Option<String>,
    verification_level: Option<String>,
    source_contract: Option<String>,
    full_source_hash: Option<String>,
    byte_count: Option<u64>,
    record_count: Option<u64>,
    empty_line_count: Option<u64>,
    input_evidence_hash: Option<String>,
    output_stream_hash: Option<String>,
    output: Option<OutputComparison>,
    issues: Vec<VerifyReplayIssueJson>,
}

fn verify_replay_error_status(code: &str) -> &'static str {
    match code {
        "REPLAY_MANIFEST_INVALID" => "manifest_invalid",
        "REPLAY_VERIFICATION_FAILED" => "verification_failed",
        "INGESTION_NOT_FOUND" => "ingestion_not_found",
        "INGESTION_NOT_COMPLETE" => "ingestion_not_complete",
        "EVIDENCE_CORRUPT" => "evidence_corrupt",
        "EVIDENCE_METADATA_INCONSISTENT" => "evidence_metadata_inconsistent",
        "CHECKPOINT_INVALID" => "checkpoint_invalid",
        "STORE_MIGRATION_REQUIRED" => "migration_required",
        "OUTPUT_CONFLICT" => "output_conflict",
        "OUTPUT_IO_ERROR" => "output_io_error",
        _ => "storage_access_error",
    }
}

fn empty_verify_replay_report() -> VerifyReplayReportJson {
    VerifyReplayReportJson {
        status: String::new(),
        verified: false,
        canonical_format: None,
        manifest_hash: None,
        replay_id: None,
        ingestion_id: None,
        ingestion_state: None,
        verification_level: None,
        source_contract: None,
        full_source_hash: None,
        byte_count: None,
        record_count: None,
        empty_line_count: None,
        input_evidence_hash: None,
        output_stream_hash: None,
        output: None,
        issues: Vec::new(),
    }
}

fn failure_verify_replay_report(
    error: &Phase4Error,
    output: Option<OutputComparison>,
) -> VerifyReplayReportJson {
    let mut report = empty_verify_replay_report();
    report.status = verify_replay_error_status(error.code()).to_owned();
    report.output = output;
    report.issues.push(VerifyReplayIssueJson {
        code: error.code().to_owned(),
        message: error.to_string(),
    });
    report
}

fn render_verify_replay_report(
    format: OutputFormat,
    report: &VerifyReplayReportJson,
) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {}", report.status).map_err(io::Error::other)?;
            writeln!(&mut rendered, "verified: {}", report.verified).map_err(io::Error::other)?;
            if let Some(canonical_format) = report.canonical_format {
                writeln!(&mut rendered, "canonical_format: {canonical_format}")
                    .map_err(io::Error::other)?;
            }
            for (name, value) in [
                ("manifest_hash", report.manifest_hash.as_deref()),
                ("replay_id", report.replay_id.as_deref()),
                ("ingestion_id", report.ingestion_id.as_deref()),
                ("ingestion_state", report.ingestion_state.as_deref()),
                ("verification_level", report.verification_level.as_deref()),
                ("source_contract", report.source_contract.as_deref()),
                ("full_source_hash", report.full_source_hash.as_deref()),
                ("input_evidence_hash", report.input_evidence_hash.as_deref()),
                ("output_stream_hash", report.output_stream_hash.as_deref()),
            ] {
                if let Some(value) = value {
                    writeln!(&mut rendered, "{name}: {value}").map_err(io::Error::other)?;
                } else if report.verified {
                    writeln!(&mut rendered, "{name}: none").map_err(io::Error::other)?;
                }
            }
            if let Some(value) = report.byte_count {
                writeln!(&mut rendered, "byte_count: {value}").map_err(io::Error::other)?;
            }
            if let Some(value) = report.record_count {
                writeln!(&mut rendered, "record_count: {value}").map_err(io::Error::other)?;
            }
            if let Some(value) = report.empty_line_count {
                writeln!(&mut rendered, "empty_line_count: {value}").map_err(io::Error::other)?;
            }
            if let Some(output) = &report.output {
                writeln!(&mut rendered, "output_matches: {}", output.matches)
                    .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_expected_bytes: {}",
                    output.expected_bytes
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_actual_bytes: {}",
                    output.actual_bytes
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_expected_hash: {}",
                    output.expected_hash
                )
                .map_err(io::Error::other)?;
                writeln!(&mut rendered, "output_actual_hash: {}", output.actual_hash)
                    .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_first_difference_offset: {}",
                    output
                        .first_difference_offset
                        .map_or_else(|| "none".to_owned(), |value| value.to_string())
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_expected_byte: {}",
                    output
                        .expected_byte
                        .map_or_else(|| "none".to_owned(), |value| format!("{value:02x}"))
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "output_actual_byte: {}",
                    output
                        .actual_byte
                        .map_or_else(|| "none".to_owned(), |value| format!("{value:02x}"))
                )
                .map_err(io::Error::other)?;
            }
            writeln!(&mut rendered, "issues: {}", report.issues.len()).map_err(io::Error::other)?;
            for issue in &report.issues {
                writeln!(
                    &mut rendered,
                    "issue: {} message={}",
                    issue.code, issue.message
                )
                .map_err(io::Error::other)?;
            }
            Ok(rendered)
        }
    }
}

fn read_manifest_bounded(manifest: &Path) -> Result<Vec<u8>, Phase4Error> {
    let io_failure = |error: &dyn std::fmt::Display| Phase4Error::Io {
        message: format!(
            "cannot read replay manifest file '{}': {error}",
            manifest.display()
        ),
    };
    let metadata = std::fs::metadata(manifest).map_err(|error| io_failure(&error))?;
    if !metadata.is_file() {
        return Err(Phase4Error::Io {
            message: format!(
                "replay manifest path is not a regular file: {}",
                manifest.display()
            ),
        });
    }
    if metadata.len() > MAX_MANIFEST_BYTES as u64 {
        return Err(Phase4Error::ManifestInvalid {
            message: format!("manifest exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"),
        });
    }
    let file = std::fs::File::open(manifest).map_err(|error| io_failure(&error))?;
    let opened_metadata = file.metadata().map_err(|error| io_failure(&error))?;
    if !opened_metadata.is_file() {
        return Err(Phase4Error::Io {
            message: format!(
                "replay manifest path is not a regular file: {}",
                manifest.display()
            ),
        });
    }
    let mut bytes = Vec::new();
    file.take((MAX_MANIFEST_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_failure(&error))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(Phase4Error::ManifestInvalid {
            message: format!("manifest exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"),
        });
    }
    Ok(bytes)
}

fn run_verify_replay_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    store: &Path,
    manifest: &Path,
    output: Option<&Path>,
    format: OutputFormat,
) -> u8 {
    let manifest_bytes = match read_manifest_bounded(manifest) {
        Ok(bytes) => bytes,
        Err(phase_error) => {
            let report = failure_verify_replay_report(&phase_error, None);
            let exit_code = phase_error.exit_code();
            let rendered = match render_verify_replay_report(format, &report) {
                Ok(rendered) => rendered,
                Err(error) => {
                    let _ = write_stdout_failure(stderr, &error);
                    return EXIT_IO;
                }
            };
            return write_rendered_output(stdout, stderr, exit_code, &rendered);
        }
    };
    let (report, exit_code) = match verify_replay_manifest_detailed(store, &manifest_bytes, output)
    {
        Ok(verified) => {
            let manifest = &verified.manifest;
            let body = manifest.body();
            let mut report = empty_verify_replay_report();
            report.status = "verified".to_owned();
            report.verified = true;
            report.canonical_format = Some(verified.canonical_format);
            report.manifest_hash = Some(manifest.manifest_hash().to_owned());
            report.replay_id = Some(manifest.replay_id().to_owned());
            report.ingestion_id = Some(body.ingestion_id.clone());
            report.ingestion_state = Some(body.ingestion_state.as_str().to_owned());
            report.verification_level = Some(body.verification_level.as_str().to_owned());
            report.source_contract = body.source_contract.clone();
            report.full_source_hash = body.full_source_hash.clone();
            report.byte_count = Some(body.byte_count);
            report.record_count = Some(body.record_count);
            report.empty_line_count = Some(body.empty_line_count);
            report.input_evidence_hash = Some(body.input_evidence_hash.clone());
            report.output_stream_hash = Some(body.output_stream_hash.clone());
            report.output = verified.output;
            (report, EXIT_OK)
        }
        Err(failure) => {
            let report = failure_verify_replay_report(&failure.error, failure.output);
            let exit_code = failure.error.exit_code();
            (report, exit_code)
        }
    };
    let rendered = match render_verify_replay_report(format, &report) {
        Ok(rendered) => rendered,
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            return EXIT_IO;
        }
    };
    write_rendered_output(stdout, stderr, exit_code, &rendered)
}

fn render_detection_experiment_summary(
    format: OutputFormat,
    summary: &DetectionExperimentSummary,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(summary).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", summary.experiment_contract)
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "status: {}",
                sanitize_report_text(&summary.status)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "experiment_id: {}",
                sanitize_report_text(&summary.experiment_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "experiment_hash: {}",
                sanitize_report_text(&summary.experiment_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_id: {}",
                sanitize_report_text(&summary.pipeline_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_bundle_id: {}",
                sanitize_report_text(&summary.pipeline_bundle_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_bundle_hash: {}",
                sanitize_report_text(&summary.pipeline_bundle_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "ruleset_hash: {}",
                sanitize_report_text(&summary.ruleset_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "backend: {} {} config={} config_hash={}",
                sanitize_report_text(&summary.backend_name),
                sanitize_report_text(&summary.backend_version),
                sanitize_report_text(&summary.backend_config),
                sanitize_report_text(&summary.backend_config_hash),
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "stages:").map_err(io::Error::other)?;
            for stage in &summary.stages {
                writeln!(rendered, "  stage_id={} ingestion_id={} verification_level={} state={} records={} empty_lines={}",
                    sanitize_report_text(&stage.stage_id),
                    sanitize_report_text(&stage.ingestion_id),
                    sanitize_report_text(&stage.verification_level),
                    sanitize_report_text(&stage.ingestion_state),
                    stage.record_count,
                    stage.empty_line_count,
                ).map_err(io::Error::other)?;
            }
            render_capture_limits(&mut rendered, &summary.limitations)?;
            Ok(rendered)
        }
    }
}

fn render_detection_outcome(
    format: OutputFormat,
    outcome: &DetectionOutcome,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(outcome).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", outcome.outcome_contract)
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "outcome_id: {}",
                sanitize_report_text(&outcome.outcome_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "status: {}",
                sanitize_report_text(&outcome.status)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "experiment_id: {}",
                sanitize_report_text(&outcome.experiment_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "stage_id: {}",
                sanitize_report_text(&outcome.stage_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "ingestion_id: {}",
                sanitize_report_text(&outcome.ingestion_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "backend: {} {} scan_status={} exit_code={}",
                sanitize_report_text(&outcome.backend_name),
                sanitize_report_text(&outcome.backend_version),
                sanitize_report_text(&outcome.backend_scan_status),
                outcome.backend_exit_code,
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "backend_config_hash: {}",
                sanitize_report_text(&outcome.backend_config_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "backend_executable_hash: {}",
                sanitize_report_text(&outcome.backend_executable_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "ruleset_hash: {}",
                sanitize_report_text(&outcome.ruleset_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_bundle_id: {}",
                sanitize_report_text(&outcome.pipeline_bundle_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_bundle_hash: {}",
                sanitize_report_text(&outcome.pipeline_bundle_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "input_evidence_hash: {}",
                sanitize_report_text(&outcome.input_evidence_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "input_projection_hash: {}",
                sanitize_report_text(&outcome.input_projection_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "input_projection_bytes: {}",
                outcome.input_projection_bytes
            )
            .map_err(io::Error::other)?;
            if let Some(profile) = &outcome.execution_profile {
                writeln!(
                    rendered,
                    "execution_profile: isolation={} mechanism={} version={} profile={} network_isolated={} private_tmp={}",
                    sanitize_report_text(&profile.isolation),
                    sanitize_report_text(&profile.mechanism),
                    sanitize_report_text(&profile.mechanism_version),
                    sanitize_report_text(&profile.profile),
                    profile.network_isolated,
                    profile.private_tmp,
                )
                .map_err(io::Error::other)?;
                writeln!(
                    rendered,
                    "execution_limits: timeout_seconds={} cpu_seconds={} memory_bytes={} file_size_bytes={} open_files={} max_processes={} workspace_bytes={} max_workspace_files={}",
                    profile.wall_timeout_seconds,
                    profile.resource_limits.cpu_seconds,
                    profile.resource_limits.memory_bytes,
                    profile.resource_limits.file_size_bytes,
                    profile.resource_limits.open_files,
                    profile.resource_limits.max_processes,
                    profile.resource_limits.workspace_bytes,
                    profile.resource_limits.max_workspace_files,
                )
                .map_err(io::Error::other)?;
            }
            writeln!(rendered, "record_count: {}", outcome.record_count)
                .map_err(io::Error::other)?;
            writeln!(rendered, "empty_line_count: {}", outcome.empty_line_count)
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "matched_rule_count: {}",
                outcome.matched_rule_count
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "total_matches: {}", outcome.total_matches)
                .map_err(io::Error::other)?;
            writeln!(rendered, "rule_error_count: {}", outcome.rule_error_count)
                .map_err(io::Error::other)?;
            writeln!(rendered, "rules:").map_err(io::Error::other)?;
            for rule in &outcome.rules {
                writeln!(
                    rendered,
                    "  rule_id={} match_count={} matched_record_indices={:?}",
                    sanitize_report_text(&rule.rule_id),
                    rule.match_count,
                    rule.matched_record_indices,
                )
                .map_err(io::Error::other)?;
            }
            render_capture_limits(&mut rendered, &outcome.limitations)?;
            if !outcome.diagnostics.is_empty() {
                writeln!(rendered, "diagnostics:").map_err(io::Error::other)?;
                for diagnostic in &outcome.diagnostics {
                    writeln!(rendered, "  - {}", sanitize_report_text(diagnostic))
                        .map_err(io::Error::other)?;
                }
            }
            Ok(rendered)
        }
    }
}

fn render_detection_comparison(
    format: OutputFormat,
    report: &DetectionComparisonReport,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", report.report_contract)
                .map_err(io::Error::other)?;
            writeln!(rendered, "status: {}", sanitize_report_text(&report.status))
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "experiment_id: {}",
                sanitize_report_text(&report.experiment_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "experiment_hash: {}",
                sanitize_report_text(&report.experiment_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_id: {}",
                sanitize_report_text(&report.pipeline_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "ruleset_hash: {}",
                sanitize_report_text(&report.ruleset_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "backend: {} {} config_hash={}",
                sanitize_report_text(&report.backend_name),
                sanitize_report_text(&report.backend_version),
                sanitize_report_text(&report.backend_config_hash),
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "stages:").map_err(io::Error::other)?;
            for stage in &report.stages {
                writeln!(
                    rendered,
                    "  stage_id={} outcome_id={} status={} matched_rule_count={} total_matches={}",
                    sanitize_report_text(&stage.stage_id),
                    sanitize_report_text(&stage.outcome_id),
                    sanitize_report_text(&stage.status),
                    stage.matched_rule_count,
                    stage.total_matches,
                )
                .map_err(io::Error::other)?;
            }
            let s = &report.summary;
            writeln!(rendered, "summary: boundary_count={} rule_change_entries={} changed_rule_boundaries={} preserved_matches={} lost_matches={} gained_matches={} lost_without_correspondence={} gained_without_correspondence={} ambiguous_correspondence={}",
                s.boundary_count, s.rule_change_entries, s.changed_rule_boundaries,
                s.preserved_matches, s.lost_matches, s.gained_matches,
                s.lost_without_correspondence, s.gained_without_correspondence, s.ambiguous_correspondence,
            ).map_err(io::Error::other)?;
            writeln!(
                rendered,
                "rule_changes_truncated: {}",
                report.rule_changes_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "rule_changes:").map_err(io::Error::other)?;
            for change in &report.rule_changes {
                writeln!(rendered, "  boundary_id={} from_stage={} to_stage={} rule_id={} changed={} from_match_count={} to_match_count={} preserved={} lost={} gained={} lost_without_correspondence={} gained_without_correspondence={} ambiguous={} telemetry_codes={:?}",
                    sanitize_report_text(&change.boundary_id),
                    sanitize_report_text(&change.from_stage_id),
                    sanitize_report_text(&change.to_stage_id),
                    sanitize_report_text(&change.rule_id),
                    change.changed,
                    change.from_match_count,
                    change.to_match_count,
                    change.preserved_matches,
                    change.lost_matches,
                    change.gained_matches,
                    change.lost_without_correspondence,
                    change.gained_without_correspondence,
                    change.ambiguous_correspondence,
                    change.telemetry_observation_codes,
                ).map_err(io::Error::other)?;
            }
            render_capture_limits(&mut rendered, &report.limitations)?;
            Ok(rendered)
        }
    }
}

fn run_detection_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    command: DetectionCommand,
) -> u8 {
    let (result, format) = match command {
        DetectionCommand::Validate { experiment, format } => (
            detection_validate_experiment(&experiment)
                .map(|summary| DetectionOutput::Summary(Box::new(summary))),
            format,
        ),
        DetectionCommand::Run {
            experiment,
            stage,
            outcome,
            backend,
            isolation,
            timeout_seconds,
            sandbox_memory_mib,
            sandbox_cpu_seconds,
            sandbox_file_size_mib,
            sandbox_open_files,
            sandbox_max_processes,
            sandbox_workspace_mib,
            sandbox_max_workspace_files,
            format,
        } => {
            let options = DetectionRunOptions {
                timeout_seconds,
                isolation: isolation.into(),
                limits: DetectionIsolationLimits {
                    cpu_seconds: sandbox_cpu_seconds,
                    memory_bytes: sandbox_memory_mib * 1024 * 1024,
                    file_size_bytes: sandbox_file_size_mib * 1024 * 1024,
                    open_files: sandbox_open_files,
                    max_processes: sandbox_max_processes,
                    workspace_bytes: sandbox_workspace_mib * 1024 * 1024,
                    max_workspace_files: sandbox_max_workspace_files,
                },
            };
            let result =
                detection_run_with_options(&experiment, &stage, &outcome, &backend, &options)
                    .map(|outcome| DetectionOutput::Outcome(Box::new(outcome)));
            (result, format)
        }
        DetectionCommand::Compare {
            experiment,
            outcomes,
            format,
        } => {
            let mut map = std::collections::BTreeMap::new();
            for entry in outcomes {
                let Some((stage, path)) = entry.split_once('=') else {
                    let _ = write_validation_error(
                        stderr,
                        "DETECTION_USAGE",
                        "--outcome must be STAGE=FILE",
                    );
                    return 2;
                };
                if stage.is_empty()
                    || path.is_empty()
                    || map.insert(stage.to_owned(), PathBuf::from(path)).is_some()
                {
                    let _ = write_validation_error(
                        stderr,
                        "DETECTION_USAGE",
                        "--outcome entries must have unique non-empty STAGE and FILE",
                    );
                    return 2;
                }
            }
            (
                detection_compare(&experiment, &map)
                    .map(|report| DetectionOutput::Comparison(Box::new(report))),
                format,
            )
        }
    };
    match result {
        Ok(output) => {
            let rendered = match output {
                DetectionOutput::Summary(summary) => {
                    render_detection_experiment_summary(format, &summary)
                }
                DetectionOutput::Outcome(outcome) => render_detection_outcome(format, &outcome),
                DetectionOutput::Comparison(report) => render_detection_comparison(format, &report),
            };
            match rendered {
                Ok(rendered) => write_rendered_output(stdout, stderr, EXIT_OK, &rendered),
                Err(error) => {
                    let _ = write_stdout_failure(stderr, &error);
                    EXIT_IO
                }
            }
        }
        Err(error) => {
            let exit_code = error.exit_code();
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            exit_code
        }
    }
}

enum DetectionOutput {
    Summary(Box<DetectionExperimentSummary>),
    Outcome(Box<DetectionOutcome>),
    Comparison(Box<DetectionComparisonReport>),
}

#[derive(Debug)]
struct CaptureReportTooLarge;

impl std::fmt::Display for CaptureReportTooLarge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("rendered capture report exceeds size limit")
    }
}

impl std::error::Error for CaptureReportTooLarge {}

fn capture_render_error_exit(error: &io::Error) -> Option<u8> {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<CaptureReportTooLarge>())
        .then_some(EXIT_CAPTURE_COMPARISON_FAILED)
}

fn run_capture_command(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    command: CaptureCommand,
) -> u8 {
    let (result, format) = match command {
        CaptureCommand::Validate { bundle, format } => (
            validate_capture_bundle_any(&bundle).map(|outcome| match outcome {
                CaptureValidationOutcome::TwoStage(report) => CaptureOutcome::Validation(report),
                CaptureValidationOutcome::MultiStage(report) => {
                    CaptureOutcome::ValidationPipeline(report)
                }
            }),
            format,
        ),
        CaptureCommand::Compare { bundle, format } => (
            compare_capture_bundle(&bundle).map(|report| CaptureOutcome::Compare(Box::new(report))),
            format,
        ),
        CaptureCommand::Diagnose { bundle, format } => (
            diagnose_capture_bundle(&bundle)
                .map(|report| CaptureOutcome::Diagnosis(Box::new(report))),
            format,
        ),
    };
    match result {
        Ok(outcome) => {
            let rendered = match outcome {
                CaptureOutcome::Validation(report) => {
                    render_capture_validation_report(format, &report)
                }
                CaptureOutcome::ValidationPipeline(report) => {
                    render_capture_pipeline_validation_report(format, &report)
                }
                CaptureOutcome::Compare(report) => render_capture_compare_report(format, &report),
                CaptureOutcome::Diagnosis(report) => {
                    render_capture_diagnosis_report(format, &report)
                }
            };
            match rendered {
                Ok(rendered) => write_rendered_output(stdout, stderr, EXIT_OK, &rendered),
                Err(error) => {
                    if let Some(exit_code) = capture_render_error_exit(&error) {
                        let _ = write_validation_error(
                            stderr,
                            "CAPTURE_COMPARISON_FAILED",
                            &error.to_string(),
                        );
                        exit_code
                    } else {
                        let _ = write_stdout_failure(stderr, &error);
                        EXIT_IO
                    }
                }
            }
        }
        Err(error) => {
            let exit_code = error.exit_code();
            let _ = write_validation_error(stderr, error.code(), &error.to_string());
            exit_code
        }
    }
}

enum CaptureOutcome {
    Validation(Box<CaptureValidationReport>),
    ValidationPipeline(Box<CapturePipelineValidationReport>),
    Compare(Box<CaptureCompareReport>),
    Diagnosis(Box<CaptureDiagnosisReport>),
}

fn render_capture_stage_summary_text(
    rendered: &mut String,
    label: &str,
    stage: &crate::capture::CaptureStageSummary,
) -> io::Result<()> {
    use std::fmt::Write as _;
    writeln!(rendered, "{label}:").map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  stage_id: {}",
        sanitize_report_text(&stage.stage_id)
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  ingestion_id: {}",
        sanitize_report_text(&stage.ingestion_id)
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  verification_level: {}",
        sanitize_report_text(&stage.verification_level)
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  ingestion_state: {}",
        sanitize_report_text(&stage.ingestion_state)
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  source_contract: {}",
        stage
            .source_contract
            .as_deref()
            .map(sanitize_report_text)
            .as_deref()
            .unwrap_or("none")
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  full_source_hash: {}",
        stage
            .full_source_hash
            .as_deref()
            .map(sanitize_report_text)
            .as_deref()
            .unwrap_or("none")
    )
    .map_err(io::Error::other)?;
    writeln!(
        rendered,
        "  input_evidence_hash: {}",
        sanitize_report_text(&stage.input_evidence_hash)
    )
    .map_err(io::Error::other)?;
    writeln!(rendered, "  total_bytes: {}", stage.total_bytes).map_err(io::Error::other)?;
    writeln!(rendered, "  record_count: {}", stage.record_count).map_err(io::Error::other)?;
    writeln!(rendered, "  empty_line_count: {}", stage.empty_line_count)
        .map_err(io::Error::other)?;
    Ok(())
}

fn render_capture_limits(rendered: &mut String, limitations: &[String]) -> io::Result<()> {
    use std::fmt::Write as _;
    writeln!(rendered, "limitations:").map_err(io::Error::other)?;
    for limitation in limitations {
        writeln!(rendered, "  - {}", sanitize_report_text(limitation)).map_err(io::Error::other)?;
    }
    Ok(())
}

fn render_capture_validation_report(
    format: OutputFormat,
    report: &CaptureValidationReport,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", report.report_contract)
                .map_err(io::Error::other)?;
            writeln!(rendered, "status: {}", sanitize_report_text(&report.status))
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_id: {}",
                sanitize_report_text(&report.bundle_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_hash: {}",
                sanitize_report_text(&report.bundle_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "contract_version: {}",
                sanitize_report_text(&report.contract_version)
            )
            .map_err(io::Error::other)?;
            render_capture_stage_summary_text(&mut rendered, "stage_a", &report.stage_a)?;
            render_capture_stage_summary_text(&mut rendered, "stage_b", &report.stage_b)?;
            writeln!(rendered, "link_declarations: {}", report.link_declarations)
                .map_err(io::Error::other)?;
            writeln!(rendered, "unique_link_keys: {}", report.unique_link_keys)
                .map_err(io::Error::other)?;
            writeln!(rendered, "unambiguous_links: {}", report.unambiguous_links)
                .map_err(io::Error::other)?;
            writeln!(rendered, "ambiguous_links: {}", report.ambiguous_links)
                .map_err(io::Error::other)?;
            writeln!(rendered, "rule_count: {}", report.rule_count).map_err(io::Error::other)?;
            render_capture_limits(&mut rendered, &report.limitations)?;
            if rendered.len() > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(rendered)
        }
    }
}

fn render_capture_pipeline_validation_report(
    format: OutputFormat,
    report: &CapturePipelineValidationReport,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            if rendered.len() + 1 > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(format!("{rendered}\n"))
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", report.report_contract)
                .map_err(io::Error::other)?;
            writeln!(rendered, "status: {}", sanitize_report_text(&report.status))
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_id: {}",
                sanitize_report_text(&report.bundle_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_hash: {}",
                sanitize_report_text(&report.bundle_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_id: {}",
                sanitize_report_text(&report.pipeline_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "contract_version: {}",
                sanitize_report_text(&report.contract_version)
            )
            .map_err(io::Error::other)?;
            for (index, stage) in report.stages.iter().enumerate() {
                render_capture_stage_summary_text(
                    &mut rendered,
                    &format!("stage[{index}]"),
                    stage,
                )?;
            }
            writeln!(rendered, "boundary_count: {}", report.boundary_count)
                .map_err(io::Error::other)?;
            writeln!(rendered, "link_declarations: {}", report.link_declarations)
                .map_err(io::Error::other)?;
            writeln!(rendered, "unique_link_keys: {}", report.unique_link_keys)
                .map_err(io::Error::other)?;
            writeln!(rendered, "unambiguous_links: {}", report.unambiguous_links)
                .map_err(io::Error::other)?;
            writeln!(rendered, "ambiguous_links: {}", report.ambiguous_links)
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "explicit_duplication_groups: {}",
                report.explicit_duplication_groups
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "duplicated_target_records: {}",
                report.duplicated_target_records
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "rule_count: {}", report.rule_count).map_err(io::Error::other)?;
            render_capture_limits(&mut rendered, &report.limitations)?;
            if rendered.len() > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(rendered)
        }
    }
}

fn append_capture_status_counts(
    rendered: &mut String,
    label: &str,
    counts: &crate::capture::CapturePipelineRecordStatusCounts,
) -> io::Result<()> {
    use std::fmt::Write as _;
    writeln!(
        rendered,
        "    {label}: matched_unchanged={} matched_representation_only={} matched_expected_change={} matched_unexpected_change={} matched_unknown={} unsupported={} unlinked={} ambiguous={} explicit_duplication_source={}",
        counts.matched_unchanged,
        counts.matched_representation_only,
        counts.matched_expected_change,
        counts.matched_unexpected_change,
        counts.matched_unknown,
        counts.unsupported,
        counts.unlinked,
        counts.ambiguous,
        counts.explicit_duplication_source,
    )
    .map_err(io::Error::other)
}

fn append_capture_contract_counts(
    rendered: &mut String,
    label: &str,
    counts: &crate::capture::CaptureContractStatusCounts,
) -> io::Result<()> {
    use std::fmt::Write as _;
    writeln!(
        rendered,
        "    {label}: declared_and_satisfied={} declared_but_violated={} undeclared_change={} unknown={} unsupported={}",
        counts.declared_and_satisfied,
        counts.declared_but_violated,
        counts.undeclared_change,
        counts.unknown,
        counts.unsupported,
    )
    .map_err(io::Error::other)
}

fn append_capture_observation(
    rendered: &mut String,
    label: &str,
    observation: Option<&crate::capture::CaptureBoundaryObservation>,
) -> io::Result<()> {
    use std::fmt::Write as _;
    match observation {
        Some(observation) => writeln!(
            rendered,
            "    {label}: boundary_id={} from_stage={} to_stage={} from_record={} to_record={} classification={} reason={}",
            sanitize_report_text(&observation.boundary_id),
            sanitize_report_text(&observation.from_stage_id),
            sanitize_report_text(&observation.to_stage_id),
            observation.from_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
            observation.to_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
            sanitize_report_text(&observation.classification),
            observation.reason_code.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
        )
        .map_err(io::Error::other),
        None => writeln!(rendered, "    {label}: none").map_err(io::Error::other),
    }
}

fn render_capture_diagnosis_report(
    format: OutputFormat,
    report: &CaptureDiagnosisReport,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            if rendered.len() + 1 > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(format!("{rendered}\n"))
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", report.report_contract)
                .map_err(io::Error::other)?;
            writeln!(rendered, "status: {}", sanitize_report_text(&report.status))
                .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_id: {}",
                sanitize_report_text(&report.bundle_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "bundle_hash: {}",
                sanitize_report_text(&report.bundle_hash)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "pipeline_id: {}",
                sanitize_report_text(&report.pipeline_id)
            )
            .map_err(io::Error::other)?;
            writeln!(
                rendered,
                "contract_version: {}",
                sanitize_report_text(&report.contract_version)
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "stages:").map_err(io::Error::other)?;
            for stage in &report.stages {
                render_capture_stage_summary_text(&mut rendered, "  stage", stage)?;
            }
            writeln!(rendered, "stage_counts:").map_err(io::Error::other)?;
            for counts in &report.stage_counts {
                writeln!(
                    rendered,
                    "  stage_id={} record_count={} empty_line_count={}",
                    sanitize_report_text(&counts.stage_id),
                    counts.record_count,
                    counts.empty_line_count
                )
                .map_err(io::Error::other)?;
                if let Some(statuses) = &counts.incoming_statuses {
                    append_capture_status_counts(&mut rendered, "incoming", statuses)?;
                }
                if let Some(statuses) = &counts.outgoing_statuses {
                    append_capture_status_counts(&mut rendered, "outgoing", statuses)?;
                }
            }
            writeln!(rendered, "boundaries:").map_err(io::Error::other)?;
            for boundary in &report.boundaries {
                writeln!(
                    rendered,
                    "  boundary_id={} from_stage={} to_stage={} contract_version={} link_declarations={} unique_link_keys={} unambiguous_links={} ambiguous_links={} explicit_duplication_groups={} duplicated_target_records={}",
                    sanitize_report_text(&boundary.boundary_id),
                    sanitize_report_text(&boundary.from_stage_id),
                    sanitize_report_text(&boundary.to_stage_id),
                    sanitize_report_text(&boundary.contract_version),
                    boundary.counts.link_declarations,
                    boundary.counts.unique_link_keys,
                    boundary.counts.unambiguous_links,
                    boundary.counts.ambiguous_links,
                    boundary.counts.explicit_duplication_groups,
                    boundary.counts.duplicated_target_records,
                )
                .map_err(io::Error::other)?;
                append_capture_status_counts(
                    &mut rendered,
                    "from_statuses",
                    &boundary.counts.from_statuses,
                )?;
                append_capture_status_counts(
                    &mut rendered,
                    "to_statuses",
                    &boundary.counts.to_statuses,
                )?;
                append_capture_contract_counts(
                    &mut rendered,
                    "contract_statuses",
                    &boundary.contract_statuses,
                )?;
                writeln!(
                    rendered,
                    "    byte_comparison: linked_pairs_compared={} payload_byte_identical_pairs={} payload_byte_different_pairs={} payload_byte_difference_count={} terminator_identical_pairs={} terminator_different_pairs={} structural_equal_pairs={} structural_different_pairs={} representation_only_pairs={} structural_difference_count={} empty_line_count_equal={}",
                    boundary.byte_comparison.linked_pairs_compared,
                    boundary.byte_comparison.payload_byte_identical_pairs,
                    boundary.byte_comparison.payload_byte_different_pairs,
                    boundary.byte_comparison.payload_byte_difference_count,
                    boundary.byte_comparison.terminator_identical_pairs,
                    boundary.byte_comparison.terminator_different_pairs,
                    boundary.byte_comparison.structural_equal_pairs,
                    boundary.byte_comparison.structural_different_pairs,
                    boundary.byte_comparison.representation_only_pairs,
                    boundary.byte_comparison.structural_difference_count,
                    boundary.byte_comparison.empty_line_count_equal,
                )
                .map_err(io::Error::other)?;
            }
            let counts = &report.counts;
            writeln!(
                rendered,
                "counts: stage_count={} boundary_count={} link_declarations={} unique_link_keys={} unambiguous_links={} ambiguous_links={} explicit_duplication_groups={} duplicated_target_records={} disappearance_observations={} appearance_without_continuity_observations={} restoration_observations={} pairs_unchanged={} pairs_representation_only={} pairs_expected_change={} pairs_unexpected_change={} pairs_unknown={} pairs_unsupported={} pairs_ambiguous={}",
                counts.stage_count,
                counts.boundary_count,
                counts.link_declarations,
                counts.unique_link_keys,
                counts.unambiguous_links,
                counts.ambiguous_links,
                counts.explicit_duplication_groups,
                counts.duplicated_target_records,
                counts.disappearance_observations,
                counts.appearance_without_continuity_observations,
                counts.restoration_observations,
                counts.pairs_unchanged,
                counts.pairs_representation_only,
                counts.pairs_expected_change,
                counts.pairs_unexpected_change,
                counts.pairs_unknown,
                counts.pairs_unsupported,
                counts.pairs_ambiguous,
            )
            .map_err(io::Error::other)?;
            append_capture_contract_counts(
                &mut rendered,
                "contract_statuses",
                &counts.contract_statuses,
            )?;
            writeln!(rendered, "earliest_observed_divergence:").map_err(io::Error::other)?;
            append_capture_observation(
                &mut rendered,
                "earliest_observed_divergence",
                report.earliest_observed_divergence.as_ref(),
            )?;
            writeln!(rendered, "first_observations:").map_err(io::Error::other)?;
            append_capture_observation(
                &mut rendered,
                "expected_transformation",
                report.first_observations.expected_transformation.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "unexpected_transformation",
                report.first_observations.unexpected_transformation.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "disappearance",
                report.first_observations.disappearance.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "duplication",
                report.first_observations.duplication.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "ambiguity",
                report.first_observations.ambiguity.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "unsupported_transformation",
                report
                    .first_observations
                    .unsupported_transformation
                    .as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "unevaluable_boundary",
                report.first_observations.unevaluable_boundary.as_ref(),
            )?;
            append_capture_observation(
                &mut rendered,
                "appearance_without_continuity",
                report
                    .first_observations
                    .appearance_without_continuity
                    .as_ref(),
            )?;
            writeln!(
                rendered,
                "restoration_observations_truncated: {}",
                report.restoration_observations_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "restoration_observations:").map_err(io::Error::other)?;
            for observation in &report.restoration_observations {
                writeln!(
                    rendered,
                    "  boundary_id={} from_stage={} to_stage={} from_record={} to_record={} restored_to_stage={} first_divergence_boundary={} pointer={} pointer_truncated={} reason={}",
                    sanitize_report_text(&observation.boundary_id),
                    sanitize_report_text(&observation.from_stage_id),
                    sanitize_report_text(&observation.to_stage_id),
                    observation.from_record_index,
                    observation.to_record_index,
                    sanitize_report_text(&observation.restored_to_stage_id),
                    sanitize_report_text(&observation.first_divergence_boundary_id),
                    sanitize_report_text(&observation.pointer),
                    observation.pointer_truncated,
                    sanitize_report_text(&observation.reason_code),
                )
                .map_err(io::Error::other)?;
            }
            writeln!(
                rendered,
                "findings_truncated: {}",
                report.findings_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "findings:").map_err(io::Error::other)?;
            for finding in &report.findings {
                writeln!(
                    rendered,
                    "  boundary_id={} from_record={} to_record={} rule_id={} op={} status={} reason={} pointer={} pointer_truncated={} related_pointer={} related_pointer_truncated={} before_type={} after_type={} before_length={} after_length={}",
                    sanitize_report_text(&finding.boundary_id),
                    finding.from_record_index,
                    finding.to_record_index,
                    finding.rule_id.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    sanitize_report_text(&finding.op),
                    sanitize_report_text(&finding.status),
                    sanitize_report_text(&finding.reason_code),
                    sanitize_report_text(&finding.pointer),
                    finding.pointer_truncated,
                    finding.related_pointer.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    finding.related_pointer_truncated.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    finding.before_type.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    finding.after_type.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    finding.before_length.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    finding.after_length.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                )
                .map_err(io::Error::other)?;
            }
            writeln!(
                rendered,
                "record_details_truncated: {}",
                report.record_details_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "record_details:").map_err(io::Error::other)?;
            for detail in &report.record_details {
                writeln!(
                    rendered,
                    "  boundary_id={} classification={} from_record={} to_record={} reason={} payload_bytes_equal={} payload_byte_difference_count={} structural_equal={} structural_difference_count={} representation_only={} findings_count={}",
                    sanitize_report_text(&detail.boundary_id),
                    sanitize_report_text(&detail.classification),
                    detail.from_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.to_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.reason_code.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    detail.payload_bytes_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.payload_byte_difference_count.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.structural_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.structural_difference_count.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.representation_only.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.findings_count,
                )
                .map_err(io::Error::other)?;
            }
            render_capture_limits(&mut rendered, &report.limitations)?;
            if rendered.len() > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(rendered)
        }
    }
}

fn render_capture_compare_report(
    format: OutputFormat,
    report: &CaptureCompareReport,
) -> io::Result<String> {
    use std::fmt::Write as _;
    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(rendered, "report_contract: {}", report.report_contract)
                .map_err(io::Error::other)?;
            writeln!(rendered, "status: {}", sanitize_report_text(&report.status))
                .map_err(io::Error::other)?;
            for (label, value) in [
                ("bundle_id", report.bundle_id.as_str()),
                ("bundle_hash", report.bundle_hash.as_str()),
                ("contract_version", report.contract_version.as_str()),
            ] {
                writeln!(rendered, "{label}: {}", sanitize_report_text(value))
                    .map_err(io::Error::other)?;
            }
            render_capture_stage_summary_text(&mut rendered, "stage_a", &report.stage_a)?;
            render_capture_stage_summary_text(&mut rendered, "stage_b", &report.stage_b)?;
            writeln!(rendered, "counts:").map_err(io::Error::other)?;
            for (label, value) in [
                ("link_declarations", report.counts.link_declarations),
                ("unique_link_keys", report.counts.unique_link_keys),
                ("unambiguous_links", report.counts.unambiguous_links),
                ("ambiguous_links", report.counts.ambiguous_links),
            ] {
                writeln!(rendered, "  {label}: {value}").map_err(io::Error::other)?;
            }
            for (label, counts) in [
                ("stage_a_statuses", &report.counts.stage_a_statuses),
                ("stage_b_statuses", &report.counts.stage_b_statuses),
            ] {
                writeln!(rendered, "  {label}:").map_err(io::Error::other)?;
                for (status, value) in [
                    ("matched_unchanged", counts.matched_unchanged),
                    (
                        "matched_representation_only",
                        counts.matched_representation_only,
                    ),
                    ("matched_expected_change", counts.matched_expected_change),
                    (
                        "matched_unexpected_change",
                        counts.matched_unexpected_change,
                    ),
                    ("matched_unknown", counts.matched_unknown),
                    ("unsupported", counts.unsupported),
                    ("unlinked_stage_a", counts.unlinked_stage_a),
                    ("unlinked_stage_b", counts.unlinked_stage_b),
                    ("ambiguous", counts.ambiguous),
                ] {
                    writeln!(rendered, "    {status}: {value}").map_err(io::Error::other)?;
                }
            }
            writeln!(rendered, "byte_comparison:").map_err(io::Error::other)?;
            for (label, value) in [
                (
                    "linked_pairs_compared",
                    report.byte_comparison.linked_pairs_compared,
                ),
                (
                    "payload_byte_identical_pairs",
                    report.byte_comparison.payload_byte_identical_pairs,
                ),
                (
                    "payload_byte_different_pairs",
                    report.byte_comparison.payload_byte_different_pairs,
                ),
                (
                    "payload_byte_difference_count",
                    report.byte_comparison.payload_byte_difference_count,
                ),
                (
                    "terminator_identical_pairs",
                    report.byte_comparison.terminator_identical_pairs,
                ),
                (
                    "terminator_different_pairs",
                    report.byte_comparison.terminator_different_pairs,
                ),
                (
                    "structural_equal_pairs",
                    report.byte_comparison.structural_equal_pairs,
                ),
                (
                    "structural_different_pairs",
                    report.byte_comparison.structural_different_pairs,
                ),
                (
                    "representation_only_pairs",
                    report.byte_comparison.representation_only_pairs,
                ),
                (
                    "structural_difference_count",
                    report.byte_comparison.structural_difference_count,
                ),
            ] {
                writeln!(rendered, "  {label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(
                rendered,
                "  empty_line_count_equal: {}",
                report.byte_comparison.empty_line_count_equal
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "contract_statuses:").map_err(io::Error::other)?;
            for (label, value) in [
                (
                    "declared_and_satisfied",
                    report.contract_statuses.declared_and_satisfied,
                ),
                (
                    "declared_but_violated",
                    report.contract_statuses.declared_but_violated,
                ),
                (
                    "undeclared_change",
                    report.contract_statuses.undeclared_change,
                ),
                ("unknown", report.contract_statuses.unknown),
                ("unsupported", report.contract_statuses.unsupported),
            ] {
                writeln!(rendered, "  {label}: {value}").map_err(io::Error::other)?;
            }
            writeln!(rendered, "earliest_observed_boundary:").map_err(io::Error::other)?;
            if let Some(boundary) = &report.earliest_observed_boundary {
                writeln!(
                    rendered,
                    "  boundary: {}",
                    sanitize_report_text(&boundary.boundary)
                )
                .map_err(io::Error::other)?;
                writeln!(
                    rendered,
                    "  stage_a_record_index: {}",
                    boundary.stage_a_record_index
                )
                .map_err(io::Error::other)?;
                writeln!(
                    rendered,
                    "  stage_b_record_index: {}",
                    boundary.stage_b_record_index
                )
                .map_err(io::Error::other)?;
                writeln!(
                    rendered,
                    "  classification: {}",
                    sanitize_report_text(&boundary.classification)
                )
                .map_err(io::Error::other)?;
            } else {
                writeln!(rendered, "  (none)").map_err(io::Error::other)?;
            }
            writeln!(
                rendered,
                "findings_truncated: {}",
                report.findings_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "findings:").map_err(io::Error::other)?;
            for finding in &report.findings {
                writeln!(
                    rendered,
                    "  - a={} b={} rule={} op={} status={} reason={} pointer={}{} related_pointer={} before_type={} after_type={} before_length={} after_length={}",
                    finding.stage_a_record_index,
                    finding.stage_b_record_index,
                    finding.rule_id.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    sanitize_report_text(&finding.op),
                    sanitize_report_text(&finding.status),
                    sanitize_report_text(&finding.reason_code),
                    sanitize_report_text(&finding.pointer),
                    if finding.pointer_truncated { " (truncated)" } else { "" },
                    finding.related_pointer.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    finding.before_type.as_deref().unwrap_or("none"),
                    finding.after_type.as_deref().unwrap_or("none"),
                    finding.before_length.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    finding.after_length.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                )
                .map_err(io::Error::other)?;
            }
            writeln!(
                rendered,
                "record_details_truncated: {}",
                report.record_details_truncated
            )
            .map_err(io::Error::other)?;
            writeln!(rendered, "record_details:").map_err(io::Error::other)?;
            for detail in &report.record_details {
                writeln!(
                    rendered,
                    "  - classification={} a={} b={} reason={} payload_bytes_equal={} payload_byte_difference_count={} structural_equal={} structural_difference_count={} representation_only={} findings_count={}",
                    sanitize_report_text(&detail.classification),
                    detail.stage_a_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.stage_b_record_index.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.reason_code.as_deref().map(sanitize_report_text).as_deref().unwrap_or("none"),
                    detail.payload_bytes_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.payload_byte_difference_count.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.structural_equal.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.structural_difference_count.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.representation_only.map(|v| v.to_string()).as_deref().unwrap_or("none"),
                    detail.findings_count,
                )
                .map_err(io::Error::other)?;
            }
            render_capture_limits(&mut rendered, &report.limitations)?;
            if rendered.len() > crate::capture::MAX_CAPTURE_REPORT_BYTES {
                return Err(io::Error::other(CaptureReportTooLarge));
            }
            Ok(rendered)
        }
    }
}

fn write_rendered_output(
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    exit_code: u8,
    rendered: &str,
) -> u8 {
    match stdout
        .write_all(rendered.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => exit_code,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => exit_code,
        Err(error) => {
            let _ = write_stdout_failure(stderr, &error);
            EXIT_IO
        }
    }
}

#[derive(Serialize)]
struct StoredIngestJson<'a> {
    ingestion_id: &'a str,
    resumed: bool,
    status: IngestStatus,
    records_found: u64,
    records_valid: u64,
    records_invalid: u64,
    empty_lines: u64,
    bytes_processed: u64,
    issues: &'a [IngestIssue],
    checkpoint: &'a CheckpointView,
}

fn render_store_ingest(format: OutputFormat, outcome: &StoreIngestOutcome) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let document = StoredIngestJson {
                ingestion_id: &outcome.ingestion_id,
                resumed: outcome.resumed,
                status: outcome.report.status,
                records_found: outcome.report.records_found,
                records_valid: outcome.report.records_valid,
                records_invalid: outcome.report.records_invalid,
                empty_lines: outcome.report.empty_lines,
                bytes_processed: outcome.report.bytes_processed,
                issues: &outcome.report.issues,
                checkpoint: &outcome.checkpoint,
            };
            let mut rendered = serde_json::to_string(&document).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let status = match outcome.report.status {
                IngestStatus::Complete => "complete",
                IngestStatus::Failed => "failed",
            };
            let mut rendered = String::new();
            writeln!(&mut rendered, "ingestion_id: {}", outcome.ingestion_id)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "resumed: {}", outcome.resumed).map_err(io::Error::other)?;
            writeln!(&mut rendered, "status: {status}").map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "records_found: {}",
                outcome.report.records_found
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "records_valid: {}",
                outcome.report.records_valid
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "records_invalid: {}",
                outcome.report.records_invalid
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "empty_lines: {}", outcome.report.empty_lines)
                .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "bytes_processed: {}",
                outcome.report.bytes_processed
            )
            .map_err(io::Error::other)?;
            for issue in &outcome.report.issues {
                push_issue_text(&mut rendered, issue)?;
            }
            writeln!(
                &mut rendered,
                "checkpoint_next_offset: {}",
                outcome.checkpoint.next_offset
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_next_line_number: {}",
                outcome.checkpoint.next_line_number
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_record_count: {}",
                outcome.checkpoint.record_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_empty_line_count: {}",
                outcome.checkpoint.empty_line_count
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_complete: {}",
                outcome.checkpoint.complete
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_prefix_hash: {}",
                outcome.checkpoint.prefix_hash
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "checkpoint_last_record_hash: {}",
                outcome
                    .checkpoint
                    .last_record_hash
                    .as_deref()
                    .unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            Ok(rendered)
        }
    }
}

fn render_inspection(format: OutputFormat, inspection: &StoreInspection) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(inspection).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let mut rendered = String::new();
            writeln!(
                &mut rendered,
                "schema_version: {}",
                inspection.schema_version
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "hash_contract: {}", inspection.hash_contract)
                .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "hash_algorithm: {}",
                inspection.hash_algorithm
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "ingestions: {}", inspection.ingestions.len())
                .map_err(io::Error::other)?;
            for item in &inspection.ingestions {
                writeln!(&mut rendered, "ingestion: {}", item.ingestion_id)
                    .map_err(io::Error::other)?;
                writeln!(&mut rendered, "dataset_path: {}", item.dataset_path)
                    .map_err(io::Error::other)?;
                let state = match item.state {
                    crate::store::IngestionState::InProgress => "in_progress",
                    crate::store::IngestionState::Complete => "complete",
                    crate::store::IngestionState::Failed => "failed",
                };
                writeln!(&mut rendered, "state: {state}").map_err(io::Error::other)?;
                writeln!(&mut rendered, "complete: {}", item.complete).map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "initial_source_size: {}",
                    item.initial_source_size
                )
                .map_err(io::Error::other)?;
                writeln!(&mut rendered, "max_file_bytes: {}", item.max_file_bytes)
                    .map_err(io::Error::other)?;
                writeln!(&mut rendered, "max_record_bytes: {}", item.max_record_bytes)
                    .map_err(io::Error::other)?;
                writeln!(&mut rendered, "max_records: {}", item.max_records)
                    .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "failure_code: {}",
                    item.failure_code.as_deref().unwrap_or("none")
                )
                .map_err(io::Error::other)?;
                writeln!(
                    &mut rendered,
                    "failure_message: {}",
                    item.failure_message.as_deref().unwrap_or("none")
                )
                .map_err(io::Error::other)?;
                writeln!(&mut rendered, "records_valid: {}", item.records_valid)
                    .map_err(io::Error::other)?;
                writeln!(&mut rendered, "records_invalid: {}", item.records_invalid)
                    .map_err(io::Error::other)?;
                writeln!(&mut rendered, "empty_lines: {}", item.empty_lines)
                    .map_err(io::Error::other)?;
                if let Some(cp) = &item.checkpoint {
                    writeln!(&mut rendered, "checkpoint_next_offset: {}", cp.next_offset)
                        .map_err(io::Error::other)?;
                    writeln!(
                        &mut rendered,
                        "checkpoint_next_line_number: {}",
                        cp.next_line_number
                    )
                    .map_err(io::Error::other)?;
                    writeln!(
                        &mut rendered,
                        "checkpoint_record_count: {}",
                        cp.record_count
                    )
                    .map_err(io::Error::other)?;
                    writeln!(
                        &mut rendered,
                        "checkpoint_empty_line_count: {}",
                        cp.empty_line_count
                    )
                    .map_err(io::Error::other)?;
                    writeln!(&mut rendered, "checkpoint_prefix_hash: {}", cp.prefix_hash)
                        .map_err(io::Error::other)?;
                    writeln!(
                        &mut rendered,
                        "checkpoint_last_record_hash: {}",
                        cp.last_record_hash.as_deref().unwrap_or("none")
                    )
                    .map_err(io::Error::other)?;
                } else {
                    writeln!(&mut rendered, "checkpoint: none").map_err(io::Error::other)?;
                }
            }
            Ok(rendered)
        }
    }
}

fn render_verify_report(format: OutputFormat, report: &VerifyReport) -> io::Result<String> {
    use std::fmt::Write as _;

    match format {
        OutputFormat::Json => {
            let mut rendered = serde_json::to_string(report).map_err(io::Error::other)?;
            rendered.push('\n');
            Ok(rendered)
        }
        OutputFormat::Text => {
            let status = match report.status {
                crate::store::VerifyStatus::Intact => "intact",
                crate::store::VerifyStatus::Corrupt => "corrupt",
                crate::store::VerifyStatus::MetadataInconsistent => "metadata_inconsistent",
                crate::store::VerifyStatus::CheckpointInvalid => "checkpoint_invalid",
                crate::store::VerifyStatus::IncompatibleVersion => "incompatible_version",
                crate::store::VerifyStatus::MigrationRequired => "migration_required",
                crate::store::VerifyStatus::StorageAccessError => "storage_access_error",
            };
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {status}").map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "schema_version: {}",
                report.schema_version.as_deref().unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "hash_contract: {}",
                report.hash_contract.as_deref().unwrap_or("none")
            )
            .map_err(io::Error::other)?;
            writeln!(
                &mut rendered,
                "ingestions_checked: {}",
                report.ingestions_checked
            )
            .map_err(io::Error::other)?;
            writeln!(&mut rendered, "records_checked: {}", report.records_checked)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "issues: {}", report.issues.len()).map_err(io::Error::other)?;
            for issue in &report.issues {
                writeln!(
                    &mut rendered,
                    "issue: {} ingestion={} message={}",
                    issue.code,
                    issue.ingestion_id.as_deref().unwrap_or("none"),
                    issue.message
                )
                .map_err(io::Error::other)?;
            }
            Ok(rendered)
        }
    }
}

fn push_issue_text(rendered: &mut String, issue: &IngestIssue) -> io::Result<()> {
    use std::fmt::Write as _;

    let terminator = issue.terminator.map_or("NONE", Terminator::as_str);
    let next_offset = issue
        .next_offset
        .map_or_else(|| "none".to_owned(), |value| value.to_string());
    writeln!(
        rendered,
        "issue: {} record={} line={} payload_start={} payload_len={} terminator={} terminator_len={} next_offset={} message={}",
        issue.code.as_str(),
        issue.record_index,
        issue.line_number,
        issue.payload_start,
        issue.payload_len,
        terminator,
        issue.terminator_len,
        next_offset,
        issue.message
    )
    .map_err(io::Error::other)
}

fn write_ingest_report(
    stdout: &mut impl Write,
    format: OutputFormat,
    report: &IngestReport,
) -> io::Result<()> {
    use std::fmt::Write as _;

    let rendered = match format {
        OutputFormat::Json => {
            let line = serde_json::to_string(report).map_err(io::Error::other)?;
            format!("{line}\n")
        }
        OutputFormat::Text => {
            let status = match report.status {
                IngestStatus::Complete => "complete",
                IngestStatus::Failed => "failed",
            };
            let mut rendered = String::new();
            writeln!(&mut rendered, "status: {status}").map_err(io::Error::other)?;
            writeln!(&mut rendered, "records_found: {}", report.records_found)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "records_valid: {}", report.records_valid)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "records_invalid: {}", report.records_invalid)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "empty_lines: {}", report.empty_lines)
                .map_err(io::Error::other)?;
            writeln!(&mut rendered, "bytes_processed: {}", report.bytes_processed)
                .map_err(io::Error::other)?;
            for issue in &report.issues {
                let terminator = issue.terminator.map_or("NONE", Terminator::as_str);
                let next_offset = issue
                    .next_offset
                    .map_or_else(|| "none".to_owned(), |value| value.to_string());
                writeln!(
                    &mut rendered,
                    "issue: {} record={} line={} payload_start={} payload_len={} terminator={} terminator_len={} next_offset={} message={}",
                    issue.code.as_str(),
                    issue.record_index,
                    issue.line_number,
                    issue.payload_start,
                    issue.payload_len,
                    terminator,
                    issue.terminator_len,
                    next_offset,
                    issue.message
                )
                .map_err(io::Error::other)?;
            }
            rendered
        }
    };
    stdout.write_all(rendered.as_bytes())?;
    stdout.flush()
}

fn write_success(
    stdout: &mut impl Write,
    document: &crate::validation::ValidDocument,
) -> io::Result<()> {
    writeln!(
        stdout,
        "OK {} {}",
        document.kind(),
        document.schema_version()
    )?;
    stdout.flush()
}

fn write_validation_error(stderr: &mut impl Write, code: &str, message: &str) -> io::Result<()> {
    writeln!(
        stderr,
        "error[{}]: {}",
        sanitize_report_text(code),
        sanitize_report_text(message)
    )?;
    stderr.flush()
}

fn write_stdout_failure(stderr: &mut impl Write, error: &io::Error) -> io::Result<()> {
    write_validation_error(
        stderr,
        crate::validation::ErrorKind::Io.code(),
        &format!("failed to write stdout: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter {
        kind: io::ErrorKind,
    }

    impl FailingWriter {
        fn new(kind: io::ErrorKind) -> Self {
            Self { kind }
        }
    }

    impl Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(self.kind, "simulated write failure"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(self.kind, "simulated flush failure"))
        }
    }

    #[test]
    fn success_writer_broken_pipe_is_not_an_error() {
        let mut stdout = FailingWriter::new(io::ErrorKind::BrokenPipe);
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            ["aegis", "validate", "fixtures/valid/event-minimal.json"],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_OK);
        assert!(stderr.is_empty());
    }

    #[test]
    fn success_writer_failure_reports_io_error() {
        let mut stdout = FailingWriter::new(io::ErrorKind::StorageFull);
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            ["aegis", "validate", "fixtures/valid/event-minimal.json"],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_IO);
        assert!(String::from_utf8_lossy(&stderr).contains("error[IO_ERROR]"));
    }

    #[test]
    fn stderr_failure_preserves_validation_exit_code() {
        let mut stdout = Vec::new();
        let mut stderr = FailingWriter::new(io::ErrorKind::StorageFull);
        let code = run_from_with_io(
            ["aegis", "validate", "fixtures/invalid/syntax.json"],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, crate::validation::EXIT_SYNTAX);
    }

    struct BoundedWriter {
        bytes: Vec<u8>,
        limit: usize,
    }

    impl Write for BoundedWriter {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if self.bytes.len() + buffer.len() > self.limit {
                return Err(io::Error::new(
                    io::ErrorKind::StorageFull,
                    "simulated bounded write failure",
                ));
            }
            self.bytes.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn ingest_success_broken_pipe_is_exit_zero() {
        let mut stdout = FailingWriter::new(io::ErrorKind::BrokenPipe);
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            [
                "aegis",
                "ingest",
                "--root",
                "fixtures/ingest",
                "--format",
                "json",
                "sample.jsonl",
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_OK);
        assert!(stderr.is_empty());
    }

    #[test]
    fn ingest_storage_full_reports_io_error_and_no_success_output() {
        let mut stdout = FailingWriter::new(io::ErrorKind::StorageFull);
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            [
                "aegis",
                "ingest",
                "--root",
                "fixtures/ingest",
                "sample.jsonl",
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_IO);
        assert!(String::from_utf8_lossy(&stderr).contains("error[IO_ERROR]"));
        assert!(!String::from_utf8_lossy(&stderr).contains("status: complete"));
    }

    #[test]
    fn ingest_failure_exit_is_preserved_when_stdout_is_broken() {
        let dir = tempfile::tempdir().expect("tempdir");
        let duplicate = dir.path().join("duplicate.jsonl");
        std::fs::write(&duplicate, b"{\"a\":1,\"a\":2}\n").expect("dataset");
        let root = dir.path().to_str().expect("utf8 root");
        let mut stdout = FailingWriter::new(io::ErrorKind::BrokenPipe);
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            [
                "aegis",
                "ingest",
                "--root",
                root,
                "--format",
                "json",
                "duplicate.jsonl",
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, crate::validation::EXIT_DUPLICATE_KEY);
        assert!(stderr.is_empty());
    }

    #[test]
    fn ingest_stderr_failure_preserves_path_error_exit() {
        let mut stdout = Vec::new();
        let mut stderr = FailingWriter::new(io::ErrorKind::BrokenPipe);
        let code = run_from_with_io(
            [
                "aegis",
                "ingest",
                "--root",
                "fixtures/ingest",
                "missing.jsonl",
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_IO);
        assert!(stdout.is_empty());
    }

    #[test]
    fn ingest_report_is_rendered_before_a_single_write_attempt() {
        let mut stdout = BoundedWriter {
            bytes: Vec::new(),
            limit: 30,
        };
        let mut stderr = Vec::new();
        let code = run_from_with_io(
            [
                "aegis",
                "ingest",
                "--root",
                "fixtures/ingest",
                "sample.jsonl",
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_IO);
        assert!(
            stdout.bytes.is_empty(),
            "a failed report write must not leave a partial success line: {:?}",
            String::from_utf8_lossy(&stdout.bytes)
        );
        assert!(String::from_utf8_lossy(&stderr).contains("error[IO_ERROR]"));
    }

    #[test]
    fn capture_text_report_cap_maps_to_exit_33() {
        let report = CaptureCompareReport {
            report_contract: "aegis.capture.report/v1".to_owned(),
            status: "compared".to_owned(),
            bundle_id: "bnd_00000000000000000000000000000000".to_owned(),
            bundle_hash: "blake3:00".to_owned(),
            contract_version: "aegis.capture.contract/v1".to_owned(),
            stage_a: crate::capture::CaptureStageSummary {
                stage_id: "a".to_owned(),
                ingestion_id: "ing_00000000000000000000000000000000".to_owned(),
                verification_level: "modern_source_verified".to_owned(),
                ingestion_state: "complete".to_owned(),
                source_contract: Some("aegis.source.v1".to_owned()),
                full_source_hash: None,
                input_evidence_hash: "blake3:00".to_owned(),
                total_bytes: 0,
                record_count: 0,
                empty_line_count: 0,
            },
            stage_b: crate::capture::CaptureStageSummary {
                stage_id: "b".to_owned(),
                ingestion_id: "ing_11111111111111111111111111111111".to_owned(),
                verification_level: "modern_source_verified".to_owned(),
                ingestion_state: "complete".to_owned(),
                source_contract: Some("aegis.source.v1".to_owned()),
                full_source_hash: None,
                input_evidence_hash: "blake3:00".to_owned(),
                total_bytes: 0,
                record_count: 0,
                empty_line_count: 0,
            },
            counts: crate::capture::CaptureCounts {
                link_declarations: 0,
                unique_link_keys: 0,
                unambiguous_links: 0,
                ambiguous_links: 0,
                stage_a_statuses: Default::default(),
                stage_b_statuses: Default::default(),
            },
            byte_comparison: Default::default(),
            contract_statuses: Default::default(),
            earliest_observed_boundary: None,
            findings: Vec::new(),
            findings_truncated: false,
            record_details: Vec::new(),
            record_details_truncated: false,
            limitations: vec!["x".repeat(512); 10_000],
        };
        let error = render_capture_compare_report(OutputFormat::Text, &report)
            .expect_err("text report cap must fail");
        assert_eq!(
            capture_render_error_exit(&error),
            Some(EXIT_CAPTURE_COMPARISON_FAILED)
        );
    }
}
