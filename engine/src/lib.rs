//! Portable project evidence records. Hashes use raw bytes; IDs use JSON string arrays.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod actions;
pub mod anchors;
pub mod checkpoint;
pub mod checks;
pub mod context;
pub mod contracts;
pub mod control;
pub mod conventions;
pub mod debt;
pub mod delivery;
pub mod discovery;
pub mod doctor;
pub mod grounding;
pub mod hook_gap;
pub mod layers;
pub mod models;
pub mod plan;
pub mod repository;
pub mod retention;
pub mod review;
pub mod routing;
pub mod safety;
pub mod scratch;
pub mod services;
pub mod session;
pub mod skills;
pub mod standards;
pub mod telemetry;
pub mod test_honesty;
pub mod text;
pub mod ticket;
pub mod timestamp;
pub mod values;
pub mod workers;

pub const SCHEMA_VERSION: u32 = 5;
pub const PROTOCOL_VERSION: u32 = 1;

pub fn hash(bytes: &[u8]) -> String {
    hex_bytes(&Sha256::digest(bytes))
}

pub fn hex_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").expect("writing to a String succeeds");
    }
    text
}

/// SHA-256 of the JSON text, as `JSON.stringify` writes it for normalized values.
pub fn digest(value: &serde_json::Value) -> String {
    hash(&serde_json::to_vec(value).expect("JSON values serialize"))
}

/// A copy with object keys sorted by UTF-16 code units, as `canonical` in the JS engine.
pub fn canonical(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), canonical(&map[k])))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

pub fn identity(parts: &[&str]) -> String {
    hash(&serde_json::to_vec(parts).expect("string arrays serialize"))
}

pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 4096
        && !path.contains(['\\', '\0', ':'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

/// Match counts split one level below the deepest directory all `paths` share, largest
/// first; beyond `limit` groups the rest are summed under `"(other)"`. A group is a
/// directory (`name/`) or a file directly in the shared directory.
pub fn directory_counts(
    paths: &[(String, u64)],
    limit: usize,
) -> (String, serde_json::Map<String, serde_json::Value>) {
    fn directories(path: &str) -> Vec<&str> {
        let mut parts: Vec<&str> = path.split('/').collect();
        parts.pop();
        parts
    }
    let mut shared = paths
        .first()
        .map(|(p, _)| directories(p))
        .unwrap_or_default();
    for (path, _) in paths {
        let parts = directories(path);
        let common = shared
            .iter()
            .zip(&parts)
            .take_while(|(a, b)| a == b)
            .count();
        shared.truncate(common);
    }
    let mut groups = std::collections::BTreeMap::<String, u64>::new();
    for (path, count) in paths {
        let rest: Vec<&str> = path.split('/').skip(shared.len()).collect();
        let group = if rest.len() > 1 {
            format!("{}/", rest[0])
        } else {
            rest[0].to_string()
        };
        *groups.entry(group).or_default() += count;
    }
    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut counts = serde_json::Map::new();
    let mut other = 0;
    for (index, (group, count)) in ordered.into_iter().enumerate() {
        if index < limit {
            counts.insert(group, count.into());
        } else {
            other += count;
        }
    }
    if other > 0 {
        counts.insert("(other)".into(), other.into());
    }
    let prefix = shared.iter().map(|part| format!("{part}/")).collect();
    (prefix, counts)
}

/// What an evidence row of `kind` rests on: `parsed` when the parse itself establishes it (a
/// declaration, an import statement, a section, a link, a key), `name` when it only spells
/// the asked name (a call or reference token, a code-span mention) and may mean another
/// declaration of that name. Derived from the kind, so stored evidence needs no new field.
pub fn basis(kind: &str) -> &'static str {
    if kind.ends_with("-syntax") || kind == "md:mention" {
        "name"
    } else {
        "parsed"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Evidence {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub line: usize,
    pub column: usize,
    pub start_byte: usize,
    pub end_byte: usize,
    /// Provider-defined syntax target; not a resolved runtime relationship.
    pub target: Option<String>,
    /// Same-source lexical declaration ID; not a resolved call target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Extraction {
    pub path: String,
    pub hash: String,
    pub provider: String,
    pub evidence: Vec<Evidence>,
    /// The source did not parse cleanly: evidence covers what lies outside syntax errors, and
    /// the source is still searched literally.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

impl Extraction {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_path(&self.path)
            || self.provider.is_empty()
            || self.provider.len() > 256
            || !values::lower_hex(&self.hash, 64)
            || self.evidence.len() > 20_000
        {
            return Err("invalid extraction binding".into());
        }
        let mut ids = std::collections::HashMap::new();
        for item in &self.evidence {
            if item.line == 0
                || item.column == 0
                || item.start_byte >= item.end_byte
                || item.name.len() > 4096
                || item.kind.is_empty()
                || item.kind.len() > 128
                || item.target.as_ref().is_some_and(|s| s.len() > 4096)
                || item
                    .container
                    .as_ref()
                    .is_some_and(|s| !values::lower_hex(s, 64) || s == &item.id)
                || item.id
                    != identity(&[
                        &self.path,
                        &self.provider,
                        &item.kind,
                        &item.name,
                        &item.start_byte.to_string(),
                    ])
                || ids.insert(&item.id, item).is_some()
            {
                return Err("invalid evidence record".into());
            }
        }
        for item in &self.evidence {
            if let Some(container) = &item.container {
                let owner = ids.get(container).ok_or("missing evidence container")?;
                if owner.start_byte > item.start_byte || owner.end_byte < item.end_byte {
                    return Err("evidence container does not enclose source range".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hex_encoding_preserves_leading_zeros_and_lowercase() {
        assert_eq!(hex_bytes(&[]), "");
        assert_eq!(hex_bytes(&[0, 1, 15, 16, 128, 255]), "00010f1080ff");
    }

    #[test]
    fn identities_are_framed_and_replayable() {
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(identity(&["a", "bc"]), hash(br#"["a","bc"]"#));
        assert_ne!(identity(&["a", "bc"]), identity(&["ab", "c"]));
        for path in ["/tmp/a", "../a", "a/../b", "a\\b", "C:/a", "a//b"] {
            assert!(!valid_path(path));
        }
        assert!(valid_path("src/hello world.mjs"));
    }

    #[test]
    fn directory_counts_split_below_the_shared_directory() {
        let paths = |list: &[(&str, u64)]| {
            list.iter()
                .map(|(p, n)| (p.to_string(), *n))
                .collect::<Vec<_>>()
        };
        let (prefix, counts) = directory_counts(
            &paths(&[
                ("m/src/main/A.java", 2),
                ("m/src/test/B.java", 5),
                ("m/src/test/x/C.java", 1),
                ("m/src/D.java", 2),
            ]),
            8,
        );
        assert_eq!(prefix, "m/src/");
        assert_eq!(
            serde_json::Value::Object(counts).to_string(),
            r#"{"test/":6,"D.java":2,"main/":2}"#
        );
        let (prefix, counts) = directory_counts(&paths(&[("a.js", 1), ("b/c.js", 3)]), 1);
        assert_eq!(prefix, "");
        assert_eq!(
            serde_json::Value::Object(counts).to_string(),
            r#"{"b/":3,"(other)":1}"#
        );
        let (prefix, counts) = directory_counts(&paths(&[("a/b.js", 1)]), 8);
        assert_eq!((prefix.as_str(), counts.len()), ("a/", 1));
    }

    #[test]
    fn extraction_hashes_are_lowercase_as_stored() {
        let id = identity(&["a.js", "p", "function", "f", "0"]);
        let evidence = |container: Option<String>| Evidence {
            id: id.clone(),
            kind: "function".into(),
            name: "f".into(),
            line: 1,
            column: 1,
            start_byte: 0,
            end_byte: 1,
            target: None,
            container,
        };
        let extraction = |hash: String, container| Extraction {
            path: "a.js".into(),
            hash,
            provider: "p".into(),
            evidence: vec![evidence(container)],
            partial: false,
        };
        let digest = hash(b"a");
        assert!(extraction(digest.clone(), None).validate().is_ok());
        // Reuse compares the stored hash byte for byte, so an uppercase binding never matches.
        assert!(extraction(digest.to_uppercase(), None).validate().is_err());
        assert!(
            extraction(digest.clone(), Some(digest.to_uppercase()))
                .validate()
                .is_err()
        );
    }
}
