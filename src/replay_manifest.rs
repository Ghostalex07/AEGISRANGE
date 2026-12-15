use crate::hashing::{
    MANIFEST_CONTRACT, REPLAY_CONTRACT, SOURCE_CONTRACT, is_valid_blake3_hash, manifest_hash,
    replay_config_fingerprint, replay_id,
};
use crate::reconstruct::{Phase4Error, VerificationLevel};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Hard upper bound on a serialized replay manifest accepted by parsers and
/// CLI reads. Canonical v1 manifests are far smaller; enforcing the bound
/// before parsing keeps manifest input strictly bounded in memory.
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

const FULL_KEYS: [&str; 16] = [
    "byte_count",
    "empty_line_count",
    "full_source_hash",
    "ingestion_id",
    "ingestion_state",
    "input_evidence_hash",
    "manifest_contract",
    "manifest_hash",
    "output_stream_hash",
    "record_count",
    "replay_config_fingerprint",
    "replay_contract",
    "replay_id",
    "source_contract",
    "status",
    "verification_level",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionState {
    Complete,
    InProgressAtEof,
}

impl IngestionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::InProgressAtEof => "in_progress_at_eof",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "complete" => Some(Self::Complete),
            "in_progress_at_eof" => Some(Self::InProgressAtEof),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestBody {
    pub byte_count: u64,
    pub empty_line_count: u64,
    pub full_source_hash: Option<String>,
    pub ingestion_id: String,
    pub ingestion_state: IngestionState,
    pub input_evidence_hash: String,
    pub manifest_contract: String,
    pub output_stream_hash: String,
    pub record_count: u64,
    pub replay_config_fingerprint: String,
    pub replay_contract: String,
    pub source_contract: Option<String>,
    pub status: String,
    pub verification_level: VerificationLevel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    body: ManifestBody,
    manifest_hash: String,
    replay_id: String,
}

impl Manifest {
    pub fn body(&self) -> &ManifestBody {
        &self.body
    }

    pub fn manifest_hash(&self) -> &str {
        &self.manifest_hash
    }

    pub fn replay_id(&self) -> &str {
        &self.replay_id
    }

    pub fn canonical_body_bytes(&self) -> Vec<u8> {
        canonical_body_bytes(&self.body).expect("manifest body was validated on construction")
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        encode_full_manifest(&self.body, &self.manifest_hash, &self.replay_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedManifest {
    pub manifest: Manifest,
    pub canonical_format: bool,
}

fn manifest_invalid(message: impl Into<String>) -> Phase4Error {
    Phase4Error::ManifestInvalid {
        message: message.into(),
    }
}

fn verification_failed(message: impl Into<String>) -> Phase4Error {
    Phase4Error::VerificationFailed {
        message: message.into(),
    }
}

fn is_lower_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_valid_ingestion_id(value: &str) -> bool {
    value.len() == 4 + 32 && value.starts_with("ing_") && is_lower_hex(&value[4..])
}

fn is_valid_replay_id(value: &str) -> bool {
    value.len() == 4 + 32 && value.starts_with("rep_") && is_lower_hex(&value[4..])
}

fn validate_body_schema(body: &ManifestBody) -> Result<(), Phase4Error> {
    if body.manifest_contract != MANIFEST_CONTRACT {
        return Err(manifest_invalid(format!(
            "unsupported manifest_contract '{}'",
            body.manifest_contract
        )));
    }
    if body.replay_contract != REPLAY_CONTRACT {
        return Err(manifest_invalid(format!(
            "unsupported replay_contract '{}'",
            body.replay_contract
        )));
    }
    if !is_valid_ingestion_id(&body.ingestion_id) {
        return Err(manifest_invalid("invalid ingestion_id format"));
    }
    if body.status != "complete" {
        return Err(manifest_invalid(format!(
            "unsupported manifest status '{}'",
            body.status
        )));
    }
    if !is_valid_blake3_hash(&body.input_evidence_hash) {
        return Err(manifest_invalid("invalid input_evidence_hash format"));
    }
    if !is_valid_blake3_hash(&body.output_stream_hash) {
        return Err(manifest_invalid("invalid output_stream_hash format"));
    }
    if !is_valid_blake3_hash(&body.replay_config_fingerprint) {
        return Err(manifest_invalid("invalid replay_config_fingerprint format"));
    }
    match body.verification_level {
        VerificationLevel::ModernSourceVerified => {
            if body.source_contract.as_deref() != Some(SOURCE_CONTRACT) {
                return Err(manifest_invalid(
                    "modern verification level requires source_contract aegis.source.v1",
                ));
            }
            let Some(full_hash) = body.full_source_hash.as_deref() else {
                return Err(manifest_invalid(
                    "modern verification level requires non-null full_source_hash",
                ));
            };
            if !is_valid_blake3_hash(full_hash) {
                return Err(manifest_invalid("invalid full_source_hash format"));
            }
        }
        VerificationLevel::LegacyMigratedInternalOnly => {
            if body.source_contract.is_some() || body.full_source_hash.is_some() {
                return Err(manifest_invalid(
                    "legacy verification level requires null source_contract and full_source_hash",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn push_json_string(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000C}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                write!(output, "\\u00{:02x}", control as u32)
                    .expect("writing to a String cannot fail");
            }
            other => output.push(other),
        }
    }
    output.push('"');
}

#[derive(Clone, Copy)]
enum CanonicalValue<'a> {
    String(&'a str),
    Null,
    U64(u64),
}

fn encode_flat_object(entries: &BTreeMap<&str, CanonicalValue<'_>>) -> Vec<u8> {
    let mut output = String::new();
    output.push('{');
    for (index, (key, value)) in entries.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        push_json_string(&mut output, key);
        output.push(':');
        match value {
            CanonicalValue::String(text) => push_json_string(&mut output, text),
            CanonicalValue::Null => output.push_str("null"),
            CanonicalValue::U64(number) => {
                write!(output, "{number}").expect("writing to a String cannot fail");
            }
        }
    }
    output.push('}');
    output.into_bytes()
}

fn body_entries(body: &ManifestBody) -> BTreeMap<&'static str, CanonicalValue<'_>> {
    let mut entries = BTreeMap::new();
    entries.insert("byte_count", CanonicalValue::U64(body.byte_count));
    entries.insert(
        "empty_line_count",
        CanonicalValue::U64(body.empty_line_count),
    );
    entries.insert(
        "full_source_hash",
        body.full_source_hash
            .as_deref()
            .map_or(CanonicalValue::Null, CanonicalValue::String),
    );
    entries.insert("ingestion_id", CanonicalValue::String(&body.ingestion_id));
    entries.insert(
        "ingestion_state",
        CanonicalValue::String(body.ingestion_state.as_str()),
    );
    entries.insert(
        "input_evidence_hash",
        CanonicalValue::String(&body.input_evidence_hash),
    );
    entries.insert(
        "manifest_contract",
        CanonicalValue::String(&body.manifest_contract),
    );
    entries.insert(
        "output_stream_hash",
        CanonicalValue::String(&body.output_stream_hash),
    );
    entries.insert("record_count", CanonicalValue::U64(body.record_count));
    entries.insert(
        "replay_config_fingerprint",
        CanonicalValue::String(&body.replay_config_fingerprint),
    );
    entries.insert(
        "replay_contract",
        CanonicalValue::String(&body.replay_contract),
    );
    entries.insert(
        "source_contract",
        body.source_contract
            .as_deref()
            .map_or(CanonicalValue::Null, CanonicalValue::String),
    );
    entries.insert("status", CanonicalValue::String(&body.status));
    entries.insert(
        "verification_level",
        CanonicalValue::String(body.verification_level.as_str()),
    );
    entries
}

pub fn canonical_body_bytes(body: &ManifestBody) -> Result<Vec<u8>, Phase4Error> {
    validate_body_schema(body)?;
    Ok(encode_flat_object(&body_entries(body)))
}

fn encode_full_manifest(
    body: &ManifestBody,
    manifest_hash_value: &str,
    replay_id_value: &str,
) -> Vec<u8> {
    let mut entries = body_entries(body);
    entries.insert("manifest_hash", CanonicalValue::String(manifest_hash_value));
    entries.insert("replay_id", CanonicalValue::String(replay_id_value));
    encode_flat_object(&entries)
}

pub fn derive_manifest(body: ManifestBody) -> Result<Manifest, Phase4Error> {
    let canonical_body = canonical_body_bytes(&body)?;
    let manifest_hash_value = manifest_hash(&canonical_body);
    let replay_id_value = replay_id(&manifest_hash_value);
    Ok(Manifest {
        body,
        manifest_hash: manifest_hash_value,
        replay_id: replay_id_value,
    })
}

#[derive(Debug, Clone)]
enum ParsedValue {
    String(String),
    Null,
    U64(u64),
}

struct FlatParser<'a> {
    source: &'a str,
    position: usize,
}

impl<'a> FlatParser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            position: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.source.as_bytes().get(self.position).copied()
    }

    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.position += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), Phase4Error> {
        if self.peek() == Some(expected) {
            self.position += 1;
            Ok(())
        } else {
            Err(manifest_invalid(format!(
                "malformed manifest JSON: expected '{}' at byte {}",
                expected as char, self.position
            )))
        }
    }

    fn parse_hex_quad(&mut self) -> Result<u16, Phase4Error> {
        let end = self
            .position
            .checked_add(4)
            .ok_or_else(|| manifest_invalid("malformed manifest JSON: unicode escape overflow"))?;
        if end > self.source.len() || !self.source.is_char_boundary(end) {
            return Err(manifest_invalid(
                "malformed manifest JSON: incomplete unicode escape",
            ));
        }
        let digits = &self.source[self.position..end];
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(manifest_invalid(
                "malformed manifest JSON: invalid unicode escape",
            ));
        }
        self.position = end;
        u16::from_str_radix(digits, 16)
            .map_err(|_| manifest_invalid("malformed manifest JSON: invalid unicode escape"))
    }

    fn parse_string(&mut self) -> Result<String, Phase4Error> {
        self.expect_byte(b'"')?;
        let mut output = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(manifest_invalid(
                    "malformed manifest JSON: unterminated string",
                ));
            };
            match byte {
                b'"' => {
                    self.position += 1;
                    return Ok(output);
                }
                b'\\' => {
                    self.position += 1;
                    let Some(escape) = self.peek() else {
                        return Err(manifest_invalid(
                            "malformed manifest JSON: unterminated string escape",
                        ));
                    };
                    self.position += 1;
                    match escape {
                        b'"' => output.push('"'),
                        b'\\' => output.push('\\'),
                        b'/' => output.push('/'),
                        b'b' => output.push('\u{0008}'),
                        b'f' => output.push('\u{000C}'),
                        b'n' => output.push('\n'),
                        b'r' => output.push('\r'),
                        b't' => output.push('\t'),
                        b'u' => {
                            let head = self.parse_hex_quad()?;
                            let scalar = if (0xD800..=0xDBFF).contains(&head) {
                                if self.peek() != Some(b'\\') {
                                    return Err(manifest_invalid(
                                        "malformed manifest JSON: lone high surrogate",
                                    ));
                                }
                                self.position += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(manifest_invalid(
                                        "malformed manifest JSON: lone high surrogate",
                                    ));
                                }
                                self.position += 1;
                                let tail = self.parse_hex_quad()?;
                                if !(0xDC00..=0xDFFF).contains(&tail) {
                                    return Err(manifest_invalid(
                                        "malformed manifest JSON: invalid surrogate pair",
                                    ));
                                }
                                let combined = 0x10000
                                    + ((u32::from(head) - 0xD800) << 10)
                                    + (u32::from(tail) - 0xDC00);
                                char::from_u32(combined).ok_or_else(|| {
                                    manifest_invalid(
                                        "malformed manifest JSON: invalid unicode escape",
                                    )
                                })?
                            } else if (0xDC00..=0xDFFF).contains(&head) {
                                return Err(manifest_invalid(
                                    "malformed manifest JSON: lone low surrogate",
                                ));
                            } else {
                                char::from_u32(u32::from(head)).ok_or_else(|| {
                                    manifest_invalid(
                                        "malformed manifest JSON: invalid unicode escape",
                                    )
                                })?
                            };
                            output.push(scalar);
                        }
                        _ => {
                            return Err(manifest_invalid(
                                "malformed manifest JSON: invalid string escape",
                            ));
                        }
                    }
                }
                byte if byte < 0x20 => {
                    return Err(manifest_invalid(
                        "malformed manifest JSON: unescaped control character in string",
                    ));
                }
                _ => {
                    let character =
                        self.source[self.position..].chars().next().ok_or_else(|| {
                            manifest_invalid("malformed manifest JSON: invalid UTF-8")
                        })?;
                    output.push(character);
                    self.position += character.len_utf8();
                }
            }
        }
    }

    fn parse_u64(&mut self) -> Result<u64, Phase4Error> {
        let start = self.position;
        let Some(first) = self.peek() else {
            return Err(manifest_invalid("malformed manifest JSON: expected number"));
        };
        if first == b'-' || first == b'+' {
            return Err(manifest_invalid(
                "manifest numbers must be unsigned u64 integers",
            ));
        }
        if !first.is_ascii_digit() {
            return Err(manifest_invalid("malformed manifest JSON: expected value"));
        }
        if first == b'0' {
            self.position += 1;
            if let Some(next) = self.peek() {
                if next.is_ascii_digit() {
                    return Err(manifest_invalid(
                        "manifest numbers must not have leading zeros",
                    ));
                }
                if matches!(next, b'.' | b'e' | b'E') {
                    return Err(manifest_invalid(
                        "manifest numbers must be unsigned u64 integers, not floats",
                    ));
                }
            }
            return Ok(0);
        }
        while let Some(byte) = self.peek() {
            if !byte.is_ascii_digit() {
                break;
            }
            self.position += 1;
        }
        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err(manifest_invalid(
                "manifest numbers must be unsigned u64 integers, not floats",
            ));
        }
        self.source[start..self.position]
            .parse::<u64>()
            .map_err(|_| manifest_invalid("manifest u64 number overflows or is malformed"))
    }

    fn parse_value(&mut self) -> Result<ParsedValue, Phase4Error> {
        match self.peek() {
            Some(b'"') => self.parse_string().map(ParsedValue::String),
            Some(b'n') => {
                if self.source[self.position..].starts_with("null") {
                    self.position += 4;
                    Ok(ParsedValue::Null)
                } else {
                    Err(manifest_invalid("malformed manifest JSON: expected null"))
                }
            }
            Some(b'{') => Err(manifest_invalid(
                "nested objects are not allowed in manifest v1",
            )),
            Some(b'[') => Err(manifest_invalid("arrays are not allowed in manifest v1")),
            Some(b't' | b'f') => Err(manifest_invalid("booleans are not allowed in manifest v1")),
            Some(byte) if byte.is_ascii_digit() || byte == b'-' || byte == b'+' => {
                self.parse_u64().map(ParsedValue::U64)
            }
            _ => Err(manifest_invalid("malformed manifest JSON: expected value")),
        }
    }

    fn parse_object(&mut self) -> Result<BTreeMap<String, ParsedValue>, Phase4Error> {
        self.skip_whitespace();
        self.expect_byte(b'{')?;
        let mut fields = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
        } else {
            loop {
                self.skip_whitespace();
                if self.peek() != Some(b'"') {
                    return Err(manifest_invalid(
                        "malformed manifest JSON: expected object key",
                    ));
                }
                let key = self.parse_string()?;
                self.skip_whitespace();
                self.expect_byte(b':')?;
                self.skip_whitespace();
                let value = self.parse_value()?;
                if fields.insert(key.clone(), value).is_some() {
                    return Err(manifest_invalid(format!(
                        "duplicate manifest field '{key}'"
                    )));
                }
                self.skip_whitespace();
                match self.peek() {
                    Some(b',') => {
                        self.position += 1;
                        self.skip_whitespace();
                        if self.peek() == Some(b'}') {
                            return Err(manifest_invalid(
                                "malformed manifest JSON: trailing comma",
                            ));
                        }
                    }
                    Some(b'}') => {
                        self.position += 1;
                        break;
                    }
                    _ => {
                        return Err(manifest_invalid(
                            "malformed manifest JSON: expected ',' or '}'",
                        ));
                    }
                }
            }
        }
        self.skip_whitespace();
        if self.position != self.source.len() {
            return Err(manifest_invalid(
                "malformed manifest JSON: trailing data after object",
            ));
        }
        Ok(fields)
    }
}

fn parse_strict_object(source: &str) -> Result<BTreeMap<String, ParsedValue>, Phase4Error> {
    FlatParser::new(source).parse_object()
}

fn expect_string(
    fields: &mut BTreeMap<String, ParsedValue>,
    key: &str,
) -> Result<String, Phase4Error> {
    match fields.remove(key) {
        Some(ParsedValue::String(value)) => Ok(value),
        Some(_) => Err(manifest_invalid(format!(
            "manifest field '{key}' must be a string"
        ))),
        None => Err(manifest_invalid(format!("missing manifest field '{key}'"))),
    }
}

fn expect_optional_string(
    fields: &mut BTreeMap<String, ParsedValue>,
    key: &str,
) -> Result<Option<String>, Phase4Error> {
    match fields.remove(key) {
        Some(ParsedValue::String(value)) => Ok(Some(value)),
        Some(ParsedValue::Null) => Ok(None),
        Some(_) => Err(manifest_invalid(format!(
            "manifest field '{key}' must be a string or null"
        ))),
        None => Err(manifest_invalid(format!("missing manifest field '{key}'"))),
    }
}

fn expect_u64(fields: &mut BTreeMap<String, ParsedValue>, key: &str) -> Result<u64, Phase4Error> {
    match fields.remove(key) {
        Some(ParsedValue::U64(value)) => Ok(value),
        Some(_) => Err(manifest_invalid(format!(
            "manifest field '{key}' must be an unsigned 64-bit integer"
        ))),
        None => Err(manifest_invalid(format!("missing manifest field '{key}'"))),
    }
}

pub fn parse_manifest_semantic(bytes: &[u8]) -> Result<ParsedManifest, Phase4Error> {
    parse_manifest_with_derived_checks(bytes, true)
}

/// Parse and validate manifest structure, schema, contracts, manifest_hash and
/// replay_id for `verify-replay`. Derived body values (config fingerprint and
/// input/output hash equality) are checked later against verified store
/// evidence so that store eligibility errors keep their documented order.
pub(crate) fn parse_manifest_for_verification(bytes: &[u8]) -> Result<ParsedManifest, Phase4Error> {
    parse_manifest_with_derived_checks(bytes, false)
}

fn parse_manifest_with_derived_checks(
    bytes: &[u8],
    check_derived_values: bool,
) -> Result<ParsedManifest, Phase4Error> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(manifest_invalid(format!(
            "manifest exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"
        )));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(manifest_invalid("manifest must not start with a UTF-8 BOM"));
    }
    let source =
        std::str::from_utf8(bytes).map_err(|_| manifest_invalid("manifest is not valid UTF-8"))?;
    let mut fields = parse_strict_object(source)?;

    for key in fields.keys() {
        if !FULL_KEYS.contains(&key.as_str()) {
            return Err(manifest_invalid(format!("unknown manifest field '{key}'")));
        }
    }
    if fields.len() != FULL_KEYS.len() {
        let missing = FULL_KEYS
            .iter()
            .find(|key| !fields.contains_key(**key))
            .copied()
            .unwrap_or("unknown");
        return Err(manifest_invalid(format!(
            "missing manifest field '{missing}'"
        )));
    }

    let byte_count = expect_u64(&mut fields, "byte_count")?;
    let empty_line_count = expect_u64(&mut fields, "empty_line_count")?;
    let full_source_hash = expect_optional_string(&mut fields, "full_source_hash")?;
    let ingestion_id = expect_string(&mut fields, "ingestion_id")?;
    let ingestion_state_text = expect_string(&mut fields, "ingestion_state")?;
    let ingestion_state = IngestionState::parse(&ingestion_state_text).ok_or_else(|| {
        manifest_invalid(format!(
            "unsupported ingestion_state '{ingestion_state_text}'"
        ))
    })?;
    let input_evidence_hash = expect_string(&mut fields, "input_evidence_hash")?;
    let manifest_contract_value = expect_string(&mut fields, "manifest_contract")?;
    let manifest_hash_value = expect_string(&mut fields, "manifest_hash")?;
    let output_stream_hash = expect_string(&mut fields, "output_stream_hash")?;
    let record_count = expect_u64(&mut fields, "record_count")?;
    let replay_config_fingerprint_value = expect_string(&mut fields, "replay_config_fingerprint")?;
    let replay_contract_value = expect_string(&mut fields, "replay_contract")?;
    let replay_id_value = expect_string(&mut fields, "replay_id")?;
    let source_contract = expect_optional_string(&mut fields, "source_contract")?;
    let status = expect_string(&mut fields, "status")?;
    let verification_level_text = expect_string(&mut fields, "verification_level")?;
    let verification_level =
        VerificationLevel::parse(&verification_level_text).ok_or_else(|| {
            manifest_invalid(format!(
                "unsupported verification_level '{verification_level_text}'"
            ))
        })?;

    let body = ManifestBody {
        byte_count,
        empty_line_count,
        full_source_hash,
        ingestion_id,
        ingestion_state,
        input_evidence_hash,
        manifest_contract: manifest_contract_value,
        output_stream_hash,
        record_count,
        replay_config_fingerprint: replay_config_fingerprint_value,
        replay_contract: replay_contract_value,
        source_contract,
        status,
        verification_level,
    };
    validate_body_schema(&body)?;
    if !is_valid_blake3_hash(&manifest_hash_value) {
        return Err(manifest_invalid("invalid manifest_hash format"));
    }
    if !is_valid_replay_id(&replay_id_value) {
        return Err(manifest_invalid("invalid replay_id format"));
    }

    let canonical_body = canonical_body_bytes(&body)?;
    let expected_manifest_hash = manifest_hash(&canonical_body);
    if manifest_hash_value != expected_manifest_hash {
        return Err(verification_failed(format!(
            "MANIFEST_HASH_MISMATCH: stored {} does not match computed {expected_manifest_hash}",
            manifest_hash_value
        )));
    }
    let expected_replay_id = replay_id(&manifest_hash_value);
    if replay_id_value != expected_replay_id {
        return Err(verification_failed(format!(
            "REPLAY_ID_MISMATCH: stored {replay_id_value} does not match computed {expected_replay_id}"
        )));
    }
    if check_derived_values {
        let expected_config_fingerprint = replay_config_fingerprint();
        if body.replay_config_fingerprint != expected_config_fingerprint {
            return Err(verification_failed(format!(
                "REPLAY_CONFIG_FINGERPRINT_MISMATCH: stored {} does not match computed {expected_config_fingerprint}",
                body.replay_config_fingerprint
            )));
        }
        if body.input_evidence_hash != body.output_stream_hash {
            return Err(verification_failed(format!(
                "OUTPUT_HASH_MISMATCH: input {} differs from output {}",
                body.input_evidence_hash, body.output_stream_hash
            )));
        }
    }

    let manifest = Manifest {
        body,
        manifest_hash: manifest_hash_value,
        replay_id: replay_id_value,
    };
    let canonical_format = bytes == manifest.canonical_bytes().as_slice();
    Ok(ParsedManifest {
        manifest,
        canonical_format,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hashing::{HASH_CONTRACT, STORE_SCHEMA_VERSION, source_hash};

    fn modern_body() -> ManifestBody {
        let bytes = b"{\"a\":1}\n";
        let digest = source_hash(bytes);
        ManifestBody {
            byte_count: bytes.len() as u64,
            empty_line_count: 0,
            full_source_hash: Some(digest.clone()),
            ingestion_id: format!("ing_{}", "a".repeat(32)),
            ingestion_state: IngestionState::Complete,
            input_evidence_hash: digest.clone(),
            manifest_contract: MANIFEST_CONTRACT.to_owned(),
            output_stream_hash: digest,
            record_count: 1,
            replay_config_fingerprint: replay_config_fingerprint(),
            replay_contract: REPLAY_CONTRACT.to_owned(),
            source_contract: Some(SOURCE_CONTRACT.to_owned()),
            status: "complete".to_owned(),
            verification_level: VerificationLevel::ModernSourceVerified,
        }
    }

    #[test]
    fn canonical_string_escaping_matches_contract() {
        let mut output = String::new();
        push_json_string(
            &mut output,
            "a\"b\\c/\u{0008}\u{000C}\n\r\t\u{0000}\u{001F}é😀",
        );
        assert_eq!(output, "\"a\\\"b\\\\c/\\b\\f\\n\\r\\t\\u0000\\u001fé😀\"");
    }

    #[test]
    fn parser_accepts_unicode_escapes_and_rejects_malformed_forms() {
        let parsed = parse_strict_object("{\"a\":\"\\u00e9\\ud83d\\ude00\\/\"}")
            .expect("escapes including surrogate pair");
        match parsed.get("a") {
            Some(ParsedValue::String(value)) => assert_eq!(value, "é😀/"),
            other => panic!("unexpected parsed value: {other:?}"),
        }
        for malformed in [
            "{\"a\":\"\\ud800\"}",
            "{\"a\":\"\\udc00\"}",
            "{\"a\":\"\\ud800\\u0041\"}",
            "{\"a\":\"\\x\"}",
            "{\"a\":\"line\nbreak\"}",
            "{\"a\":[1]}",
            "{\"a\":{\"b\":1}}",
            "{\"a\":true}",
            "{\"a\":01}",
            "{\"a\":-1}",
            "{\"a\":1.0}",
            "{\"a\":1e2}",
            "{\"a\":nullx}",
            "{\"a\":1,}",
            "{\"a\":1} trailing",
            "{\"a\":1,\"a\":2}",
            "[]",
        ] {
            assert!(
                parse_strict_object(malformed).is_err(),
                "malformed JSON accepted: {malformed}"
            );
        }
    }

    #[test]
    fn body_schema_rejects_unsupported_contracts_and_null_combinations() {
        let mut body = modern_body();
        body.ingestion_id = "ing_ABC".to_owned();
        assert_eq!(
            canonical_body_bytes(&body).expect_err("bad id").exit_code(),
            24
        );
        let mut body = modern_body();
        body.manifest_contract = "aegis.replay.manifest.v2".to_owned();
        assert_eq!(canonical_body_bytes(&body).expect_err("v2").exit_code(), 24);
        let mut body = modern_body();
        body.replay_contract = "aegis.replay.v2".to_owned();
        assert_eq!(
            canonical_body_bytes(&body)
                .expect_err("v2 replay")
                .exit_code(),
            24
        );
        let mut body = modern_body();
        body.verification_level = VerificationLevel::LegacyMigratedInternalOnly;
        assert_eq!(
            canonical_body_bytes(&body)
                .expect_err("modern fields under legacy")
                .exit_code(),
            24
        );
        let mut body = modern_body();
        body.source_contract = Some("aegis.source.v2".to_owned());
        assert_eq!(
            canonical_body_bytes(&body)
                .expect_err("unsupported source contract")
                .exit_code(),
            24
        );
        assert_ne!(HASH_CONTRACT, STORE_SCHEMA_VERSION);
    }
}
