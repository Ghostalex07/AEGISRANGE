use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentIdError {
    expected: &'static str,
}

impl fmt::Display for ExperimentIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected {}", self.expected)
    }
}

impl std::error::Error for ExperimentIdError {}

/// Stable experiment identifier, for example `EXP-001`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ExperimentId(String);

impl ExperimentId {
    pub fn parse(value: impl Into<String>) -> Result<Self, ExperimentIdError> {
        let value = value.into();
        let Some(rest) = value.strip_prefix("EXP-") else {
            return Err(ExperimentIdError {
                expected: "EXP- followed by uppercase letters, digits, or hyphens",
            });
        };
        let valid_rest = !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-');
        if value.len() <= 64 && valid_rest {
            Ok(Self(value))
        } else {
            Err(ExperimentIdError {
                expected: "EXP- followed by 1 to 60 uppercase letters, digits, or hyphens",
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for ExperimentId {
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
pub enum DatasetFormat {
    Jsonl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    /// Relative path checked semantically by the validator.
    pub path: String,
    pub format: DatasetFormat,
}

/// Minimal Phase 1 experiment manifest. Faults and expectations are deferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Experiment {
    pub schema_version: String,
    pub id: ExperimentId,
    pub version: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub seed: u64,
    pub dataset: Dataset,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experiment_id_accepts_documented_shape() {
        let id = ExperimentId::parse("EXP-001-A").expect("valid id");
        assert_eq!(id.as_str(), "EXP-001-A");
    }

    #[test]
    fn experiment_id_rejects_bad_prefix_characters_or_length() {
        for invalid in [
            "exp-001",
            "EXP-",
            "EXP-abc",
            "EXP-001!",
            &format!("EXP-{}", "A".repeat(61)),
        ] {
            assert!(
                ExperimentId::parse(invalid).is_err(),
                "{invalid} should be rejected"
            );
        }
    }
}
