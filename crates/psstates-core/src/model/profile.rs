use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::parameter::ParamValue;
use super::parameter_names::NameSet;
use crate::error::{CoreError, Result};
use crate::util::unix_now;

/// In characters, not bytes.
pub const MAX_PROFILE_NAME_LEN: usize = 128;

/// Parameter values keyed by full OSC address.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
    #[serde(default)]
    pub parameters: BTreeMap<String, ParamValue>,
}

impl Profile {
    pub fn new(name: impl Into<String>, parameters: BTreeMap<String, ParamValue>) -> Self {
        let now = unix_now();
        Self {
            name: name.into(),
            created_at: Some(now),
            updated_at: Some(now),
            parameters,
        }
    }

    /// The values to send when applying this profile.
    pub fn values_except(&self, excluded: &NameSet) -> Vec<(String, ParamValue)> {
        self.parameters
            .iter()
            .filter(|(addr, _)| !excluded.matches(addr))
            .map(|(addr, v)| (addr.clone(), *v))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveDirection {
    Up,
    Down,
}

pub fn validate_profile_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("Profile name is required"));
    }
    if name.chars().count() > MAX_PROFILE_NAME_LEN {
        return Err(CoreError::invalid(format!(
            "Profile name must be at most {MAX_PROFILE_NAME_LEN} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(CoreError::invalid(
            "Profile name must not contain control characters",
        ));
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_name_validation() {
        assert!(validate_profile_name("").is_err());
        assert!(validate_profile_name("a\nb").is_err());
        assert!(validate_profile_name(&"x".repeat(200)).is_err());
        // Characters that were invalid as Windows file names are fine now.
        assert_eq!(validate_profile_name(" a/b:c* ").unwrap(), "a/b:c*");
    }

    #[test]
    fn excluded_values_are_not_sent() {
        let profile = Profile::new(
            "p",
            BTreeMap::from([
                ("/avatar/parameters/Keep".into(), ParamValue::Int(1)),
                ("/avatar/parameters/FT/Drop".into(), ParamValue::Int(2)),
            ]),
        );
        assert_eq!(
            profile.values_except(&NameSet::new(["Drop"])),
            vec![("/avatar/parameters/Keep".into(), ParamValue::Int(1))]
        );
    }
}
