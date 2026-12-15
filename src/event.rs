use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::fmt;

/// Error returned when an identifier does not match its documented shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdError {
    expected: &'static str,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected {}", self.expected)
    }
}

impl std::error::Error for IdError {}

fn is_lower_hex_128(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

/// Logical event identity. It is independent of any mutable representation content.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct EventId(String);

impl EventId {
    pub fn parse(value: impl Into<String>) -> Result<Self, IdError> {
        let value = value.into();
        match value.strip_prefix("evt_") {
            Some(hex) if is_lower_hex_128(hex) => Ok(Self(value)),
            _ => Err(IdError {
                expected: "evt_ followed by 32 lowercase hexadecimal characters",
            }),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for EventId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(value).map_err(serde::de::Error::custom)
    }
}

/// Identity of one concrete representation of an event.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct RecordId(String);

impl RecordId {
    pub fn parse(value: impl Into<String>) -> Result<Self, IdError> {
        let value = value.into();
        match value.strip_prefix("rec_") {
            Some(hex) if is_lower_hex_128(hex) => Ok(Self(value)),
            _ => Err(IdError {
                expected: "rec_ followed by 32 lowercase hexadecimal characters",
            }),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for RecordId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(value).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Fixture,
    Jsonl,
    Log,
    Auditd,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SequenceOrigin {
    Source,
    Reader,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub kind: SourceKind,
    pub name: String,
    /// Monotonic sequence declared by the source, or assigned by the reader.
    pub sequence: u64,
    pub sequence_origin: SequenceOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaType {
    #[serde(rename = "application/json")]
    Json,
    #[serde(rename = "text/plain")]
    Text,
}

/// Exact UTF-8 text received from the source. It is never derived from `interpreted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginalContent {
    pub media_type: MediaType,
    pub text: String,
}

fn deserialize_required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Phase 1 event envelope. Normalization, timestamps, and provenance are intentionally absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub schema_version: String,
    pub event_id: EventId,
    pub record_id: RecordId,
    /// Required field: `null` for an original representation, otherwise its parent record.
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub parent_record_id: Option<RecordId>,
    pub source: Source,
    pub event_type: String,
    pub original: OriginalContent,
    /// Optional parsed meaning of `original`; never replaces the original text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpreted: Option<Map<String, Value>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_id_accepts_documented_shape() {
        let id = EventId::parse("evt_0123456789abcdef0123456789abcdef").expect("valid id");
        assert_eq!(id.as_str(), "evt_0123456789abcdef0123456789abcdef");
    }

    #[test]
    fn event_id_rejects_wrong_prefix_uppercase_or_length() {
        for invalid in [
            "rec_0123456789abcdef0123456789abcdef",
            "evt_0123456789ABCDEF0123456789abcdef",
            "evt_0123456789abcdef",
            "evt_0123456789abcdef0123456789abcdef0",
        ] {
            assert!(
                EventId::parse(invalid).is_err(),
                "{invalid} should be rejected"
            );
        }
    }

    #[test]
    fn record_id_accepts_documented_shape() {
        let id = RecordId::parse("rec_11111111111111111111111111111111").expect("valid id");
        assert_eq!(id.as_str(), "rec_11111111111111111111111111111111");
    }

    #[test]
    fn record_id_rejects_wrong_prefix_uppercase_or_length() {
        for invalid in [
            "evt_11111111111111111111111111111111",
            "rec_1111111111111111111111111111111A",
            "rec_",
            "rec_111111111111111111111111111111111",
        ] {
            assert!(
                RecordId::parse(invalid).is_err(),
                "{invalid} should be rejected"
            );
        }
    }

    #[test]
    fn typed_event_requires_parent_field_presence() {
        let json = r#"{
            "schema_version": "aegis.event/v0.1",
            "event_id": "evt_0123456789abcdef0123456789abcdef",
            "record_id": "rec_11111111111111111111111111111111",
            "source": {"kind": "fixture", "name": "lab", "sequence": 1, "sequence_origin": "source"},
            "event_type": "process_start",
            "original": {"media_type": "text/plain", "text": "hello"}
        }"#;
        assert!(serde_json::from_str::<Event>(json).is_err());
    }
}
