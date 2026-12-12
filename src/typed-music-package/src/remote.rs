//! Where packages come from: their version tags, and their files at one of them.
//!
//! [`Git`] runs the `git` command, so anything git can reach works (https, ssh, a path
//! on disk) and its credentials are the user's. It never asks for a password -- a
//! repository it cannot reach is an error, not a prompt -- and refuses the transports
//! that run commands.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use semver::Version;
use typed_music_diagnostics::Message;

use crate::cache::repository_dir;
use crate::manifest::{MANIFEST, Source, is_git_url};
use crate::version::tag_version;

/// A package's files at one tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub commit: String,
    pub tree: String,
    /// Relative to the package's directory: its `.tm` files and its manifest.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Snapshot {
    /// The package's own `typed-music.toml`, if it has one.
    pub fn manifest(&self) -> Option<String> {
        self.files
            .iter()
            .find(|(path, _)| path == MANIFEST)
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
    }
}

pub trait Remote {
    /// The versions a source has, by version: the tag and the commit it points at.
    fn versions(&mut self, source: &Source) -> Result<BTreeMap<Version, (String, String)>, Message>;

    /// The package's files at a tag.
    fn snapshot(&mut self, source: &Source, tag: &str) -> Result<Snapshot, Message>;
}

/// The `git` command, with bare clones in the cache.
pub struct Git {
    pub cache: PathBuf,
}

impl Git {
    fn run(&self, dir: Option<&Path>, args: &[&str], url: &str) -> Result<Vec<u8>, Message> {
        let mut command = Command::new("git");
        command
            .args(["-c", "protocol.ext.allow=never", "-c", "protocol.fd.allow=never"])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "")
            .env("GCM_INTERACTIVE", "never")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        let output = command
            .output()
            .map_err(|error| Message::key("package.git_missing").arg("error", error))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(Message::key("package.git_failed")
                .arg("command", args.first().copied().unwrap_or(""))
                .arg("url", url)
                .arg("error", error));
        }
        Ok(output.stdout)
    }

    fn text(&self, dir: Option<&Path>, args: &[&str], url: &str) -> Result<String, Message> {
        self.run(dir, args, url).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
    }

    fn checked(source: &Source) -> Result<(), Message> {
        if is_git_url(&source.git) {
            Ok(())
        } else {
            Err(Message::key("package.bad_url").arg("url", &source.git))
        }
    }
}

impl Remote for Git {
    fn versions(&mut self, source: &Source) -> Result<BTreeMap<Version, (String, String)>, Message> {
        Git::checked(source)?;
        let listing = self.text(None, &["ls-remote", "--tags", &source.git], &source.git)?;
        // an annotated tag is listed twice: the tag object, then `^{}`, its commit
        let mut tags: BTreeMap<String, String> = BTreeMap::new();
        for line in listing.lines() {
            let Some((commit, reference)) = line.split_once('\t') else { continue };
            let Some(tag) = reference.strip_prefix("refs/tags/") else { continue };
            match tag.strip_suffix("^{}") {
                Some(tag) => {
                    tags.insert(tag.to_string(), commit.to_string());
                }
                None => {
                    tags.entry(tag.to_string()).or_insert_with(|| commit.to_string());
                }
            }
        }
        Ok(tags
            .into_iter()
            .filter_map(|(tag, commit)| Some((tag_version(&tag, &source.tag_prefix)?, (tag, commit))))
            .collect())
    }

    fn snapshot(&mut self, source: &Source, tag: &str) -> Result<Snapshot, Message> {
        Git::checked(source)?;
        let url = source.git.as_str();
        let repository = repository_dir(&self.cache, url);
        if !repository.join("HEAD").is_file() {
            std::fs::create_dir_all(&repository).map_err(|error| {
                Message::key("package.cannot_write").arg("path", repository.display()).arg("error", error)
            })?;
            self.run(Some(&repository), &["init", "--bare", "--quiet"], url)?;
        }
        let refspec = format!("+refs/tags/{tag}:refs/tags/{tag}");
        self.run(Some(&repository), &["fetch", "--quiet", "--no-tags", "--force", url, &refspec], url)?;
        let commit = self.text(Some(&repository), &["rev-parse", "--verify", &format!("refs/tags/{tag}^{{commit}}")], url)?;
        let tree_of = if source.path.is_empty() {
            format!("{commit}^{{tree}}")
        } else {
            format!("{commit}:{}", source.path)
        };
        let tree = self.text(Some(&repository), &["rev-parse", "--verify", &tree_of], url)?;

        let listing = self.run(Some(&repository), &["ls-tree", "-r", "-z", &tree], url)?;
        let mut files = Vec::new();
        for entry in listing.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            // `<mode> <type> <object>\t<path>`
            let Some((meta, path)) = entry.split_once('\t') else { continue };
            let mut meta = meta.split(' ');
            let (Some(mode), Some(kind), Some(object)) = (meta.next(), meta.next(), meta.next()) else { continue };
            let wanted = path == MANIFEST || path.ends_with(".tm");
            let safe = !path.split('/').any(|part| part.is_empty() || part == "." || part == "..");
            if kind != "blob" || mode == "120000" || !wanted || !safe {
                continue;
            }
            let bytes = self.run(Some(&repository), &["cat-file", "blob", object], url)?;
            files.push((path.to_string(), bytes));
        }
        Ok(Snapshot { commit, tree, files })
    }
}

/// Packages held in memory, for tests.
#[derive(Default)]
pub struct MemoryRemote {
    /// By git URL: version to snapshot.
    pub repositories: BTreeMap<String, BTreeMap<Version, Snapshot>>,
    /// How many snapshots were asked for.
    pub snapshots_taken: usize,
}

impl MemoryRemote {
    /// Adds a version; `files` are `(path, text)`.
    pub fn publish(&mut self, git: &str, version: &str, files: &[(&str, &str)]) {
        let version = Version::parse(version).expect("a version");
        let snapshot = Snapshot {
            commit: crate::cache::hash(&[git, &version.to_string(), "commit"]),
            tree: crate::cache::hash(&[git, &version.to_string(), "tree"]),
            files: files.iter().map(|(path, text)| (path.to_string(), text.as_bytes().to_vec())).collect(),
        };
        self.repositories.entry(git.to_string()).or_default().insert(version, snapshot);
    }
}

impl Remote for MemoryRemote {
    fn versions(&mut self, source: &Source) -> Result<BTreeMap<Version, (String, String)>, Message> {
        let repository = self
            .repositories
            .get(&source.git)
            .ok_or_else(|| Message::key("package.git_failed").arg("command", "ls-remote").arg("url", &source.git).arg("error", "no such repository"))?;
        Ok(repository
            .iter()
            .map(|(version, snapshot)| (version.clone(), (format!("{}{version}", source.tag_prefix), snapshot.commit.clone())))
            .collect())
    }

    fn snapshot(&mut self, source: &Source, tag: &str) -> Result<Snapshot, Message> {
        self.snapshots_taken += 1;
        let version = tag_version(tag, &source.tag_prefix)
            .ok_or_else(|| Message::key("package.git_failed").arg("command", "fetch").arg("url", &source.git).arg("error", "no such tag"))?;
        self.repositories
            .get(&source.git)
            .and_then(|repository| repository.get(&version))
            .cloned()
            .ok_or_else(|| Message::key("package.git_failed").arg("command", "fetch").arg("url", &source.git).arg("error", "no such tag"))
    }
}
