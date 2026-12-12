//! `typed-music.lock`: the exact version, commit and tree of every package, so that a
//! song sounds the same on every machine and every day.
//!
//! The versions follow from the manifests alone (see [`crate::resolve`]); the lock is
//! what makes them checkable: a tag that is moved to another commit, or a package whose
//! files are not what they were, is refused when fetching.

use std::collections::BTreeMap;
use std::path::Path;

use semver::Version;
use serde::{Deserialize, Serialize};
use typed_music_diagnostics::Message;

use crate::manifest::{Manifest, STD};

pub const LOCK_FORMAT: u32 = 1;

const HEADER: &str = "# Written by `typed-music fetch`; do not edit it by hand.\n\n";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    pub version: u32,
    /// The project's dependencies: the name it imports with, to the package's id.
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    #[serde(default, rename = "package")]
    pub packages: Vec<LockedPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct LockedPackage {
    /// Unique in the lock: what its modules are called, `@<id>/...`. `std` for std.
    pub id: String,
    pub name: String,
    pub version: String,
    pub git: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    pub tag: String,
    /// Empty for std when the compiled-in copy was used and nothing was fetched.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit: String,
    /// The git tree of the package's directory: its files, hashed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tree: String,
    /// The package's own dependencies: name to id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, String>,
}

impl LockedPackage {
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }

    pub fn is_std(&self) -> bool {
        self.id == STD
    }
}

impl Lock {
    pub fn read(path: &Path) -> Result<Option<Lock>, Message> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(Message::key("package.cannot_read").arg("path", path.display()).arg("error", error));
            }
        };
        let lock: Lock = toml::from_str(&text).map_err(|error| {
            Message::key("package.lock_invalid").arg("path", path.display()).arg("error", error.message())
        })?;
        if lock.version != LOCK_FORMAT {
            return Err(Message::key("package.lock_invalid")
                .arg("path", path.display())
                .arg("error", format!("format {} is not {LOCK_FORMAT}", lock.version)));
        }
        Ok(Some(lock))
    }

    pub fn write(&self, path: &Path) -> Result<(), Message> {
        let text = format!("{HEADER}{}", toml::to_string(self).expect("a lock is plain data"));
        std::fs::write(path, text)
            .map_err(|error| Message::key("package.cannot_write").arg("path", path.display()).arg("error", error))
    }

    pub fn package(&self, id: &str) -> Option<&LockedPackage> {
        self.packages.iter().find(|package| package.id == id)
    }

    /// Whether the lock still answers the manifest: the same dependencies, from the same
    /// places, at versions their requirements allow. When not, fetching resolves again.
    pub fn answers(&self, manifest: &Manifest) -> bool {
        if self.version != LOCK_FORMAT || self.dependencies.len() != manifest.dependencies.len() {
            return false;
        }
        manifest.dependencies.iter().all(|(name, dependency)| {
            let Some(package) = self.dependencies.get(name).and_then(|id| self.package(id)) else {
                return false;
            };
            let same_place = dependency.source.is_std == package.is_std()
                && (dependency.source.is_std || (package.git == dependency.source.git && package.path == dependency.source.path))
                && package.tag.strip_prefix(&dependency.source.tag_prefix) == Some(package.version.as_str());
            same_place && package.version().is_some_and(|version| dependency.requirement.matches(&version))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock() -> Lock {
        Lock {
            version: LOCK_FORMAT,
            dependencies: BTreeMap::from([("jazz".to_string(), "jazz".to_string())]),
            packages: vec![LockedPackage {
                id: "jazz".to_string(),
                name: "jazz".to_string(),
                version: "1.2.3".to_string(),
                git: "https://example.com/tm-jazz".to_string(),
                path: String::new(),
                tag: "v1.2.3".to_string(),
                commit: "abc".to_string(),
                tree: "def".to_string(),
                dependencies: BTreeMap::new(),
            }],
        }
    }

    #[test]
    fn a_lock_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("typed-music.lock");
        lock().write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Written by"));
        assert!(text.contains("[[package]]"), "{text}");
        assert_eq!(Lock::read(&path).unwrap(), Some(lock()));
        assert_eq!(Lock::read(&dir.path().join("none")).unwrap(), None);
    }

    #[test]
    fn whether_a_lock_answers_a_manifest() {
        let manifest = |version: &str, git: &str| {
            Manifest::parse(&format!("[dependencies]\njazz = {{ git = \"{git}\", version = \"{version}\" }}")).unwrap()
        };
        let git = "https://example.com/tm-jazz";
        assert!(lock().answers(&manifest("1.2", git)));
        assert!(lock().answers(&manifest("1.0", git)));
        assert!(!lock().answers(&manifest("1.3", git)));
        assert!(!lock().answers(&manifest("1.2", "https://example.com/other")));
        assert!(!lock().answers(&Manifest::parse("").unwrap()));
    }
}
