//! `AGENTS.md` and `CLAUDE.md`: what an AI agent working in a project needs to know.
//!
//! `AGENTS.md` is written from a template compiled in (`templates/AGENTS.md`), with the
//! toolchain, the std the project uses and where std's sources are. The compiled-in std
//! has no files of its own, so a copy of it is written into the cache for agents to read;
//! a pinned std is read where `typed-music fetch` put it.
//!
//! `CLAUDE.md` only includes `AGENTS.md` (Claude Code reads the one, other agents the
//! other) and is where the person's own notes go: it is never written over. `AGENTS.md` is,
//! by `typed-music init --agents`, but only when it is still the one typed-music wrote.

use std::path::{Path, PathBuf};

use typed_music_diagnostics::Message;
use typed_music_semantics::LANGUAGE_VERSION;
use typed_music_semantics::program::{EXTENSION, STD_MODULES, STD_VERSION};

use crate::cache::{hash, install, package_dir};
use crate::lock::Lock;
use crate::manifest::{LOCK, MANIFEST, Manifest, STD, STD_GIT, STD_PATH, STD_TAG_PREFIX, Source};

pub const AGENTS: &str = "AGENTS.md";
pub const CLAUDE: &str = "CLAUDE.md";

const TEMPLATE: &str = include_str!("../templates/AGENTS.md");
/// How a file typed-music wrote begins: one without it is the person's.
const MARK: &str = "<!-- Written by typed-music";
const CLAUDE_TEXT: &str = "@AGENTS.md\n\n\
<!-- Claude Code reads this file; the line above brings in AGENTS.md, which typed-music writes\n\
(`typed-music init --agents` writes it again). Notes of your own for this project go below. -->\n";

/// The std a project uses, and where its sources can be read.
struct StdSources {
    version: String,
    /// The repository and the tag it is released at.
    git: String,
    tag: String,
    /// The directory of its `.tm` files, when there is one to point at.
    dir: Option<PathBuf>,
    compiled_in: bool,
    /// `std/x` and the source of each module, for the list in the guide.
    modules: Vec<(String, String)>,
}

/// Writes `AGENTS.md` (when there is none, or `rewrite` and it is typed-music's) and
/// `CLAUDE.md` (when there is none) in the project at `root`.
pub fn write_agent_files(root: &Path, cache: Option<&Path>, rewrite: bool) -> Result<Vec<Message>, Message> {
    let mut said = Vec::new();
    let agents = root.join(AGENTS);
    let ours = std::fs::read_to_string(&agents).map(|text| text.starts_with(MARK));
    match ours {
        Err(_) => {
            write(&agents, &guide(root, cache)?)?;
            said.push(Message::key("package.created").arg("path", agents.display()));
        }
        Ok(true) if rewrite => {
            write(&agents, &guide(root, cache)?)?;
            said.push(Message::key("package.rewritten").arg("path", agents.display()));
        }
        Ok(true) => {}
        Ok(false) => said.push(Message::key("package.agents_not_ours").arg("path", agents.display())),
    }

    let claude = root.join(CLAUDE);
    match std::fs::read_to_string(&claude) {
        Err(_) => {
            write(&claude, CLAUDE_TEXT)?;
            said.push(Message::key("package.created").arg("path", claude.display()));
        }
        Ok(text) if !text.lines().any(|line| line.trim() == "@AGENTS.md") => {
            said.push(Message::key("package.claude_without_agents").arg("path", claude.display()));
        }
        Ok(_) => {}
    }
    Ok(said)
}

/// The text of `AGENTS.md` for the project at `root`.
fn guide(root: &Path, cache: Option<&Path>) -> Result<String, Message> {
    let std = std_sources(root, cache)?;
    let project = Manifest::read(&root.join(MANIFEST))
        .ok()
        .and_then(|manifest| manifest.name)
        .unwrap_or_else(|| "this directory".to_string());
    let origin = if std.compiled_in {
        "compiled into the toolchain".to_string()
    } else {
        format!("pinned, from {}", std.git)
    };
    let repo = std.git.trim_end_matches('/').trim_end_matches(".git").to_string();
    let url = if repo.starts_with("https://github.com/") {
        format!("{repo}/tree/{}/{STD_PATH}", std.tag)
    } else {
        format!("`{STD_PATH}` of {repo}")
    };
    let files = match &std.dir {
        Some(dir) if dir.is_dir() => format!(
            "The sources of this std are in `{}`, one file a module: read them for every function, \
             type and theory, with their documentation. They are a copy; editing them changes nothing.",
            dir.display()
        ),
        Some(dir) => format!(
            "The sources of this std will be in `{}` once it is fetched: run `typed-music fetch`, \
             then `typed-music init --agents`.",
            dir.display()
        ),
        None => format!("There is no copy of this std on this machine; read it at {url}."),
    };
    let modules = std
        .modules
        .iter()
        .map(|(name, source)| {
            let summary = summary(name, source);
            let file = format!("{}.{EXTENSION}", name.strip_prefix("std/").unwrap_or(name));
            format!("- `{name}` (`{file}`): {summary}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(TEMPLATE
        .replace("{{TOOLCHAIN}}", LANGUAGE_VERSION)
        .replace("{{PROJECT}}", &format!("`{project}`"))
        .replace("{{STD_VERSION}}", &std.version)
        .replace("{{STD_ORIGIN}}", &origin)
        .replace("{{STD_FILES}}", &files)
        .replace("{{STD_MODULES}}", &modules)
        .replace("{{STD_TAG}}", &std.tag)
        .replace("{{STD_URL}}", &url)
        .replace("{{REPO}}", &repo))
}

/// The first line of a std module's header, `// std/x: what it is.`, without the name.
fn summary(name: &str, source: &str) -> String {
    let first = source.lines().next().unwrap_or("").trim_start_matches('/').trim();
    first
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(':'))
        .map(|rest| rest.trim().to_string())
        .filter(|rest| !rest.is_empty())
        .unwrap_or_else(|| "(no description)".to_string())
}

fn std_sources(root: &Path, cache: Option<&Path>) -> Result<StdSources, Message> {
    let manifest = Manifest::read(&root.join(MANIFEST)).ok();
    let source = manifest
        .as_ref()
        .and_then(|manifest| manifest.dependencies.get(STD))
        .map(|dependency| dependency.source.clone())
        .unwrap_or_else(|| Source::std(None));
    let pinned = Lock::read(&root.join(LOCK))
        .ok()
        .flatten()
        .and_then(|lock| lock.packages.into_iter().find(|package| package.is_std()))
        .filter(|package| package.version != STD_VERSION);
    if let Some(package) = pinned {
        let dir = cache.map(|cache| package_dir(cache, &package));
        let modules = dir.as_deref().map(modules_in).unwrap_or_default();
        return Ok(StdSources {
            version: package.version.clone(),
            git: package.git.clone(),
            tag: package.tag.clone(),
            dir,
            compiled_in: false,
            modules,
        });
    }
    let dir = match cache {
        Some(cache) => Some(copy_compiled_std(cache)?),
        None => None,
    };
    Ok(StdSources {
        version: STD_VERSION.to_string(),
        git: if source.git.is_empty() { STD_GIT.to_string() } else { source.git },
        tag: format!("{STD_TAG_PREFIX}{STD_VERSION}"),
        dir,
        compiled_in: true,
        modules: STD_MODULES
            .iter()
            .map(|(name, source)| (name.to_string(), source.to_string()))
            .collect(),
    })
}

/// The modules of a std in a directory, by name.
fn modules_in(dir: &Path) -> Vec<(String, String)> {
    let mut modules: Vec<(String, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            if path.extension()?.to_str()? != EXTENSION {
                return None;
            }
            Some((format!("std/{stem}"), std::fs::read_to_string(&path).ok()?))
        })
        .collect();
    modules.sort();
    modules
}

/// Writes the compiled-in std into the cache, once per content, and says where.
pub fn copy_compiled_std(cache: &Path) -> Result<PathBuf, Message> {
    let mut parts = vec![STD_VERSION];
    for (name, source) in STD_MODULES {
        parts.push(name);
        parts.push(source);
    }
    let dir = cache.join("std").join(format!("{STD_VERSION}-{}", hash(&parts)));
    let files: Vec<(String, Vec<u8>)> = STD_MODULES
        .iter()
        .map(|(name, source)| {
            let file = format!("{}.{EXTENSION}", name.strip_prefix("std/").unwrap_or(name));
            (file, source.as_bytes().to_vec())
        })
        .collect();
    install(&dir, &files)?;
    Ok(dir)
}

fn write(path: &Path, text: &str) -> Result<(), Message> {
    std::fs::write(path, text).map_err(|error| Message::key("package.cannot_write").arg("path", path.display()).arg("error", error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_guide_names_the_toolchain_and_the_std_sources() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let said = write_agent_files(root.path(), Some(cache.path()), false).unwrap();
        assert_eq!(said.len(), 2);

        let guide = read(&root.path().join(AGENTS));
        assert!(guide.starts_with(MARK));
        assert!(!guide.contains("{{"), "a placeholder is left:\n{guide}");
        assert!(guide.contains(&format!("std: {STD_VERSION} (compiled into the toolchain)")));
        assert!(guide.contains(&format!("/tree/{STD_TAG_PREFIX}{STD_VERSION}/{STD_PATH}")));
        let dir = copy_compiled_std(cache.path()).unwrap();
        assert!(guide.contains(&format!("are in `{}`", dir.display())), "{guide}");
        assert!(guide.contains("- `std/theory` (`theory.tm`): ready-made theories.\n"), "{guide}");
        let theory = dir.join("theory.tm");
        let compiled = STD_MODULES.iter().find(|(name, _)| *name == "std/theory").unwrap().1;
        assert_eq!(read(&theory), compiled);

        assert!(read(&root.path().join(CLAUDE)).starts_with("@AGENTS.md\n"));
    }

    #[test]
    fn only_a_guide_typed_music_wrote_is_written_again() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        write_agent_files(root.path(), Some(cache.path()), false).unwrap();
        let agents = root.path().join(AGENTS);
        let claude = root.path().join(CLAUDE);

        // ours: written again when asked, and only then
        std::fs::write(&agents, format!("{MARK} an old one -->\n")).unwrap();
        assert!(write_agent_files(root.path(), Some(cache.path()), false).unwrap().is_empty());
        assert!(read(&agents).contains("an old one"));
        let said = write_agent_files(root.path(), Some(cache.path()), true).unwrap();
        assert_eq!(said[0].key, "package.rewritten");
        assert!(!read(&agents).contains("an old one"));

        // the person's: never
        std::fs::write(&agents, "# My own notes\n").unwrap();
        std::fs::write(&claude, "Mine too.\n").unwrap();
        let said = write_agent_files(root.path(), Some(cache.path()), true).unwrap();
        let keys: Vec<&str> = said.iter().map(|message| &*message.key).collect();
        assert_eq!(keys, ["package.agents_not_ours", "package.claude_without_agents"]);
        assert_eq!(read(&agents), "# My own notes\n");
        assert_eq!(read(&claude), "Mine too.\n");
    }

    #[test]
    fn a_pinned_std_is_read_where_it_was_fetched() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(MANIFEST), "[package]\nname = \"old\"\n\n[dependencies]\nstd = \"0.1.0\"\n").unwrap();
        std::fs::write(
            root.path().join(LOCK),
            "version = 1\n\n[dependencies]\nstd = \"std\"\n\n[[package]]\nid = \"std\"\nname = \"std\"\n\
             version = \"0.1.0\"\ngit = \"https://github.com/bea4dev/TypedMusic\"\n\
             path = \"src/typed-music-semantics/std\"\ntag = \"std-v0.1.0\"\ncommit = \"abc\"\n",
        )
        .unwrap();
        let lock = Lock::read(&root.path().join(LOCK)).unwrap().unwrap();
        let dir = package_dir(cache.path(), &lock.packages[0]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("theory.tm"), "// std/theory: older theories.\n").unwrap();

        write_agent_files(root.path(), Some(cache.path()), false).unwrap();
        let guide = read(&root.path().join(AGENTS));
        assert!(guide.contains("This project (`old`)"));
        assert!(guide.contains("std: 0.1.0 (pinned, from https://github.com/bea4dev/TypedMusic)"));
        assert!(guide.contains(&format!("are in `{}`", dir.display())), "{guide}");
        assert!(guide.contains("- `std/theory` (`theory.tm`): older theories.\n"));
        assert!(guide.contains("/tree/std-v0.1.0/src/typed-music-semantics/std"));
        assert!(!guide.contains("std/futurebass` ("));
    }

    #[test]
    fn without_a_cache_the_guide_points_at_the_repository() {
        let root = tempfile::tempdir().unwrap();
        write_agent_files(root.path(), None, false).unwrap();
        let guide = read(&root.path().join(AGENTS));
        assert!(guide.contains("There is no copy of this std on this machine; read it at https://github.com/"));
        assert!(guide.contains("- `std/theory` (`theory.tm`): ready-made theories.\n"));
    }

    #[test]
    fn every_std_module_has_a_summary() {
        for (name, source) in STD_MODULES {
            assert_ne!(summary(name, source), "(no description)", "{name}");
        }
    }
}
