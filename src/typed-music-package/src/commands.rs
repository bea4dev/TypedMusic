//! What `typed-music init`, `add`, `fetch` and `update` do. Each returns the lines to
//! tell the user, or the one thing that went wrong; nothing is half written: the
//! manifest and the lock change only once everything they name is in the cache.

use std::path::{Path, PathBuf};

use semver::Version;
use toml_edit::{DocumentMut, InlineTable, Item, Table, value};
use typed_music_diagnostics::Message;
use typed_music_semantics::program::STD_VERSION;

use crate::agents::write_agent_files;
use crate::cache::{install, package_dir};
use crate::lock::{Lock, LockedPackage};
use crate::manifest::{LOCK, MANIFEST, Manifest, STD, Source, is_git_url, is_package_name, template};
use crate::remote::{Remote, Snapshot};
use crate::resolve::{is_compiled_in_std, resolve};
use crate::version::{greatest_matching, parse_requirement};

/// Writes a new `typed-music.toml` in `dir`, pinning the toolchain and the std it has,
/// and the guide for AI agents beside it (see [`crate::agents`]); with a `cache`, the
/// guide points at a copy of std's sources there.
pub fn init(dir: &Path, cache: Option<&Path>) -> Result<Vec<Message>, Message> {
    let path = dir.join(MANIFEST);
    if path.exists() {
        return Err(Message::key("package.manifest_exists").arg("path", path.display()));
    }
    let name = dir
        .canonicalize()
        .ok()
        .and_then(|dir| dir.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "song".to_string());
    write(&path, &template(&name))?;
    let mut said = vec![Message::key("package.created").arg("path", path.display())];
    said.extend(write_agent_files(dir, cache, false)?);
    Ok(said)
}

/// The manifest of the project at `root`, which must have one.
fn manifest_at(root: &Path) -> Result<Manifest, Message> {
    let path = root.join(MANIFEST);
    if !path.is_file() {
        return Err(Message::key("package.no_manifest").arg("dir", root.display()));
    }
    Manifest::read(&path)
}

fn write(path: &Path, text: &str) -> Result<(), Message> {
    std::fs::write(path, text).map_err(|error| Message::key("package.cannot_write").arg("path", path.display()).arg("error", error))
}

/// Brings the cache in line with the manifest: by the lock when it still answers the
/// manifest, else by resolving again and writing a new lock.
pub fn fetch(root: &Path, remote: &mut dyn Remote, cache: &Path) -> Result<Vec<Message>, Message> {
    let manifest = manifest_at(root)?;
    let lock_path = root.join(LOCK);
    let lock = Lock::read(&lock_path)?;
    match lock {
        Some(lock) if lock.answers(&manifest) => install_all(lock, Default::default(), remote, cache, &lock_path),
        _ => {
            let resolution = resolve(&manifest, remote)?;
            install_all(resolution.lock, resolution.snapshots, remote, cache, &lock_path)
        }
    }
}

/// The source a locked package came from.
fn source_of(package: &LockedPackage) -> Source {
    let prefix = package.tag.strip_suffix(&package.version).unwrap_or("v").to_string();
    if package.is_std() {
        let mut source = Source::std(Some(package.git.clone()));
        source.tag_prefix = prefix;
        source
    } else {
        Source::git(package.git.clone(), package.path.clone(), Some(prefix))
    }
}

/// Puts every package of the lock in the cache, checks each is what the lock says,
/// then writes the lock.
fn install_all(
    mut lock: Lock,
    mut snapshots: std::collections::HashMap<String, Snapshot>,
    remote: &mut dyn Remote,
    cache: &Path,
    lock_path: &Path,
) -> Result<Vec<Message>, Message> {
    let before = Lock::read(lock_path).ok().flatten();
    let mut said = Vec::new();
    for package in &mut lock.packages {
        let compiled_in = package.is_std() && package.version().is_some_and(|version| is_compiled_in_std(&version));
        if compiled_in {
            continue;
        }
        if !package.commit.is_empty() && package_dir(cache, package).is_dir() {
            continue;
        }
        let snapshot = match snapshots.remove(&package.id) {
            Some(snapshot) => snapshot,
            None => remote.snapshot(&source_of(package), &package.tag)?,
        };
        let moved = (!package.commit.is_empty() && snapshot.commit != package.commit)
            || (!package.tree.is_empty() && snapshot.tree != package.tree);
        if moved {
            return Err(Message::key("package.tag_moved")
                .arg("package", &package.id)
                .arg("tag", &package.tag)
                .arg("url", &package.git)
                .arg("found", short(&snapshot.commit))
                .arg("locked", short(&package.commit)));
        }
        package.commit = snapshot.commit.clone();
        package.tree = snapshot.tree.clone();
        install(&package_dir(cache, package), &snapshot.files)?;
        said.push(
            Message::key("package.fetched")
                .arg("package", &package.name)
                .arg("version", &package.version)
                .arg("commit", short(&package.commit)),
        );
    }
    if before.as_ref() != Some(&lock) {
        lock.write(lock_path)?;
        said.push(Message::key("package.locked").arg("path", lock_path.display()));
    }
    if said.is_empty() {
        said.push(Message::key("package.up_to_date"));
    }
    Ok(said)
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(10)]
}

/// Reads the manifest as an editable document.
fn document(root: &Path) -> Result<(PathBuf, DocumentMut), Message> {
    let path = root.join(MANIFEST);
    manifest_at(root)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Message::key("package.cannot_read").arg("path", path.display()).arg("error", error))?;
    let document = text.parse::<DocumentMut>().map_err(|error| {
        Message::key("package.manifest_invalid").arg("path", path.display()).arg("error", error.message())
    })?;
    Ok((path, document))
}

fn dependencies_table(document: &mut DocumentMut) -> &mut Table {
    if !document.contains_key("dependencies") {
        document.insert("dependencies", Item::Table(Table::new()));
    }
    document["dependencies"].as_table_mut().expect("[dependencies] is a table")
}

/// Runs `change` on a copy of the manifest, fetches with it, and keeps it only if that
/// worked.
fn with_manifest(
    root: &Path,
    document: &DocumentMut,
    remote: &mut dyn Remote,
    cache: &Path,
) -> Result<Vec<Message>, Message> {
    let path = root.join(MANIFEST);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    write(&path, &document.to_string())?;
    // resolve afresh: the lock was for the old requirements
    let lock_path = root.join(LOCK);
    let old_lock = std::fs::read(&lock_path).ok();
    let outcome = Manifest::read(&path).and_then(|manifest| {
        let resolution = resolve(&manifest, remote)?;
        install_all(resolution.lock, resolution.snapshots, remote, cache, &lock_path)
    });
    if outcome.is_err() {
        let _ = std::fs::write(&path, old);
        if let Some(old_lock) = old_lock {
            let _ = std::fs::write(&lock_path, old_lock);
        }
    }
    outcome
}

/// `typed-music add <git> [--name n] [--version v] [--path p]`: a new dependency, at its
/// newest version unless one is given.
pub fn add(
    root: &Path,
    git: &str,
    name: Option<&str>,
    path: Option<&str>,
    requirement: Option<&str>,
    remote: &mut dyn Remote,
    cache: &Path,
) -> Result<Vec<Message>, Message> {
    if !is_git_url(git) {
        return Err(Message::key("package.bad_url").arg("url", git));
    }
    let name = match name {
        Some(name) => name.to_string(),
        None => name_from_url(git),
    };
    if !is_package_name(&name) || name == STD {
        return Err(Message::key("package.bad_name").arg("name", &name));
    }
    let (_, mut document) = document(root)?;
    if dependencies_table(&mut document).contains_key(&name) {
        return Err(Message::key("package.already_added").arg("name", &name));
    }
    let source = Source::git(git, path.unwrap_or_default(), None);
    let requirement = match requirement {
        Some(requirement) => {
            parse_requirement(requirement).map_err(|error| {
                Message::key("package.bad_requirement").arg("requirement", requirement).arg("error", error)
            })?;
            requirement.to_string()
        }
        None => {
            let versions = remote.versions(&source)?;
            let newest = versions
                .keys()
                .filter(|version| version.pre.is_empty())
                .max()
                .ok_or_else(|| Message::key("package.no_versions").arg("url", git).arg("prefix", &source.tag_prefix))?;
            newest.to_string()
        }
    };
    let mut entry = InlineTable::new();
    entry.insert("git", git.into());
    entry.insert("version", requirement.as_str().into());
    if let Some(path) = path.filter(|path| !path.is_empty()) {
        entry.insert("path", path.into());
    }
    dependencies_table(&mut document).insert(&name, value(entry));
    let mut said = vec![Message::key("package.added").arg("name", &name).arg("version", &requirement).arg("url", git)];
    said.extend(with_manifest(root, &document, remote, cache)?);
    Ok(said)
}

/// `tm-jazz.git` of `https://host/someone/tm-jazz.git` -> `tm-jazz`.
fn name_from_url(git: &str) -> String {
    let last = git.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("");
    let last = last.strip_suffix(".git").unwrap_or(last);
    let name: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' })
        .collect();
    let name = name.trim_matches('-').to_string();
    if name.is_empty() { "package".to_string() } else { name }
}

/// `typed-music update [name ...]`: moves each named dependency (every one, when none
/// is named) to its newest compatible version, writing that into the manifest.
pub fn update(root: &Path, names: &[String], remote: &mut dyn Remote, cache: &Path) -> Result<Vec<Message>, Message> {
    let manifest = manifest_at(root)?;
    for name in names {
        if !manifest.dependencies.contains_key(name) {
            return Err(Message::key("package.unknown_dependency").arg("name", name));
        }
    }
    let lock = Lock::read(&root.join(LOCK)).ok().flatten();
    let (_, mut document) = document(root)?;
    let mut said = Vec::new();
    for (name, dependency) in &manifest.dependencies {
        if !names.is_empty() && !names.contains(name) {
            continue;
        }
        let mut versions: Vec<Version> = remote.versions(&dependency.source)?.into_keys().collect();
        if dependency.source.is_std {
            versions.push(Version::parse(STD_VERSION).expect("STD_VERSION is semver"));
        }
        // compatible: what the requirement allows; not a pre-release unless asked
        let Some(newest) = greatest_matching(versions.iter().filter(|version| version.pre.is_empty()), &dependency.requirement)
        else {
            continue;
        };
        let current = lock
            .as_ref()
            .and_then(|lock| lock.package(lock.dependencies.get(name)?))
            .map(|package| package.version.clone())
            .unwrap_or_else(|| dependency.requirement_text.clone());
        if newest.to_string() == dependency.requirement_text || newest.to_string() == current {
            if newest.to_string() != dependency.requirement_text {
                set_requirement(&mut document, name, &newest.to_string());
            }
            said.push(Message::key("package.already_newest").arg("name", name).arg("version", newest));
            continue;
        }
        set_requirement(&mut document, name, &newest.to_string());
        said.push(Message::key("package.updated").arg("name", name).arg("from", &current).arg("to", newest));
    }
    said.extend(with_manifest(root, &document, remote, cache)?);
    Ok(said)
}

fn set_requirement(document: &mut DocumentMut, name: &str, requirement: &str) {
    let dependencies = dependencies_table(document);
    let item = &mut dependencies[name];
    if item.is_str() {
        *item = value(requirement);
    } else if let Some(table) = item.as_inline_table_mut() {
        table.insert("version", requirement.into());
    } else if let Some(table) = item.as_table_mut() {
        table.insert("version", value(requirement));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use crate::remote::MemoryRemote;

    const JAZZ: &str = "https://example.com/tm-jazz.git";

    fn remote() -> MemoryRemote {
        let mut remote = MemoryRemote::default();
        for (version, body) in [("1.0.0", "const A = 1"), ("1.1.0", "const A = 2"), ("2.0.0", "const A = 3")] {
            remote.publish(JAZZ, version, &[("typed-music.toml", "[package]\nname = \"jazz\""), ("ii-v.tm", body)]);
        }
        remote
    }

    fn project() -> (tempfile::TempDir, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        init(root.path(), None).unwrap();
        (root, tempfile::tempdir().unwrap())
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn init_pins_the_toolchain_and_its_std() {
        let (root, _) = project();
        let text = read(&root.path().join(MANIFEST));
        assert!(text.contains(&format!("std = \"{STD_VERSION}\"")), "{text}");
        assert_eq!(init(root.path(), None).unwrap_err().key, "package.manifest_exists");
    }

    #[test]
    fn add_then_fetch() {
        let (root, cache) = project();
        let mut remote = remote();
        add(root.path(), JAZZ, None, None, None, &mut remote, cache.path()).unwrap();
        let manifest = read(&root.path().join(MANIFEST));
        assert!(manifest.contains("tm-jazz = { git = \"https://example.com/tm-jazz.git\", version = \"2.0.0\" }"), "{manifest}");

        let project = Project::open_with(root.path(), Some(cache.path().to_path_buf()));
        assert!(project.problems.is_empty(), "{:?}", project.problems);
        let path = project.module_path(&project.resolve("main", "@tm-jazz/ii-v")).unwrap();
        assert_eq!(read(&path), "const A = 3");
        assert_eq!(project.module_of(&path).as_deref(), Some("@tm-jazz/ii-v"));

        // nothing to do the second time, and no network asked
        let taken = remote.snapshots_taken;
        let said = fetch(root.path(), &mut remote, cache.path()).unwrap();
        assert_eq!(said[0].key, "package.up_to_date");
        assert_eq!(remote.snapshots_taken, taken);
    }

    #[test]
    fn a_fresh_cache_is_filled_from_the_lock() {
        let (root, cache) = project();
        let mut remote = remote();
        add(root.path(), JAZZ, Some("jazz"), None, Some("1.0"), &mut remote, cache.path()).unwrap();
        let lock = read(&root.path().join(LOCK));
        // a newer 1.x is out, but the lock (and MVS) keep 1.0.0
        remote.publish(JAZZ, "1.0.5", &[("ii-v.tm", "")]);
        let other_cache = tempfile::tempdir().unwrap();
        let said = fetch(root.path(), &mut remote, other_cache.path()).unwrap();
        assert_eq!(said[0].key, "package.fetched");
        assert_eq!(read(&root.path().join(LOCK)), lock);
        let project = Project::open_with(root.path(), Some(other_cache.path().to_path_buf()));
        assert_eq!(read(&project.module_path("@jazz/ii-v").unwrap()), "const A = 1");
    }

    #[test]
    fn a_moved_tag_is_refused() {
        let (root, cache) = project();
        let mut remote = remote();
        add(root.path(), JAZZ, Some("jazz"), None, Some("1.0"), &mut remote, cache.path()).unwrap();
        let snapshot = remote.repositories.get_mut(JAZZ).unwrap().get_mut(&Version::new(1, 0, 0)).unwrap();
        snapshot.commit = "0123456789abcdef".to_string();
        let error = fetch(root.path(), &mut remote, tempfile::tempdir().unwrap().path()).unwrap_err();
        assert_eq!(error.key, "package.tag_moved");
    }

    #[test]
    fn update_moves_to_the_newest_compatible_version() {
        let (root, cache) = project();
        let mut remote = remote();
        add(root.path(), JAZZ, Some("jazz"), None, Some("1.0"), &mut remote, cache.path()).unwrap();
        let said = update(root.path(), &["jazz".to_string()], &mut remote, cache.path()).unwrap();
        assert_eq!(said[0].key, "package.updated");
        assert!(read(&root.path().join(MANIFEST)).contains("version = \"1.1.0\""));
        let project = Project::open_with(root.path(), Some(cache.path().to_path_buf()));
        assert_eq!(read(&project.module_path("@jazz/ii-v").unwrap()), "const A = 2");
        assert_eq!(update(root.path(), &["blues".to_string()], &mut remote, cache.path()).unwrap_err().key, "package.unknown_dependency");
    }

    #[test]
    fn a_failed_add_changes_nothing() {
        let (root, cache) = project();
        let before = read(&root.path().join(MANIFEST));
        let mut remote = remote();
        let error = add(root.path(), JAZZ, Some("jazz"), None, Some("9"), &mut remote, cache.path()).unwrap_err();
        assert_eq!(error.key, "package.no_matching_version");
        assert_eq!(read(&root.path().join(MANIFEST)), before);
        assert!(!root.path().join(LOCK).exists());
    }

    #[test]
    fn an_unfetched_project_says_so() {
        let (root, cache) = project();
        std::fs::write(
            root.path().join(MANIFEST),
            format!("[dependencies]\njazz = {{ git = \"{JAZZ}\", version = \"1\" }}"),
        )
        .unwrap();
        let project = Project::open_with(root.path(), Some(cache.path().to_path_buf()));
        assert!(project.needs_fetch);
        assert_eq!(project.problems[0].key, "package.not_fetched");
        assert_eq!(project.resolve("main", "@jazz/ii-v"), "@?jazz/ii-v");
    }

    #[test]
    fn names_from_urls() {
        assert_eq!(name_from_url("https://github.com/someone/tm-jazz.git"), "tm-jazz");
        assert_eq!(name_from_url("git@github.com:someone/blues"), "blues");
        assert_eq!(name_from_url("/tmp/my repo/"), "my-repo");
    }
}
