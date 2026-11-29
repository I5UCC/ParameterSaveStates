use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::parameter::ParamValue;
use super::parameter_names::{NameSet, AVATAR_PARAMETERS_PREFIX};
use super::profile::Profile;
use crate::error::{CoreError, Result};

/// A parameter that is always sent with a fixed value (after applying a
/// profile and after switching avatars).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixedParam {
    /// Parameter name: full OSC path, path relative to `/avatar/parameters/`
    /// or a bare parameter name.
    pub name: String,
    pub value: ParamValue,
}

impl FixedParam {
    pub fn new(name: impl Into<String>, value: ParamValue) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }

    pub fn address(&self) -> String {
        let name = self.name.trim();
        if name.starts_with('/') {
            name.to_string()
        } else {
            format!("{AVATAR_PARAMETERS_PREFIX}{name}")
        }
    }
}

/// Trims names, rejects empty names, de-duplicates case-insensitively (last
/// wins) and sorts by name.
pub fn normalize(params: Vec<FixedParam>) -> Result<Vec<FixedParam>> {
    let mut map: BTreeMap<String, FixedParam> = BTreeMap::new();
    for p in params {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::invalid("Fixed parameter name is required"));
        }
        if let ParamValue::Float(v) = p.value {
            if !v.is_finite() {
                return Err(CoreError::invalid(format!(
                    "'{v}' is not a valid float for '{name}'"
                )));
            }
        }
        map.insert(name.to_lowercase(), FixedParam::new(name, p.value));
    }
    Ok(map.into_values().collect())
}

/// Global fixed parameters merged with per-avatar ones; the avatar entry wins
/// on a (case-insensitive) name clash. Result is sorted by name.
pub fn effective(global: &[FixedParam], avatar: &[FixedParam]) -> Vec<FixedParam> {
    let mut map: BTreeMap<String, FixedParam> = BTreeMap::new();
    for p in global.iter().chain(avatar) {
        let name = p.name.trim();
        if !name.is_empty() {
            map.insert(name.to_lowercase(), FixedParam::new(name, p.value));
        }
    }
    map.into_values().collect()
}

pub fn messages(fixed: &[FixedParam]) -> Vec<(String, ParamValue)> {
    fixed.iter().map(|p| (p.address(), p.value)).collect()
}

/// Takes the values for `names` from a saved profile. Unknown names are omitted.
pub fn resolve_from_profile(profile: &Profile, names: &[String]) -> Vec<FixedParam> {
    names
        .iter()
        .filter_map(|name| {
            let set = NameSet::new([name]);
            profile
                .parameters
                .iter()
                .find(|(addr, _)| set.matches(addr))
                .map(|(_, v)| FixedParam::new(name.trim(), *v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_values_win_and_names_normalize() {
        let global = vec![
            FixedParam::new("A", ParamValue::Int(1)),
            FixedParam::new("B", ParamValue::Int(1)),
        ];
        let avatar = vec![FixedParam::new("a", ParamValue::Int(2))];
        assert_eq!(
            effective(&global, &avatar),
            vec![
                FixedParam::new("a", ParamValue::Int(2)),
                FixedParam::new("B", ParamValue::Int(1)),
            ]
        );
        assert!(normalize(vec![FixedParam::new(" ", ParamValue::Int(0))]).is_err());
        let norm = normalize(vec![
            FixedParam::new("z", ParamValue::Int(0)),
            FixedParam::new(" Z ", ParamValue::Int(5)),
            FixedParam::new("a", ParamValue::Bool(true)),
        ])
        .unwrap();
        assert_eq!(
            norm,
            vec![
                FixedParam::new("a", ParamValue::Bool(true)),
                FixedParam::new("Z", ParamValue::Int(5)),
            ]
        );
    }

    #[test]
    fn address() {
        let at = |name: &str| FixedParam::new(name, ParamValue::Int(0)).address();
        assert_eq!(at("X"), "/avatar/parameters/X");
        assert_eq!(at("/custom/X"), "/custom/X");
    }

    #[test]
    fn resolves_values_from_a_profile() {
        let profile = Profile::new(
            "p",
            BTreeMap::from([("/avatar/parameters/FT/Drop".into(), ParamValue::Int(2))]),
        );
        let fixed = resolve_from_profile(&profile, &["ft/drop".into(), "Missing".into()]);
        assert_eq!(fixed, vec![FixedParam::new("ft/drop", ParamValue::Int(2))]);
    }
}
