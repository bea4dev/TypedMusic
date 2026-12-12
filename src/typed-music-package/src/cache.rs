//! The cache the packages are fetched into, shared by every project of the user.
//!
//! ```text
//! <cache>/git/<repository>-<hash>/          bare clones, one per repository
//! <cache>/packages/<name>-<version>-<hash>/  a package's files at one commit
//! ```
//!
//! A package directory is written in full under another name and then renamed, so one
//! that exists is complete. Its name hashes the repository, the directory in it and the
//! commit, so a moved tag never lands on an old copy.

use std::path::{Path, PathBuf};

use typed_music_diagnostics::Message;

use crate::lock::LockedPackage;

/// `TYPED_MUSIC_CACHE`, else `typed-music` in the user's cache directory.
pub fn cache_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TYPED_MUSIC_CACHE").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .map(|base| base.join("typed-music"))
}

/// FNV-1a over the parts, each followed by a separator.
pub fn hash(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain([0]) {
            hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// Letters, digits, `-`, `_` and `.` of a name, for a directory name.
fn tidy(name: &str) -> String {
    let tidy: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' })
        .collect();
    tidy.trim_matches(['-', '.']).chars().take(40).collect()
}

/// The bare clone of a repository.
pub fn repository_dir(cache: &Path, git: &str) -> PathBuf {
    let last = git.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("");
    let last = last.strip_suffix(".git").unwrap_or(last);
    cache.join("git").join(format!("{}-{}", tidy(last), hash(&[git])))
}

/// Where a locked package's files are.
pub fn package_dir(cache: &Path, package: &LockedPackage) -> PathBuf {
    cache.join("packages").join(format!(
        "{}-{}-{}",
        tidy(&package.name),
        tidy(&package.version),
        hash(&[&package.git, &package.path, &package.commit]),
    ))
}

/// Writes a package's files into `dir`, all at once: into a fresh directory beside it,
/// then renamed into place. A `dir` that exists is left as it is.
pub fn install(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<(), Message> {
    if dir.is_dir() {
        return Ok(());
    }
    let failed = |path: &Path, error: std::io::Error| {
        Message::key("package.cannot_write").arg("path", path.display()).arg("error", error)
    };
    let parent = dir.parent().expect("a package directory is in the cache");
    std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
    let staging = parent.join(format!(
        ".{}.{}",
        dir.file_name().and_then(|name| name.to_str()).unwrap_or("package"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&staging);
    for (relative, bytes) in files {
        let path = staging.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
        }
        std::fs::write(&path, bytes).map_err(|error| failed(&path, error))?;
    }
    std::fs::create_dir_all(&staging).map_err(|error| failed(&staging, error))?;
    match std::fs::rename(&staging, dir) {
        Ok(()) => Ok(()),
        // someone else installed it meanwhile
        Err(_) if dir.is_dir() => {
            let _ = std::fs::remove_dir_all(&staging);
            Ok(())
        }
        Err(error) => Err(failed(dir, error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_names() {
        let cache = Path::new("/c");
        let repository = repository_dir(cache, "https://github.com/someone/tm-jazz.git");
        assert!(repository.starts_with("/c/git"));
        assert!(repository.file_name().unwrap().to_str().unwrap().starts_with("tm-jazz-"));
        assert_ne!(repository, repository_dir(cache, "https://gitlab.com/someone/tm-jazz.git"));
        assert_eq!(tidy("../a b"), "a-b");
    }

    #[test]
    fn installing_is_all_or_nothing() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("packages").join("jazz-1.0.0-x");
        install(&dir, &[("a.tm".to_string(), b"const A = 1".to_vec()), ("lib/b.tm".to_string(), Vec::new())]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.tm")).unwrap(), "const A = 1");
        assert!(dir.join("lib/b.tm").is_file());
        // a second install leaves it alone
        install(&dir, &[]).unwrap();
        assert!(dir.join("a.tm").is_file());
    }
}
