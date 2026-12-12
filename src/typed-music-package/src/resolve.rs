//! Which version of each package a project gets: minimal version selection (Go's MVS).
//!
//! Each requirement asks for the least version it allows that exists: `jazz = "1.2"`
//! asks for 1.2.0 if it is tagged, else the next one up. Of all the versions asked for,
//! by the project and by every package it reaches, the greatest one of each package is
//! taken. Nothing newer than someone asked for is ever taken, so the same manifests give
//! the same versions on any day, and a song does not start sounding different because a
//! package put out a new release: that takes `typed-music update`.
//!
//! Versions that are not compatible (`1.x` and `2.x`, or `0.3.x` and `0.4.x`) are
//! different packages, which can both be in a project under different names. std is
//! one package whatever its version, since its modules have one name each (`std/chord`).
//! A version that does not answer every requirement on it (`~1.2` when someone else
//! needs 1.3) is an error, not a guess.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use semver::Version;
use typed_music_diagnostics::Message;
use typed_music_semantics::LANGUAGE_VERSION;
use typed_music_semantics::program::STD_VERSION;

use crate::lock::{LOCK_FORMAT, Lock, LockedPackage};
use crate::manifest::{Dependency, Manifest, STD, Source};
use crate::remote::{Remote, Snapshot};
use crate::version::{compatibility, floor, least_matching, version_tag};

/// The versions taken, and the files of the packages read on the way.
pub struct Resolution {
    pub lock: Lock,
    /// By package id.
    pub snapshots: HashMap<String, Snapshot>,
}

/// The packages one version is taken for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Group {
    Std,
    Git { git: String, path: String, tag_prefix: String, compatibility: String },
}

impl Group {
    fn of(source: &Source, version: &Version) -> Group {
        if source.is_std {
            Group::Std
        } else {
            Group::Git {
                git: source.git.clone(),
                path: source.path.clone(),
                tag_prefix: source.tag_prefix.clone(),
                compatibility: compatibility(version),
            }
        }
    }
}

/// One version of one package, as read.
struct Node {
    source: Source,
    tag: String,
    /// Empty for the compiled-in std.
    snapshot: Option<Snapshot>,
    name: Option<String>,
    /// Its dependencies: name, requirement, and what it asks for.
    requirements: Vec<(String, Dependency, Group, Version)>,
}

/// Who asked: the project, or a version of a package.
type Asker = Option<(Group, Version)>;

struct Resolver<'r> {
    remote: &'r mut dyn Remote,
    versions: HashMap<Source, BTreeMap<Version, (String, String)>>,
    nodes: BTreeMap<(Group, Version), Node>,
    /// Who first asked for each version, for messages.
    asked_by: HashMap<(Group, Version), String>,
}

/// Whether std at `version` is the one compiled in, needing nothing fetched.
pub fn is_compiled_in_std(version: &Version) -> bool {
    Version::parse(STD_VERSION).is_ok_and(|compiled| &compiled == version)
}

fn language_version() -> Version {
    Version::parse(LANGUAGE_VERSION).expect("the crate version is semver")
}

impl Resolver<'_> {
    fn versions(&mut self, source: &Source) -> Result<&BTreeMap<Version, (String, String)>, Message> {
        if !self.versions.contains_key(source) {
            let mut found = self.remote.versions(source)?;
            if source.is_std {
                // the compiled-in std is there even before it is tagged
                let compiled = Version::parse(STD_VERSION).expect("STD_VERSION is semver");
                found.entry(compiled.clone()).or_insert_with(|| (version_tag(&compiled, &source.tag_prefix), String::new()));
            }
            self.versions.insert(source.clone(), found);
        }
        Ok(&self.versions[source])
    }

    /// The least existing version a requirement allows.
    fn least(&mut self, name: &str, dependency: &Dependency) -> Result<(Version, String), Message> {
        let source = &dependency.source;
        if source.is_std
            && let Some(least) = floor(&dependency.requirement)
            && is_compiled_in_std(&least)
        {
            // nothing below the floor can match, and the floor is compiled in
            return Ok((least.clone(), version_tag(&least, &source.tag_prefix)));
        }
        let versions = self.versions(source)?;
        match least_matching(versions.keys(), &dependency.requirement) {
            Some(version) => Ok((version.clone(), versions[version].0.clone())),
            None => Err(Message::key("package.no_matching_version")
                .arg("package", name)
                .arg("url", &source.git)
                .arg("requirement", &dependency.requirement_text)
                .arg("prefix", &source.tag_prefix)
                .list("versions", &versions.keys().map(Version::to_string).collect::<Vec<_>>())),
        }
    }

    /// Reads a version of a package: its manifest, and what it asks for.
    fn read(&mut self, name: &str, source: &Source, version: &Version, tag: &str) -> Result<Node, Message> {
        let snapshot = if source.is_std && is_compiled_in_std(version) {
            None
        } else {
            Some(self.remote.snapshot(source, tag)?)
        };
        let manifest = match snapshot.as_ref().and_then(Snapshot::manifest) {
            Some(text) => Manifest::parse(&text).map_err(|error| {
                Message::key("package.package_manifest_invalid")
                    .arg("package", name)
                    .arg("version", version)
                    .arg("error", error)
            })?,
            None => Manifest {
                name: None,
                typed_music: None,
                dependencies: BTreeMap::new(),
            },
        };
        if let Some(required) = &manifest.typed_music
            && !required.matches(&language_version())
        {
            return Err(Message::key("package.package_needs_toolchain")
                .arg("package", name)
                .arg("version", version)
                .arg("required", required)
                .arg("current", LANGUAGE_VERSION));
        }
        let mut requirements = Vec::new();
        for (dependency_name, dependency) in manifest.dependencies {
            let (least, _) = self.least(&dependency_name, &dependency)?;
            let group = Group::of(&dependency.source, &least);
            requirements.push((dependency_name, dependency, group, least));
        }
        Ok(Node {
            source: source.clone(),
            tag: tag.to_string(),
            snapshot,
            name: manifest.name,
            requirements,
        })
    }

    fn describe(&self, asker: &Asker) -> String {
        match asker {
            None => "the project".to_string(),
            Some(key) => {
                let node = &self.nodes[key];
                let name = node.name.clone().unwrap_or_else(|| node.source.git.clone());
                format!("{name} {}", key.1)
            }
        }
    }
}

/// Takes a version of every package the manifest reaches.
pub fn resolve(manifest: &Manifest, remote: &mut dyn Remote) -> Result<Resolution, Message> {
    let mut resolver = Resolver {
        remote,
        versions: HashMap::new(),
        nodes: BTreeMap::new(),
        asked_by: HashMap::new(),
    };

    // the project's requirements, then everything they reach, breadth first
    let mut roots = Vec::new();
    let mut queue: VecDeque<(String, Source, Version, String)> = VecDeque::new();
    for (name, dependency) in &manifest.dependencies {
        let (least, tag) = resolver.least(name, dependency)?;
        let group = Group::of(&dependency.source, &least);
        roots.push((name.clone(), dependency.clone(), group.clone(), least.clone()));
        resolver.asked_by.entry((group, least.clone())).or_insert_with(|| "the project".to_string());
        queue.push_back((name.clone(), dependency.source.clone(), least, tag));
    }
    while let Some((name, source, version, tag)) = queue.pop_front() {
        let key = (Group::of(&source, &version), version.clone());
        if resolver.nodes.contains_key(&key) {
            continue;
        }
        let node = resolver.read(&name, &source, &version, &tag)?;
        let requirements: Vec<(String, Dependency, Group, Version)> = node.requirements.clone();
        resolver.nodes.insert(key.clone(), node);
        let asker = resolver.describe(&Some(key));
        for (dependency_name, dependency, group, least) in &requirements {
            resolver.asked_by.entry((group.clone(), least.clone())).or_insert_with(|| asker.clone());
            let tag = version_tag(least, &dependency.source.tag_prefix);
            let tag = resolver
                .versions
                .get(&dependency.source)
                .and_then(|versions| versions.get(least))
                .map(|(tag, _)| tag.clone())
                .unwrap_or(tag);
            queue.push_back((dependency_name.clone(), dependency.source.clone(), least.clone(), tag));
        }
    }

    // the greatest version asked for, of each package
    let mut taken: BTreeMap<Group, Version> = BTreeMap::new();
    for (group, version) in resolver.nodes.keys() {
        let entry = taken.entry(group.clone()).or_insert_with(|| version.clone());
        if version > entry {
            *entry = version.clone();
        }
    }

    // the packages reached through the versions taken, with an id each
    let mut ids: HashMap<Group, String> = HashMap::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut give_id = |group: &Group, name: &str, ids: &mut HashMap<Group, String>| {
        if ids.contains_key(group) {
            return;
        }
        let base = if *group == Group::Std { STD.to_string() } else { name.to_string() };
        let mut id = base.clone();
        let mut counter = 2;
        while used.contains(&id) || (id == STD && *group != Group::Std) {
            id = format!("{base}-{counter}");
            counter += 1;
        }
        used.insert(id.clone());
        ids.insert(group.clone(), id);
    };
    let mut reached: Vec<Group> = Vec::new();
    let mut checks: Vec<(Asker, String, Dependency, Group)> = Vec::new();
    for (name, dependency, group, _) in &roots {
        give_id(group, name, &mut ids);
        if !reached.contains(group) {
            reached.push(group.clone());
        }
        checks.push((None, name.clone(), dependency.clone(), group.clone()));
    }
    let mut next = 0;
    while next < reached.len() {
        let group = reached[next].clone();
        next += 1;
        let key = (group.clone(), taken[&group].clone());
        for (name, dependency, dependency_group, _) in &resolver.nodes[&key].requirements {
            give_id(dependency_group, name, &mut ids);
            if !reached.contains(dependency_group) {
                reached.push(dependency_group.clone());
            }
            checks.push((Some(key.clone()), name.clone(), dependency.clone(), dependency_group.clone()));
        }
    }

    // every requirement on a package must allow the version taken
    for (asker, name, dependency, group) in &checks {
        let version = &taken[group];
        if !dependency.requirement.matches(version) {
            let other = resolver.asked_by.get(&(group.clone(), version.clone())).cloned().unwrap_or_default();
            return Err(Message::key("package.conflict")
                .arg("by", resolver.describe(asker))
                .arg("package", name)
                .arg("requirement", &dependency.requirement_text)
                .arg("other", other)
                .arg("version", version));
        }
    }

    let mut lock = Lock {
        version: LOCK_FORMAT,
        dependencies: roots.iter().map(|(name, _, group, _)| (name.clone(), ids[group].clone())).collect(),
        packages: Vec::new(),
    };
    let mut snapshots = HashMap::new();
    for group in &reached {
        let version = &taken[group];
        let node = resolver.nodes.remove(&(group.clone(), version.clone())).expect("a version taken was read");
        let id = ids[group].clone();
        let name = if *group == Group::Std { STD.to_string() } else { node.name.clone().unwrap_or_else(|| id.clone()) };
        let (commit, tree) = node
            .snapshot
            .as_ref()
            .map(|snapshot| (snapshot.commit.clone(), snapshot.tree.clone()))
            .unwrap_or_default();
        lock.packages.push(LockedPackage {
            id: id.clone(),
            name,
            version: version.to_string(),
            git: node.source.git.clone(),
            path: node.source.path.clone(),
            tag: node.tag.clone(),
            commit,
            tree,
            dependencies: node
                .requirements
                .iter()
                .map(|(name, _, group, _)| (name.clone(), ids[group].clone()))
                .collect(),
        });
        if let Some(snapshot) = node.snapshot {
            snapshots.insert(id, snapshot);
        }
    }
    lock.packages.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Resolution { lock, snapshots })
}

#[cfg(test)]
mod tests {
    use typed_music_diagnostics::Catalog;

    use super::*;
    use crate::remote::MemoryRemote;

    const JAZZ: &str = "https://example.com/tm-jazz";
    const VOICING: &str = "https://example.com/tm-voicing";

    fn manifest(text: &str) -> Manifest {
        Manifest::parse(text).unwrap()
    }

    fn versions(lock: &Lock) -> Vec<(String, String)> {
        lock.packages.iter().map(|package| (package.id.clone(), package.version.clone())).collect()
    }

    fn remote() -> MemoryRemote {
        let mut remote = MemoryRemote::default();
        for version in ["1.0.0", "1.1.0", "1.2.0", "1.3.0", "2.0.0"] {
            remote.publish(VOICING, version, &[("typed-music.toml", "[package]\nname = \"voicing\""), ("drop2.tm", "")]);
        }
        let jazz = |voicing: &str| format!("[package]\nname = \"jazz\"\n[dependencies]\nvoicing = {{ git = \"{VOICING}\", version = \"{voicing}\" }}");
        remote.publish(JAZZ, "1.0.0", &[("typed-music.toml", &jazz("1.1")), ("ii-v.tm", "")]);
        remote.publish(JAZZ, "1.1.0", &[("typed-music.toml", &jazz("1.2")), ("ii-v.tm", "")]);
        remote
    }

    #[test]
    fn the_least_version_asked_for_is_taken() {
        let mut remote = remote();
        let resolution = resolve(&manifest(&format!("[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1\" }}")), &mut remote).unwrap();
        // 1.1.0 of jazz exists, but "1" asks for 1.0.0 at least, and 1.0.0 is there
        assert_eq!(versions(&resolution.lock), [("jazz".into(), "1.0.0".into()), ("voicing".into(), "1.1.0".into())]);
        assert_eq!(resolution.lock.dependencies["jazz"], "jazz");
        assert_eq!(resolution.lock.package("jazz").unwrap().dependencies["voicing"], "voicing");
        assert_eq!(resolution.lock.package("jazz").unwrap().tag, "v1.0.0");
        assert!(resolution.snapshots.contains_key("voicing"));
    }

    #[test]
    fn the_greatest_of_the_versions_asked_for_wins() {
        let mut remote = remote();
        let text = format!(
            "[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1.1\" }}\nvoice = {{ git = \"{VOICING}\", version = \"1.0\" }}"
        );
        let resolution = resolve(&manifest(&text), &mut remote).unwrap();
        // the project asks for voicing 1.0.0, jazz 1.1.0 for 1.2.0: 1.2.0, under the project's name
        assert_eq!(versions(&resolution.lock), [("jazz".into(), "1.1.0".into()), ("voice".into(), "1.2.0".into())]);
        assert_eq!(resolution.lock.package("jazz").unwrap().dependencies["voicing"], "voice");
    }

    #[test]
    fn incompatible_versions_are_different_packages() {
        let mut remote = remote();
        let text = format!(
            "[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1.0\" }}\nvoicing = {{ git = \"{VOICING}\", version = \"2\" }}"
        );
        let resolution = resolve(&manifest(&text), &mut remote).unwrap();
        assert_eq!(
            versions(&resolution.lock),
            [("jazz".into(), "1.0.0".into()), ("voicing".into(), "2.0.0".into()), ("voicing-2".into(), "1.1.0".into())]
        );
        assert_eq!(resolution.lock.package("jazz").unwrap().dependencies["voicing"], "voicing-2");
    }

    #[test]
    fn a_version_that_breaks_a_requirement_is_an_error() {
        let mut remote = remote();
        let text = format!(
            "[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1.1\" }}\nvoicing = {{ git = \"{VOICING}\", version = \"~1.1\" }}"
        );
        let error = resolve(&manifest(&text), &mut remote).err().unwrap();
        let text = Catalog::for_language("en").render(&error);
        assert!(text.contains("the project needs voicing ~1.1") && text.contains("jazz 1.1.0 needs 1.2.0"), "{text}");
    }

    #[test]
    fn a_requirement_no_tag_meets_is_an_error() {
        let mut remote = remote();
        let error = resolve(&manifest(&format!("[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"3\" }}")), &mut remote)
            .err()
            .unwrap();
        let text = Catalog::for_language("en").render(&error);
        assert!(text.contains("1.0.0, 1.1.0"), "{text}");
    }

    #[test]
    fn the_compiled_in_std_needs_nothing_fetched() {
        let mut remote = MemoryRemote::default();
        let resolution = resolve(&manifest(&format!("[dependencies]\nstd = \"{STD_VERSION}\"")), &mut remote).unwrap();
        let std = resolution.lock.package("std").unwrap();
        assert_eq!(std.version, STD_VERSION);
        assert_eq!(std.tag, format!("std-v{STD_VERSION}"));
        assert!(std.commit.is_empty());
        assert_eq!(remote.snapshots_taken, 0);
    }

    #[test]
    fn std_can_be_pinned_to_another_version() {
        let mut remote = MemoryRemote::default();
        let git = Source::std(None).git;
        let manifest_text = format!("[package]\nname = \"std\"\ntyped-music = \"{LANGUAGE_VERSION}\"");
        remote.publish(&git, "0.0.9", &[("typed-music.toml", manifest_text.as_str()), ("chord.tm", "")]);
        let resolution = resolve(&manifest("[dependencies]\nstd = \"=0.0.9\""), &mut remote).unwrap();
        let std = resolution.lock.package("std").unwrap();
        assert_eq!((std.version.as_str(), std.tag.as_str()), ("0.0.9", "std-v0.0.9"));
        assert!(!std.commit.is_empty());
        assert!(resolution.snapshots["std"].files.iter().any(|(path, _)| path == "chord.tm"));
    }

    #[test]
    fn a_package_for_a_newer_toolchain_is_refused() {
        let mut remote = MemoryRemote::default();
        remote.publish(JAZZ, "1.0.0", &[("typed-music.toml", "[package]\nname = \"jazz\"\ntyped-music = \"99\"")]);
        let error = resolve(&manifest(&format!("[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1\" }}")), &mut remote)
            .err()
            .unwrap();
        assert_eq!(error.key, "package.package_needs_toolchain");
    }
}
