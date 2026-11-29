use std::collections::{HashMap, HashSet};

use super::parameter::ParamValue;

pub const AVATAR_PARAMETERS_PREFIX: &str = "/avatar/parameters/";

/// Case-insensitive set of configured parameter names.
#[derive(Debug, Clone, Default)]
pub struct NameSet(HashSet<String>);

impl NameSet {
    pub fn new<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self(
            names
                .into_iter()
                .map(|n| n.as_ref().trim().to_lowercase())
                .filter(|n| !n.is_empty())
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether `address` (a full OSC path) matches any configured name. A
    /// name matches if it equals the full path, the path relative to
    /// `/avatar/parameters/` or the last path segment.
    pub fn matches(&self, address: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let full = address.to_lowercase();
        if self.0.contains(&full) {
            return true;
        }
        if let Some(rel) = full.strip_prefix(AVATAR_PARAMETERS_PREFIX) {
            if self.0.contains(rel) {
                return true;
            }
        }
        full.rsplit('/')
            .next()
            .is_some_and(|last| self.0.contains(last))
    }

    /// Sorted by address.
    pub fn matching_values(
        &self,
        values: &HashMap<String, ParamValue>,
    ) -> Vec<(String, ParamValue)> {
        let mut out: Vec<_> = values
            .iter()
            .filter(|(addr, _)| self.matches(addr))
            .map(|(addr, v)| (addr.clone(), *v))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// Trims, removes empties, de-duplicates (case-insensitive, first wins) and
/// sorts (case-insensitive) a list of parameter names.
pub fn normalize<I, S>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = HashSet::new();
    let mut out: Vec<String> = names
        .into_iter()
        .map(|n| n.as_ref().trim().to_string())
        .filter(|n| !n.is_empty() && seen.insert(n.to_lowercase()))
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_matching() {
        let set = NameSet::new(["FT/EyeSync", "toggle", "/avatar/parameters/Full"]);
        assert!(set.matches("/avatar/parameters/FT/EyeSync"));
        assert!(set.matches("/avatar/parameters/Some/Toggle"));
        assert!(set.matches("/avatar/parameters/full"));
        assert!(!set.matches("/avatar/parameters/EyeSyncX"));
        assert!(!NameSet::default().matches("/avatar/parameters/x"));
    }

    #[test]
    fn normalize_names() {
        assert_eq!(
            normalize([" b", "A", "a", "", "B "]),
            vec!["A".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn matching_values_are_sorted() {
        let values = HashMap::from([
            ("/avatar/parameters/Hue".to_string(), ParamValue::Float(0.3)),
            (
                "/avatar/parameters/Other".to_string(),
                ParamValue::Float(0.1),
            ),
        ]);
        assert_eq!(
            NameSet::new(["hue"]).matching_values(&values),
            vec![("/avatar/parameters/Hue".into(), ParamValue::Float(0.3))]
        );
    }
}
