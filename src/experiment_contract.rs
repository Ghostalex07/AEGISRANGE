use crate::hashing::{experiment_definition_hash, experiment_id};
use crate::replay_manifest::push_json_string;
use crate::validation::EXIT_EXPERIMENT_DEFINITION_INVALID;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const EXPERIMENT_SCHEMA_VERSION: &str = "aegis.experiment/v0.2";
pub const TRANSFORM_CONTRACT: &str = "aegis.transform.v1";
pub const CANONICAL_JSON_CONTRACT: &str = "aegis.canonical-json.v1";
pub const MAX_EXPERIMENT_DEFINITION_BYTES: usize = 65_536;
pub const MAX_TRANSFORMATIONS: usize = 64;
pub const MAX_JSON_DEPTH: usize = 127;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_DESCRIPTION_CHARS: usize = 2_000;
pub const MAX_TRANSFORM_ID_CHARS: usize = 64;
pub const MAX_POINTER_BYTES: usize = 1_024;
pub const MAX_SEED: u64 = 9_007_199_254_740_991;
pub const MAX_OUTPUT_BYTES: u64 = 268_435_456;
pub const MAX_OUTPUT_RECORDS: u64 = 100_000;
pub const MAX_OUTPUT_RECORD_BYTES: u64 = 1_048_576;

const CODE_FILE_NOT_FOUND: &str = "FILE_NOT_FOUND";
const CODE_IO_ERROR: &str = "IO_ERROR";
const CODE_BODY_TOO_LARGE: &str = "EXPERIMENT_BODY_TOO_LARGE";
const CODE_UTF8_INVALID: &str = "EXPERIMENT_UTF8_INVALID";
const CODE_SYNTAX_ERROR: &str = "EXPERIMENT_SYNTAX_ERROR";
const CODE_DUPLICATE_KEY: &str = "EXPERIMENT_DUPLICATE_KEY";
const CODE_RESOURCE_LIMIT: &str = "EXPERIMENT_RESOURCE_LIMIT";
const CODE_ROOT_INVALID: &str = "EXPERIMENT_ROOT_INVALID";
const CODE_FIELD_MISSING: &str = "EXPERIMENT_FIELD_MISSING";
const CODE_FIELD_UNKNOWN: &str = "EXPERIMENT_FIELD_UNKNOWN";
const CODE_FIELD_INVALID: &str = "EXPERIMENT_FIELD_INVALID";
const CODE_UNSUPPORTED_SCHEMA: &str = "UNSUPPORTED_EXPERIMENT_SCHEMA";
const CODE_UNSUPPORTED_TRANSFORM_CONTRACT: &str = "UNSUPPORTED_TRANSFORM_CONTRACT";
const CODE_LIMIT_EXCEEDED: &str = "EXPERIMENT_LIMIT_EXCEEDED";
const CODE_NUMBER_OUT_OF_RANGE: &str = "EXPERIMENT_NUMBER_OUT_OF_RANGE";
const CODE_INVALID_TRANSFORM_ID: &str = "INVALID_TRANSFORM_ID";
const CODE_DUPLICATE_TRANSFORM_ID: &str = "DUPLICATE_TRANSFORM_ID";
const CODE_UNKNOWN_TRANSFORM_OP: &str = "UNKNOWN_TRANSFORM_OP";
const CODE_INVALID_SELECTOR: &str = "INVALID_SELECTOR";
const CODE_INVALID_JSON_POINTER: &str = "INVALID_JSON_POINTER";
const CODE_INVALID_TRANSFORM_PARAMETER: &str = "INVALID_TRANSFORM_PARAMETER";

const ROOT_FIELDS: [&str; 8] = [
    "description",
    "limits",
    "schema_version",
    "seed",
    "source",
    "title",
    "transform_contract",
    "transformations",
];
const SOURCE_FIELDS: [&str; 1] = ["ingestion_id"];
const LIMITS_FIELDS: [&str; 3] = [
    "max_output_bytes",
    "max_output_record_bytes",
    "max_output_records",
];
const ALL_SELECTOR_FIELDS: [&str; 1] = ["kind"];
const INDICES_SELECTOR_FIELDS: [&str; 2] = ["indices", "kind"];
const SAMPLE_SELECTOR_FIELDS: [&str; 2] = ["count", "kind"];

#[derive(Debug, thiserror::Error)]
pub enum ExperimentDefinitionError {
    #[error("file not found: {path}")]
    FileNotFound { path: String },
    #[error("I/O error for {path}: {message}")]
    Io { path: String, message: String },
    #[error("{message}")]
    Invalid { code: &'static str, message: String },
}

impl ExperimentDefinitionError {
    pub fn code(&self) -> &str {
        match self {
            Self::FileNotFound { .. } => CODE_FILE_NOT_FOUND,
            Self::Io { .. } => CODE_IO_ERROR,
            Self::Invalid { code, .. } => code,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::FileNotFound { .. } | Self::Io { .. } => crate::validation::EXIT_IO,
            Self::Invalid { .. } => EXIT_EXPERIMENT_DEFINITION_INVALID,
        }
    }

    fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid {
            code,
            message: message.into(),
        }
    }
}

fn invalid(code: &'static str, message: impl Into<String>) -> ExperimentDefinitionError {
    ExperimentDefinitionError::invalid(code, message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonNumber {
    Unsigned(u64),
    Signed(i64),
    Float { bits: u64 },
}

impl JsonNumber {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Unsigned(value) => Some(*value),
            Self::Signed(_) | Self::Float { .. } => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Signed(value) => Some(*value),
            Self::Unsigned(value) => i64::try_from(*value).ok(),
            Self::Float { .. } => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float { bits } => Some(f64::from_bits(*bits)),
            Self::Unsigned(_) | Self::Signed(_) => None,
        }
    }

    pub fn canonical_text(&self) -> Result<String, ExperimentDefinitionError> {
        match self {
            Self::Unsigned(value) => Ok(value.to_string()),
            Self::Signed(value) => Ok(value.to_string()),
            Self::Float { bits } => {
                let value = f64::from_bits(*bits);
                let number = serde_json::Number::from_f64(value).ok_or_else(|| {
                    invalid(CODE_NUMBER_OUT_OF_RANGE, "non-finite number is unsupported")
                })?;
                serde_json::to_string(&number).map_err(|_| {
                    invalid(
                        CODE_NUMBER_OUT_OF_RANGE,
                        "number cannot be serialized canonically",
                    )
                })
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(JsonNumber),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<&JsonNumber> {
        match self {
            Self::Number(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentLimits {
    pub max_output_bytes: u64,
    pub max_output_records: u64,
    pub max_output_record_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    All,
    Indices(Vec<u64>),
    Sample { count: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transformation {
    RemoveField {
        id: String,
        selector: Selector,
        pointer: String,
    },
    AddField {
        id: String,
        selector: Selector,
        pointer: String,
        value: JsonValue,
    },
    RenameField {
        id: String,
        selector: Selector,
        from: String,
        to: String,
    },
    ReplaceValue {
        id: String,
        selector: Selector,
        pointer: String,
        value: JsonValue,
    },
    TruncateString {
        id: String,
        selector: Selector,
        pointer: String,
        max_bytes: u64,
    },
    ShiftTimestamp {
        id: String,
        selector: Selector,
        pointer: String,
        delta_ms: i64,
    },
    DropRecord {
        id: String,
        selector: Selector,
    },
    DuplicateRecord {
        id: String,
        selector: Selector,
    },
    ReorderRecords {
        id: String,
        order: Vec<u64>,
    },
}

impl Transformation {
    pub fn id(&self) -> &str {
        match self {
            Self::RemoveField { id, .. }
            | Self::AddField { id, .. }
            | Self::RenameField { id, .. }
            | Self::ReplaceValue { id, .. }
            | Self::TruncateString { id, .. }
            | Self::ShiftTimestamp { id, .. }
            | Self::DropRecord { id, .. }
            | Self::DuplicateRecord { id, .. }
            | Self::ReorderRecords { id, .. } => id,
        }
    }

    pub fn op(&self) -> &'static str {
        match self {
            Self::RemoveField { .. } => "remove_field",
            Self::AddField { .. } => "add_field",
            Self::RenameField { .. } => "rename_field",
            Self::ReplaceValue { .. } => "replace_value",
            Self::TruncateString { .. } => "truncate_string",
            Self::ShiftTimestamp { .. } => "shift_timestamp",
            Self::DropRecord { .. } => "drop_record",
            Self::DuplicateRecord { .. } => "duplicate_record",
            Self::ReorderRecords { .. } => "reorder_records",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentDefinition {
    schema_version: String,
    transform_contract: String,
    title: String,
    description: Option<String>,
    seed: u64,
    source_ingestion_id: String,
    limits: ExperimentLimits,
    transformations: Vec<Transformation>,
    canonical_bytes: Vec<u8>,
    definition_hash: String,
    experiment_id: String,
}

impl ExperimentDefinition {
    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    pub fn transform_contract(&self) -> &str {
        &self.transform_contract
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn source_ingestion_id(&self) -> &str {
        &self.source_ingestion_id
    }

    pub fn limits(&self) -> ExperimentLimits {
        self.limits
    }

    pub fn transformations(&self) -> &[Transformation] {
        &self.transformations
    }

    pub fn transformation_count(&self) -> usize {
        self.transformations.len()
    }

    pub fn canonical_bytes(&self) -> &[u8] {
        &self.canonical_bytes
    }

    pub fn definition_hash(&self) -> &str {
        &self.definition_hash
    }

    pub fn experiment_id(&self) -> &str {
        &self.experiment_id
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn syntax_error(&self, message: impl Into<String>) -> ExperimentDefinitionError {
        invalid(CODE_SYNTAX_ERROR, message)
    }

    fn parse_document(&mut self) -> Result<JsonValue, ExperimentDefinitionError> {
        self.skip_whitespace();
        let value = self.parse_value(0)?;
        self.skip_whitespace();
        if self.pos != self.bytes.len() {
            return Err(self.syntax_error("unexpected trailing data after JSON value"));
        }
        Ok(value)
    }

    fn parse_value(
        &mut self,
        container_depth: usize,
    ) -> Result<JsonValue, ExperimentDefinitionError> {
        self.skip_whitespace();
        let Some(byte) = self.peek() else {
            return Err(self.syntax_error("unexpected end of JSON input"));
        };
        match byte {
            b'{' => self.parse_object(container_depth),
            b'[' => self.parse_array(container_depth),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => {
                self.parse_literal(b"true")?;
                Ok(JsonValue::Bool(true))
            }
            b'f' => {
                self.parse_literal(b"false")?;
                Ok(JsonValue::Bool(false))
            }
            b'n' => {
                self.parse_literal(b"null")?;
                Ok(JsonValue::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number().map(JsonValue::Number),
            _ => Err(self.syntax_error("invalid JSON value")),
        }
    }

    fn enter_container(&self, container_depth: usize) -> Result<usize, ExperimentDefinitionError> {
        let next = container_depth.saturating_add(1);
        if next > MAX_JSON_DEPTH {
            return Err(invalid(
                CODE_RESOURCE_LIMIT,
                format!("JSON nesting exceeds maximum depth of {MAX_JSON_DEPTH} containers"),
            ));
        }
        Ok(next)
    }

    fn parse_object(
        &mut self,
        container_depth: usize,
    ) -> Result<JsonValue, ExperimentDefinitionError> {
        let depth = self.enter_container(container_depth)?;
        self.pos += 1;
        self.skip_whitespace();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.syntax_error("expected JSON object key string"));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.syntax_error("expected ':' after JSON object key"));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            if map.insert(key, value).is_some() {
                return Err(invalid(CODE_DUPLICATE_KEY, "duplicate JSON object key"));
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.syntax_error("expected ',' or '}' in JSON object")),
            }
        }
        Ok(JsonValue::Object(map))
    }

    fn parse_array(
        &mut self,
        container_depth: usize,
    ) -> Result<JsonValue, ExperimentDefinitionError> {
        let depth = self.enter_container(container_depth)?;
        self.pos += 1;
        self.skip_whitespace();
        let mut values = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(values));
        }
        loop {
            let value = self.parse_value(depth)?;
            values.push(value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.syntax_error("expected ',' or ']' in JSON array")),
            }
        }
        Ok(JsonValue::Array(values))
    }

    fn parse_literal(&mut self, literal: &[u8]) -> Result<(), ExperimentDefinitionError> {
        if self.bytes[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(self.syntax_error("invalid JSON literal"))
        }
    }

    fn parse_string(&mut self) -> Result<String, ExperimentDefinitionError> {
        let start = self.pos;
        let Some(b'"') = self.peek() else {
            return Err(self.syntax_error("expected JSON string"));
        };
        let mut index = start + 1;
        loop {
            let Some(byte) = self.bytes.get(index).copied() else {
                return Err(self.syntax_error("unterminated JSON string"));
            };
            match byte {
                b'"' => {
                    let slice = &self.bytes[start..=index];
                    let decoded: String = serde_json::from_slice(slice)
                        .map_err(|_| self.syntax_error("invalid JSON string escape or Unicode"))?;
                    self.pos = index + 1;
                    return Ok(decoded);
                }
                b'\\' => {
                    index += 1;
                    let Some(escape) = self.bytes.get(index).copied() else {
                        return Err(self.syntax_error("unterminated JSON string escape"));
                    };
                    match escape {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                            index += 1;
                        }
                        b'u' => {
                            if index + 4 >= self.bytes.len() {
                                return Err(self.syntax_error("incomplete Unicode escape"));
                            }
                            for offset in 1..=4 {
                                if !self.bytes[index + offset].is_ascii_hexdigit() {
                                    return Err(self.syntax_error("invalid Unicode escape"));
                                }
                            }
                            index += 5;
                        }
                        _ => return Err(self.syntax_error("invalid JSON string escape")),
                    }
                }
                0x00..=0x1F => {
                    return Err(self.syntax_error("unescaped control character in JSON string"));
                }
                _ => index += 1,
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsonNumber, ExperimentDefinitionError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.syntax_error("leading zeros are not allowed in JSON numbers"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.syntax_error("invalid JSON number")),
        }
        let mut non_integer = false;
        if self.peek() == Some(b'.') {
            non_integer = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.syntax_error("invalid JSON number fraction"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            non_integer = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.syntax_error("invalid JSON number exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let token = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.syntax_error("invalid JSON number encoding"))?;
        if non_integer {
            parse_non_integer_token(token)
        } else {
            parse_integer_token(token)
        }
    }
}

fn parse_integer_token(token: &str) -> Result<JsonNumber, ExperimentDefinitionError> {
    let (negative, digits) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    let mut magnitude = 0u64;
    for byte in digits.bytes() {
        let digit = u64::from(byte - b'0');
        magnitude = magnitude
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or_else(|| {
                invalid(
                    CODE_NUMBER_OUT_OF_RANGE,
                    "integer literal is outside the supported 64-bit range",
                )
            })?;
    }
    if !negative {
        return Ok(JsonNumber::Unsigned(magnitude));
    }
    if magnitude == 0 {
        return Ok(JsonNumber::Unsigned(0));
    }
    if magnitude == (1u64 << 63) {
        return Ok(JsonNumber::Signed(i64::MIN));
    }
    if magnitude < (1u64 << 63) {
        let value = i64::try_from(magnitude)
            .map_err(|_| {
                invalid(
                    CODE_NUMBER_OUT_OF_RANGE,
                    "integer literal is outside the supported 64-bit range",
                )
            })?
            .checked_neg()
            .ok_or_else(|| {
                invalid(
                    CODE_NUMBER_OUT_OF_RANGE,
                    "integer literal is outside the supported 64-bit range",
                )
            })?;
        return Ok(JsonNumber::Signed(value));
    }
    Err(invalid(
        CODE_NUMBER_OUT_OF_RANGE,
        "integer literal is outside the supported 64-bit range",
    ))
}

fn parse_non_integer_token(token: &str) -> Result<JsonNumber, ExperimentDefinitionError> {
    let value: f64 = token.parse().map_err(|_| {
        invalid(
            CODE_NUMBER_OUT_OF_RANGE,
            "non-integer literal is outside the supported range",
        )
    })?;
    if !value.is_finite() {
        return Err(invalid(
            CODE_NUMBER_OUT_OF_RANGE,
            "non-integer literal is outside the finite binary64 range",
        ));
    }
    let mantissa = token
        .find(['e', 'E'])
        .map_or(token, |index| &token[..index]);
    let significand_nonzero = mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9'));
    if significand_nonzero && value == 0.0 {
        return Err(invalid(
            CODE_NUMBER_OUT_OF_RANGE,
            "non-integer literal underflows binary64 to zero",
        ));
    }
    let bits = if value == 0.0 {
        if token.starts_with('-') {
            (-0.0f64).to_bits()
        } else {
            0.0f64.to_bits()
        }
    } else {
        value.to_bits()
    };
    Ok(JsonNumber::Float { bits })
}

fn canonical_json_bytes(value: &JsonValue) -> Result<Vec<u8>, ExperimentDefinitionError> {
    let mut output = String::new();
    write_json_value(value, &mut output)?;
    Ok(output.into_bytes())
}

fn write_json_value(
    value: &JsonValue,
    output: &mut String,
) -> Result<(), ExperimentDefinitionError> {
    match value {
        JsonValue::Null => output.push_str("null"),
        JsonValue::Bool(true) => output.push_str("true"),
        JsonValue::Bool(false) => output.push_str("false"),
        JsonValue::Number(number) => output.push_str(&number.canonical_text()?),
        JsonValue::String(text) => push_json_string(output, text),
        JsonValue::Array(values) => {
            output.push('[');
            for (index, item) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_json_value(item, output)?;
            }
            output.push(']');
        }
        JsonValue::Object(object) => {
            output.push('{');
            for (index, (key, item)) in object.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                push_json_string(output, key);
                output.push(':');
                write_json_value(item, output)?;
            }
            output.push('}');
        }
    }
    Ok(())
}

fn display_key(key: &str) -> String {
    let mut shown = String::new();
    for character in key.chars().take(64) {
        shown.extend(character.escape_default());
    }
    if key.chars().count() > 64 {
        shown.push_str("...");
    }
    shown
}

fn reject_unknown_fields(
    object: &BTreeMap<String, JsonValue>,
    allowed: &[&str],
    context: &str,
) -> Result<(), ExperimentDefinitionError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(
                CODE_FIELD_UNKNOWN,
                format!("unknown field '{}'{context}", display_key(key)),
            ));
        }
    }
    Ok(())
}

fn require_field<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    field: &str,
    context: &str,
) -> Result<&'a JsonValue, ExperimentDefinitionError> {
    object.get(field).ok_or_else(|| {
        invalid(
            CODE_FIELD_MISSING,
            format!("missing required field '{field}'{context}"),
        )
    })
}

fn expect_string<'a>(
    value: &'a JsonValue,
    field: &str,
    context: &str,
) -> Result<&'a str, ExperimentDefinitionError> {
    value.as_str().ok_or_else(|| {
        invalid(
            CODE_FIELD_INVALID,
            format!("field '{field}'{context} must be a string"),
        )
    })
}

fn expect_unsigned_integer(
    value: &JsonValue,
    field: &str,
    context: &str,
) -> Result<u64, ExperimentDefinitionError> {
    match value {
        JsonValue::Number(number) => number.as_u64().ok_or_else(|| {
            invalid(
                CODE_FIELD_INVALID,
                format!("field '{field}'{context} must be an unsigned 64-bit integer"),
            )
        }),
        _ => Err(invalid(
            CODE_FIELD_INVALID,
            format!("field '{field}'{context} must be an unsigned 64-bit integer"),
        )),
    }
}

fn parse_title(value: &JsonValue) -> Result<String, ExperimentDefinitionError> {
    let title = expect_string(value, "title", "")?;
    let length = title.chars().count();
    if !(1..=MAX_TITLE_CHARS).contains(&length) {
        return Err(invalid(
            CODE_FIELD_INVALID,
            format!("title must contain 1..={MAX_TITLE_CHARS} Unicode scalar values"),
        ));
    }
    Ok(title.to_owned())
}

fn parse_description(value: &JsonValue) -> Result<String, ExperimentDefinitionError> {
    let description = expect_string(value, "description", "")?;
    let length = description.chars().count();
    if !(1..=MAX_DESCRIPTION_CHARS).contains(&length) {
        return Err(invalid(
            CODE_FIELD_INVALID,
            format!("description must contain 1..={MAX_DESCRIPTION_CHARS} Unicode scalar values"),
        ));
    }
    Ok(description.to_owned())
}

fn parse_seed(value: &JsonValue) -> Result<u64, ExperimentDefinitionError> {
    let seed = expect_unsigned_integer(value, "seed", "")?;
    if seed > MAX_SEED {
        return Err(invalid(
            CODE_FIELD_INVALID,
            format!("seed exceeds maximum of {MAX_SEED}"),
        ));
    }
    Ok(seed)
}

fn parse_source(value: &JsonValue) -> Result<String, ExperimentDefinitionError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(CODE_FIELD_INVALID, "field 'source' must be a JSON object"))?;
    reject_unknown_fields(object, &SOURCE_FIELDS, " in source")?;
    let ingestion_value = require_field(object, "ingestion_id", " in source")?;
    let ingestion_id = expect_string(ingestion_value, "ingestion_id", " in source")?;
    let valid = ingestion_id.strip_prefix("ing_").is_some_and(|rest| {
        rest.len() == 32
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    });
    if !valid {
        return Err(invalid(
            CODE_FIELD_INVALID,
            "source.ingestion_id must be 'ing_' followed by 32 lowercase hexadecimal characters",
        ));
    }
    Ok(ingestion_id.to_owned())
}

fn parse_limits(value: &JsonValue) -> Result<ExperimentLimits, ExperimentDefinitionError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(CODE_FIELD_INVALID, "field 'limits' must be a JSON object"))?;
    reject_unknown_fields(object, &LIMITS_FIELDS, " in limits")?;
    let max_output_bytes = expect_unsigned_integer(
        require_field(object, "max_output_bytes", " in limits")?,
        "limits.max_output_bytes",
        "",
    )?;
    let max_output_records = expect_unsigned_integer(
        require_field(object, "max_output_records", " in limits")?,
        "limits.max_output_records",
        "",
    )?;
    let max_output_record_bytes = expect_unsigned_integer(
        require_field(object, "max_output_record_bytes", " in limits")?,
        "limits.max_output_record_bytes",
        "",
    )?;
    if max_output_bytes > MAX_OUTPUT_BYTES {
        return Err(invalid(
            CODE_LIMIT_EXCEEDED,
            format!("limits.max_output_bytes exceeds maximum of {MAX_OUTPUT_BYTES}"),
        ));
    }
    if max_output_records > MAX_OUTPUT_RECORDS {
        return Err(invalid(
            CODE_LIMIT_EXCEEDED,
            format!("limits.max_output_records exceeds maximum of {MAX_OUTPUT_RECORDS}"),
        ));
    }
    if max_output_record_bytes == 0 || max_output_record_bytes > MAX_OUTPUT_RECORD_BYTES {
        return Err(invalid(
            CODE_FIELD_INVALID,
            format!("limits.max_output_record_bytes must be 1..={MAX_OUTPUT_RECORD_BYTES}"),
        ));
    }
    Ok(ExperimentLimits {
        max_output_bytes,
        max_output_records,
        max_output_record_bytes,
    })
}

fn validate_pointer(pointer: &str) -> Result<(), ExperimentDefinitionError> {
    if pointer.is_empty() {
        return Err(invalid(
            CODE_INVALID_JSON_POINTER,
            "JSON Pointer must not be empty for a mutation target",
        ));
    }
    if !pointer.starts_with('/') {
        return Err(invalid(
            CODE_INVALID_JSON_POINTER,
            "JSON Pointer must start with '/'",
        ));
    }
    if pointer.len() > MAX_POINTER_BYTES {
        return Err(invalid(
            CODE_INVALID_JSON_POINTER,
            format!("JSON Pointer exceeds maximum length of {MAX_POINTER_BYTES} bytes"),
        ));
    }
    for token in pointer[1..].split('/') {
        let bytes = token.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'~' {
                let next = bytes.get(index + 1).copied();
                if !matches!(next, Some(b'0' | b'1')) {
                    return Err(invalid(
                        CODE_INVALID_JSON_POINTER,
                        "JSON Pointer contains an invalid '~' escape",
                    ));
                }
                index += 2;
            } else {
                index += 1;
            }
        }
    }
    Ok(())
}

fn parse_pointer_value(
    value: &JsonValue,
    field: &str,
    context: &str,
) -> Result<String, ExperimentDefinitionError> {
    let pointer = value.as_str().ok_or_else(|| {
        invalid(
            CODE_INVALID_JSON_POINTER,
            format!("field '{field}'{context} must be a JSON Pointer string"),
        )
    })?;
    validate_pointer(pointer)?;
    Ok(pointer.to_owned())
}

fn parse_selector(value: &JsonValue, context: &str) -> Result<Selector, ExperimentDefinitionError> {
    let object = value.as_object().ok_or_else(|| {
        invalid(
            CODE_INVALID_SELECTOR,
            format!("selector{context} must be a JSON object"),
        )
    })?;
    let kind_value = object.get("kind").ok_or_else(|| {
        invalid(
            CODE_INVALID_SELECTOR,
            format!("selector{context} is missing required field 'kind'"),
        )
    })?;
    let kind = kind_value.as_str().ok_or_else(|| {
        invalid(
            CODE_INVALID_SELECTOR,
            format!("selector{context} field 'kind' must be a string"),
        )
    })?;
    match kind {
        "all" => {
            reject_unknown_fields_selector(object, &ALL_SELECTOR_FIELDS, context)?;
            Ok(Selector::All)
        }
        "indices" => {
            reject_unknown_fields_selector(object, &INDICES_SELECTOR_FIELDS, context)?;
            let indices_value = object.get("indices").ok_or_else(|| {
                invalid(
                    CODE_INVALID_SELECTOR,
                    format!("selector{context} is missing required field 'indices'"),
                )
            })?;
            let values = indices_value.as_array().ok_or_else(|| {
                invalid(
                    CODE_INVALID_SELECTOR,
                    format!("selector{context} field 'indices' must be an array"),
                )
            })?;
            if values.is_empty() {
                return Err(invalid(
                    CODE_INVALID_SELECTOR,
                    format!("selector{context} field 'indices' must not be empty"),
                ));
            }
            let mut indices = Vec::with_capacity(values.len());
            let mut previous: Option<u64> = None;
            for item in values {
                let number = item
                    .as_number()
                    .and_then(JsonNumber::as_u64)
                    .ok_or_else(|| {
                        invalid(
                            CODE_INVALID_SELECTOR,
                            format!("selector{context} indices must be unsigned 64-bit integers"),
                        )
                    })?;
                if let Some(previous_value) = previous
                    && number <= previous_value
                {
                    return Err(invalid(
                        CODE_INVALID_SELECTOR,
                        format!("selector{context} indices must be unique and strictly ascending"),
                    ));
                }
                previous = Some(number);
                indices.push(number);
            }
            Ok(Selector::Indices(indices))
        }
        "sample" => {
            reject_unknown_fields_selector(object, &SAMPLE_SELECTOR_FIELDS, context)?;
            let count_value = object.get("count").ok_or_else(|| {
                invalid(
                    CODE_INVALID_SELECTOR,
                    format!("selector{context} is missing required field 'count'"),
                )
            })?;
            let count = count_value
                .as_number()
                .and_then(JsonNumber::as_u64)
                .ok_or_else(|| {
                    invalid(
                        CODE_INVALID_SELECTOR,
                        format!("selector{context} field 'count' must be an unsigned integer"),
                    )
                })?;
            if count == 0 {
                return Err(invalid(
                    CODE_INVALID_SELECTOR,
                    format!("selector{context} field 'count' must be >= 1"),
                ));
            }
            Ok(Selector::Sample { count })
        }
        _ => Err(invalid(
            CODE_INVALID_SELECTOR,
            format!("selector{context} has unsupported kind"),
        )),
    }
}

fn reject_unknown_fields_selector(
    object: &BTreeMap<String, JsonValue>,
    allowed: &[&str],
    context: &str,
) -> Result<(), ExperimentDefinitionError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(
                CODE_INVALID_SELECTOR,
                format!("selector{context} has unknown field '{}'", display_key(key)),
            ));
        }
    }
    Ok(())
}

fn validate_transform_id(id: &str, index: usize) -> Result<(), ExperimentDefinitionError> {
    let bytes = id.as_bytes();
    let valid = !bytes.is_empty()
        && bytes.len() <= MAX_TRANSFORM_ID_CHARS
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    if !valid {
        return Err(invalid(
            CODE_INVALID_TRANSFORM_ID,
            format!("transformations[{index}].id must match ^[A-Za-z][A-Za-z0-9_-]{{0,63}}$"),
        ));
    }
    Ok(())
}

fn parse_transform_parameter_u64(
    value: &JsonValue,
    field: &str,
    index: usize,
) -> Result<u64, ExperimentDefinitionError> {
    value
        .as_number()
        .and_then(JsonNumber::as_u64)
        .ok_or_else(|| {
            invalid(
                CODE_INVALID_TRANSFORM_PARAMETER,
                format!("transformations[{index}].{field} must be an unsigned 64-bit integer"),
            )
        })
}

fn parse_transform_parameter_i64(
    value: &JsonValue,
    field: &str,
    index: usize,
) -> Result<i64, ExperimentDefinitionError> {
    value
        .as_number()
        .and_then(JsonNumber::as_i64)
        .ok_or_else(|| {
            invalid(
                CODE_INVALID_TRANSFORM_PARAMETER,
                format!("transformations[{index}].{field} must be a signed 64-bit integer"),
            )
        })
}

fn parse_transformation(
    value: &JsonValue,
    index: usize,
    limits: ExperimentLimits,
    seen_ids: &mut BTreeSet<String>,
) -> Result<Transformation, ExperimentDefinitionError> {
    let context = format!(" in transformations[{index}]");
    let object = value.as_object().ok_or_else(|| {
        invalid(
            CODE_FIELD_INVALID,
            format!("transformations[{index}] must be a JSON object"),
        )
    })?;
    let id_value = require_field(object, "id", &context)?;
    let id = expect_string(id_value, "id", &context)?.to_owned();
    validate_transform_id(&id, index)?;
    if !seen_ids.insert(id.clone()) {
        return Err(invalid(
            CODE_DUPLICATE_TRANSFORM_ID,
            format!("duplicate transformation id at transformations[{index}]"),
        ));
    }
    let op_value = require_field(object, "op", &context)?;
    let op = match op_value.as_str() {
        Some(op) => op,
        None => {
            return Err(invalid(
                CODE_FIELD_INVALID,
                format!("transformations[{index}].op must be a string"),
            ));
        }
    };
    let selector = || -> Result<Selector, ExperimentDefinitionError> {
        let value = require_field(object, "selector", &context)?;
        parse_selector(value, &format!(" at transformations[{index}]"))
    };
    let pointer = |field: &str| -> Result<String, ExperimentDefinitionError> {
        let value = require_field(object, field, &context)?;
        parse_pointer_value(value, field, &format!(" at transformations[{index}]"))
    };
    let transformation = match op {
        "remove_field" => {
            reject_unknown_fields(object, &["id", "op", "pointer", "selector"], &context)?;
            Transformation::RemoveField {
                id,
                selector: selector()?,
                pointer: pointer("pointer")?,
            }
        }
        "add_field" => {
            reject_unknown_fields(
                object,
                &["id", "op", "pointer", "selector", "value"],
                &context,
            )?;
            let value = require_field(object, "value", &context)?.clone();
            Transformation::AddField {
                id,
                selector: selector()?,
                pointer: pointer("pointer")?,
                value,
            }
        }
        "rename_field" => {
            reject_unknown_fields(object, &["from", "id", "op", "selector", "to"], &context)?;
            Transformation::RenameField {
                id,
                selector: selector()?,
                from: pointer("from")?,
                to: pointer("to")?,
            }
        }
        "replace_value" => {
            reject_unknown_fields(
                object,
                &["id", "op", "pointer", "selector", "value"],
                &context,
            )?;
            let value = require_field(object, "value", &context)?.clone();
            Transformation::ReplaceValue {
                id,
                selector: selector()?,
                pointer: pointer("pointer")?,
                value,
            }
        }
        "truncate_string" => {
            reject_unknown_fields(
                object,
                &["id", "max_bytes", "op", "pointer", "selector"],
                &context,
            )?;
            let max_bytes_value = require_field(object, "max_bytes", &context)?;
            let max_bytes = parse_transform_parameter_u64(max_bytes_value, "max_bytes", index)?;
            if max_bytes > limits.max_output_record_bytes {
                return Err(invalid(
                    CODE_INVALID_TRANSFORM_PARAMETER,
                    format!(
                        "transformations[{index}].max_bytes exceeds limits.max_output_record_bytes"
                    ),
                ));
            }
            Transformation::TruncateString {
                id,
                selector: selector()?,
                pointer: pointer("pointer")?,
                max_bytes,
            }
        }
        "shift_timestamp" => {
            reject_unknown_fields(
                object,
                &["delta_ms", "id", "op", "pointer", "selector"],
                &context,
            )?;
            let delta_value = require_field(object, "delta_ms", &context)?;
            let delta_ms = parse_transform_parameter_i64(delta_value, "delta_ms", index)?;
            Transformation::ShiftTimestamp {
                id,
                selector: selector()?,
                pointer: pointer("pointer")?,
                delta_ms,
            }
        }
        "drop_record" => {
            reject_unknown_fields(object, &["id", "op", "selector"], &context)?;
            Transformation::DropRecord {
                id,
                selector: selector()?,
            }
        }
        "duplicate_record" => {
            reject_unknown_fields(object, &["id", "op", "selector"], &context)?;
            Transformation::DuplicateRecord {
                id,
                selector: selector()?,
            }
        }
        "reorder_records" => {
            reject_unknown_fields(object, &["id", "op", "order"], &context)?;
            let order_value = require_field(object, "order", &context)?;
            let values = order_value.as_array().ok_or_else(|| {
                invalid(
                    CODE_INVALID_TRANSFORM_PARAMETER,
                    format!("transformations[{index}].order must be an array"),
                )
            })?;
            if values.len() < 2 {
                return Err(invalid(
                    CODE_INVALID_TRANSFORM_PARAMETER,
                    format!("transformations[{index}].order must contain at least 2 indices"),
                ));
            }
            let mut order = Vec::with_capacity(values.len());
            let mut seen = BTreeSet::new();
            for item in values {
                let index_value = item
                    .as_number()
                    .and_then(JsonNumber::as_u64)
                    .ok_or_else(|| {
                        invalid(
                            CODE_INVALID_TRANSFORM_PARAMETER,
                            format!(
                                "transformations[{index}].order entries must be unsigned 64-bit integers"
                            ),
                        )
                    })?;
                if !seen.insert(index_value) {
                    return Err(invalid(
                        CODE_INVALID_TRANSFORM_PARAMETER,
                        format!("transformations[{index}].order entries must be unique"),
                    ));
                }
                order.push(index_value);
            }
            Transformation::ReorderRecords { id, order }
        }
        _ => {
            return Err(invalid(
                CODE_UNKNOWN_TRANSFORM_OP,
                format!("transformations[{index}] has an unsupported op"),
            ));
        }
    };
    Ok(transformation)
}

fn parse_transform_contract(value: &JsonValue) -> Result<String, ExperimentDefinitionError> {
    let contract = expect_string(value, "transform_contract", "")?;
    if contract != TRANSFORM_CONTRACT {
        return Err(invalid(
            CODE_UNSUPPORTED_TRANSFORM_CONTRACT,
            format!("unsupported transform_contract; expected {TRANSFORM_CONTRACT}"),
        ));
    }
    Ok(contract.to_owned())
}

fn parse_schema_version(value: &JsonValue) -> Result<String, ExperimentDefinitionError> {
    let schema_version = expect_string(value, "schema_version", "")?;
    if schema_version != EXPERIMENT_SCHEMA_VERSION {
        return Err(invalid(
            CODE_UNSUPPORTED_SCHEMA,
            format!("unsupported experiment schema; expected {EXPERIMENT_SCHEMA_VERSION}"),
        ));
    }
    Ok(schema_version.to_owned())
}

fn build_definition(root: &JsonValue) -> Result<ExperimentDefinition, ExperimentDefinitionError> {
    let object = root.as_object().ok_or_else(|| {
        invalid(
            CODE_ROOT_INVALID,
            "experiment definition root must be a JSON object",
        )
    })?;
    reject_unknown_fields(object, &ROOT_FIELDS, " in experiment definition")?;
    let schema_version = parse_schema_version(require_field(object, "schema_version", "")?)?;
    let transform_contract =
        parse_transform_contract(require_field(object, "transform_contract", "")?)?;
    let title = parse_title(require_field(object, "title", "")?)?;
    let description = match object.get("description") {
        Some(value) => Some(parse_description(value)?),
        None => None,
    };
    let seed = parse_seed(require_field(object, "seed", "")?)?;
    let source_ingestion_id = parse_source(require_field(object, "source", "")?)?;
    let limits = parse_limits(require_field(object, "limits", "")?)?;
    let transformations_value = require_field(object, "transformations", "")?;
    let transformation_values = transformations_value.as_array().ok_or_else(|| {
        invalid(
            CODE_FIELD_INVALID,
            "field 'transformations' must be a JSON array",
        )
    })?;
    if transformation_values.len() > MAX_TRANSFORMATIONS {
        return Err(invalid(
            CODE_LIMIT_EXCEEDED,
            format!("transformations exceeds maximum of {MAX_TRANSFORMATIONS} entries"),
        ));
    }
    let mut seen_ids = BTreeSet::new();
    let mut transformations = Vec::with_capacity(transformation_values.len());
    for (index, value) in transformation_values.iter().enumerate() {
        transformations.push(parse_transformation(value, index, limits, &mut seen_ids)?);
    }
    let canonical_bytes = canonical_json_bytes(root)?;
    if canonical_bytes.len() > MAX_EXPERIMENT_DEFINITION_BYTES {
        return Err(invalid(
            CODE_BODY_TOO_LARGE,
            format!(
                "canonical experiment definition exceeds maximum size of {MAX_EXPERIMENT_DEFINITION_BYTES} bytes"
            ),
        ));
    }
    let definition_hash = experiment_definition_hash(&canonical_bytes);
    let experiment_id = experiment_id(&definition_hash);
    Ok(ExperimentDefinition {
        schema_version,
        transform_contract,
        title,
        description,
        seed,
        source_ingestion_id,
        limits,
        transformations,
        canonical_bytes,
        definition_hash,
        experiment_id,
    })
}

/// Parse one strict JSON value using the Phase 5 exact-number representation.
/// Used by the definition validator and shared with the transformation engine's
/// canonical record codec; it does not parse JSON via `serde_json::Value` and
/// therefore never converts integer overflow through `f64`.
pub fn parse_json_value(bytes: &[u8]) -> Result<JsonValue, ExperimentDefinitionError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(invalid(
            CODE_UTF8_INVALID,
            "UTF-8 BOM is not accepted in JSON input",
        ));
    }
    if std::str::from_utf8(bytes).is_err() {
        return Err(invalid(CODE_UTF8_INVALID, "JSON input is not valid UTF-8"));
    }
    let mut parser = Parser::new(bytes);
    parser.parse_document()
}

/// Serialize a validated `JsonValue` using `aegis.canonical-json.v1`.
pub fn canonicalize_json_value(value: &JsonValue) -> Result<Vec<u8>, ExperimentDefinitionError> {
    canonical_json_bytes(value)
}

/// Strictly parse and validate a bounded experiment definition from bytes.
///
/// This parser uses an exact-number JSON representation scoped to Phase 5;
/// it never converts arbitrary integers through `f64` and rejects invalid
/// syntax, duplicate keys, unsupported numbers, unknown fields and schema
/// violations deterministically. It does not access SQLite or execute a
/// transformation.
pub fn parse_experiment_definition(
    bytes: &[u8],
) -> Result<ExperimentDefinition, ExperimentDefinitionError> {
    if bytes.len() > MAX_EXPERIMENT_DEFINITION_BYTES {
        return Err(invalid(
            CODE_BODY_TOO_LARGE,
            format!(
                "experiment definition exceeds maximum size of {MAX_EXPERIMENT_DEFINITION_BYTES} bytes"
            ),
        ));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(invalid(
            CODE_UTF8_INVALID,
            "UTF-8 BOM is not accepted in an experiment definition",
        ));
    }
    if std::str::from_utf8(bytes).is_err() {
        return Err(invalid(
            CODE_UTF8_INVALID,
            "experiment definition is not valid UTF-8",
        ));
    }
    let mut parser = Parser::new(bytes);
    let root = parser.parse_document()?;
    build_definition(&root)
}

fn file_error(path: &Path, error: io::Error) -> ExperimentDefinitionError {
    let path_text = path.display().to_string();
    if error.kind() == io::ErrorKind::NotFound {
        ExperimentDefinitionError::FileNotFound { path: path_text }
    } else {
        ExperimentDefinitionError::Io {
            path: path_text,
            message: error.to_string(),
        }
    }
}

fn open_definition_nonblocking(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        let fd = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(File::from(fd))
    }
    #[cfg(not(unix))]
    {
        File::open(path)
    }
}

fn read_definition_bounded(path: &Path) -> Result<Vec<u8>, ExperimentDefinitionError> {
    let metadata = std::fs::metadata(path).map_err(|error| file_error(path, error))?;
    if !metadata.is_file() {
        return Err(ExperimentDefinitionError::Io {
            path: path.display().to_string(),
            message: "experiment definition path is not a regular file".to_owned(),
        });
    }
    if metadata.len() > MAX_EXPERIMENT_DEFINITION_BYTES as u64 {
        return Err(invalid(
            CODE_BODY_TOO_LARGE,
            format!(
                "experiment definition exceeds maximum size of {MAX_EXPERIMENT_DEFINITION_BYTES} bytes"
            ),
        ));
    }
    let file = open_definition_nonblocking(path).map_err(|error| file_error(path, error))?;
    let opened_metadata = file
        .metadata()
        .map_err(|error| ExperimentDefinitionError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
    if !opened_metadata.is_file() {
        return Err(ExperimentDefinitionError::Io {
            path: path.display().to_string(),
            message: "experiment definition path is not a regular file".to_owned(),
        });
    }
    if opened_metadata.len() > MAX_EXPERIMENT_DEFINITION_BYTES as u64 {
        return Err(invalid(
            CODE_BODY_TOO_LARGE,
            format!(
                "experiment definition exceeds maximum size of {MAX_EXPERIMENT_DEFINITION_BYTES} bytes"
            ),
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_EXPERIMENT_DEFINITION_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ExperimentDefinitionError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
    if bytes.len() > MAX_EXPERIMENT_DEFINITION_BYTES {
        return Err(invalid(
            CODE_BODY_TOO_LARGE,
            format!(
                "experiment definition exceeds maximum size of {MAX_EXPERIMENT_DEFINITION_BYTES} bytes"
            ),
        ));
    }
    Ok(bytes)
}

/// Validate an experiment definition file using a bounded regular-file read.
/// No SQLite store, fixture, output file or network resource is accessed.
pub fn validate_experiment_file(
    path: &Path,
) -> Result<ExperimentDefinition, ExperimentDefinitionError> {
    let bytes = read_definition_bounded(path)?;
    parse_experiment_definition(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_value(text: &str) -> JsonValue {
        Parser::new(text.as_bytes())
            .parse_document()
            .expect("valid JSON value")
    }

    #[test]
    fn parser_sorts_keys_and_escapes_strings_minimally() {
        let value = parse_value(
            r#"{ "b" : "quote \" slash / backslash \\ tab \t newline \n cr \r bs \b ff \f ctrl \u0001 unicode 漢字", "a" : {"z":1,"y":2} }"#,
        );
        let canonical = String::from_utf8(canonical_json_bytes(&value).expect("canonical"))
            .expect("UTF-8 canonical");
        assert_eq!(
            canonical,
            r#"{"a":{"y":2,"z":1},"b":"quote \" slash / backslash \\ tab \t newline \n cr \r bs \b ff \f ctrl \u0001 unicode 漢字"}"#
        );
        let array = parse_value("[3,2,1,{\"b\":0,\"a\":0}]");
        assert_eq!(
            String::from_utf8(canonical_json_bytes(&array).expect("array canonical")).unwrap(),
            r#"[3,2,1,{"a":0,"b":0}]"#
        );
    }

    #[test]
    fn numeric_parser_golden_values_and_rejections() {
        let accepted = [
            ("0", "0"),
            ("-0", "0"),
            ("42", "42"),
            ("-1", "-1"),
            ("9007199254740993", "9007199254740993"),
            ("12345678901234567890", "12345678901234567890"),
            ("18446744073709551615", "18446744073709551615"),
            ("-9223372036854775808", "-9223372036854775808"),
            ("1.0", "1.0"),
            ("1.00", "1.0"),
            ("1e0", "1.0"),
            ("1e3", "1000.0"),
            ("1e20", "1e+20"),
            ("1e-6", "1e-6"),
            ("1.7976931348623157e308", "1.7976931348623157e+308"),
            ("5e-324", "5e-324"),
            ("0.0", "0.0"),
            ("-0.0", "-0.0"),
        ];
        for (raw, expected) in accepted {
            let value = parse_value(raw);
            let number = value.as_number().expect("number");
            assert_eq!(
                number.canonical_text().expect("canonical"),
                expected,
                "{raw}"
            );
        }
        for raw in [
            "18446744073709551616",
            "-9223372036854775809",
            "1e400",
            "1e-400",
        ] {
            let error = Parser::new(raw.as_bytes())
                .parse_document()
                .expect_err("unsupported number rejected");
            assert_eq!(error.code(), CODE_NUMBER_OUT_OF_RANGE, "{raw}");
        }
        for raw in ["01", "+1", "1.", ".1", "1e", "1e+", "--1"] {
            let error = Parser::new(raw.as_bytes())
                .parse_document()
                .expect_err("malformed number rejected");
            assert_eq!(error.code(), CODE_SYNTAX_ERROR, "{raw}");
        }
    }

    #[test]
    fn duplicate_escaped_keys_are_detected_after_decoding() {
        let error = Parser::new(br#"{"a":1,"\u0061":2}"#)
            .parse_document()
            .expect_err("duplicate escaped key rejected");
        assert_eq!(error.code(), CODE_DUPLICATE_KEY);
        let error = Parser::new(br#"{"outer":{"x":1,"\u0078":2}}"#)
            .parse_document()
            .expect_err("nested duplicate rejected");
        assert_eq!(error.code(), CODE_DUPLICATE_KEY);
    }

    #[test]
    fn pointer_and_serializer_limits_are_deterministic() {
        let long = format!("/{}", "a".repeat(MAX_POINTER_BYTES));
        assert!(validate_pointer(&long).is_err());
        assert!(validate_pointer("/a~1b/c~0d").is_ok());
        assert!(validate_pointer("/~2").is_err());
        assert!(validate_pointer("").is_err());
        let number = JsonNumber::Float {
            bits: f64::NAN.to_bits(),
        };
        assert_eq!(
            number.canonical_text().expect_err("NaN rejected").code(),
            CODE_NUMBER_OUT_OF_RANGE
        );
    }
}
