//! `typed-music.toml`: what a project is and what it depends on.
//!
//! ```toml
//! [package]
//! name = "my-song"
//! typed-music = "0.2"     # the language: the toolchain, and std/core with it
//!
//! [dependencies]
//! std  = "0.2"            # the rest of std: interval, chord, theory, progressions
//! jazz = { git = "https://github.com/someone/tm-jazz", version = "1.2" }
//! ```
//!
//! A dependency is a git repository and a version requirement; its versions are the
//! repository's tags (`v1.2.3`). `path` names a directory of the repository the package
//! is in, whose tags are `<path>/v1.2.3` (as Go does), and `tag-prefix` sets the prefix
//! outright. `std` needs only a version: it is the std library of the TypedMusic
//! repository.

use std::collections::BTreeMap;
use std::path::Path;

use semver::VersionReq;
use serde::Deserialize;
use typed_music_diagnostics::Message;

use crate::version::parse_requirement;

pub const MANIFEST: &str = "typed-music.toml";
pub const LOCK: &str = "typed-music.lock";

/// Where std is fetched from when a project pins another version than the compiled-in
/// one; `TYPED_MUSIC_STD_GIT` replaces it (a mirror, a fork, a local clone).
pub const STD_GIT: &str = "https://github.com/bea4dev/TypedMusic";
/// The directory of the TypedMusic repository std is in.
pub const STD_PATH: &str = "src/typed-music-semantics/std";
/// The prefix of std's version tags.
pub const STD_TAG_PREFIX: &str = "std-v";
/// The dependency name std goes by.
pub const STD: &str = "std";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    /// The language versions the project works with.
    pub typed_music: Option<VersionReq>,
    /// By the name the project imports them with: `@jazz/...`.
    pub dependencies: BTreeMap<String, Dependency>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub source: Source,
    pub requirement: VersionReq,
    /// As written, for messages.
    pub requirement_text: String,
}

/// Where a package's versions are.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Source {
    pub git: String,
    /// The package's directory in the repository; empty for its top.
    pub path: String,
    pub tag_prefix: String,
    /// Whether this is std, whatever repository it comes from.
    pub is_std: bool,
}

impl Source {
    pub fn git(git: impl Into<String>, path: impl Into<String>, tag_prefix: Option<String>) -> Source {
        let path: String = path.into();
        let path = path.trim_matches('/').to_string();
        let tag_prefix = tag_prefix.unwrap_or_else(|| if path.is_empty() { "v".to_string() } else { format!("{path}/v") });
        Source {
            git: git.into(),
            path,
            tag_prefix,
            is_std: false,
        }
    }

    /// std, from `TYPED_MUSIC_STD_GIT` or [`STD_GIT`] unless `git` says otherwise.
    pub fn std(git: Option<String>) -> Source {
        let git = git
            .or_else(|| std::env::var("TYPED_MUSIC_STD_GIT").ok().filter(|git| !git.is_empty()))
            .unwrap_or_else(|| STD_GIT.to_string());
        Source {
            git,
            path: STD_PATH.to_string(),
            tag_prefix: STD_TAG_PREFIX.to_string(),
            is_std: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawManifest {
    package: Option<RawPackage>,
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawPackage {
    name: Option<String>,
    typed_music: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawDetailed {
    git: Option<String>,
    version: String,
    path: Option<String>,
    tag_prefix: Option<String>,
}

/// Whether a name can be a dependency's: it is what `@name/...` imports with.
pub fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !name.starts_with('-')
}

/// Whether a git URL can be handed to git: no option-looking or command transports.
pub fn is_git_url(url: &str) -> bool {
    !url.is_empty() && !url.starts_with('-') && !url.contains("::") && !url.chars().any(char::is_whitespace)
}

impl Manifest {
    pub fn read(path: &Path) -> Result<Manifest, Message> {
        let text = std::fs::read_to_string(path).map_err(|error| {
            Message::key("package.cannot_read").arg("path", path.display()).arg("error", error)
        })?;
        Manifest::parse(&text).map_err(|error| {
            Message::key("package.manifest_invalid").arg("path", path.display()).arg("error", error)
        })
    }

    /// Reads a manifest; the error is plain text, for [`Manifest::read`] to wrap.
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let raw: RawManifest = toml::from_str(text).map_err(|error| error.message().to_string())?;
        let package = raw.package.unwrap_or(RawPackage {
            name: None,
            typed_music: None,
        });
        let typed_music = package
            .typed_music
            .map(|text| parse_requirement(&text).map_err(|error| format!("typed-music = \"{text}\": {error}")))
            .transpose()?;

        let mut dependencies = BTreeMap::new();
        for (name, raw) in raw.dependencies {
            if !is_package_name(&name) {
                return Err(format!("`{name}`: a dependency name is letters, digits, `-` and `_`"));
            }
            let (version, git, path, tag_prefix) = match raw {
                toml::Value::String(version) => (version, None, None, None),
                raw @ toml::Value::Table(_) => {
                    let detailed = RawDetailed::deserialize(raw).map_err(|error| format!("{name}: {}", error.message()))?;
                    (detailed.version, detailed.git, detailed.path, detailed.tag_prefix)
                }
                _ => return Err(format!("{name}: write a version (`\"1.2\"`) or a table (`{{ git = \"...\", version = \"1.2\" }}`)")),
            };
            let requirement = parse_requirement(&version).map_err(|error| format!("{name}: version \"{version}\": {error}"))?;
            let source = if name == STD {
                if path.is_some() || tag_prefix.is_some() {
                    return Err(format!("{STD}: give it a `version`, and a `git` if it comes from elsewhere"));
                }
                Source::std(git)
            } else {
                let Some(git) = git else {
                    return Err(format!("{name}: where is it? `{name} = {{ git = \"https://...\", version = \"{version}\" }}`"));
                };
                if !is_git_url(&git) {
                    return Err(format!("{name}: `{git}` is not a git URL"));
                }
                Source::git(git, path.unwrap_or_default(), tag_prefix)
            };
            dependencies.insert(
                name,
                Dependency {
                    source,
                    requirement,
                    requirement_text: version,
                },
            );
        }
        Ok(Manifest {
            name: package.name,
            typed_music,
            dependencies,
        })
    }
}

/// The text of a new manifest.
pub fn template(name: &str) -> String {
    let language = semver::Version::parse(typed_music_semantics::LANGUAGE_VERSION).expect("the crate version is semver");
    format!(
        "[package]\n\
         name = \"{name}\"\n\
         typed-music = \"{}.{}\"\n\
         \n\
         [dependencies]\n\
         std = \"{}\"\n",
        language.major,
        language.minor,
        typed_music_semantics::program::STD_VERSION,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest() {
        let manifest = Manifest::parse(
            r#"
            [package]
            name = "song"
            typed-music = "0.2"

            [dependencies]
            std = "0.2"
            jazz = { git = "https://example.com/tm-jazz", version = "1.2" }
            blues = { git = "https://example.com/mono", version = "~0.3", path = "/blues/" }
            "#,
        )
        .unwrap();
        assert_eq!(manifest.name.as_deref(), Some("song"));
        let std = &manifest.dependencies["std"];
        assert!(std.source.is_std);
        assert_eq!(std.source.tag_prefix, "std-v");
        let jazz = &manifest.dependencies["jazz"];
        assert_eq!(jazz.source.tag_prefix, "v");
        assert_eq!(jazz.requirement_text, "1.2");
        let blues = &manifest.dependencies["blues"];
        assert_eq!(blues.source.path, "blues");
        assert_eq!(blues.source.tag_prefix, "blues/v");
    }

    #[test]
    fn bad_manifests() {
        for (text, wanted) in [
            ("[dependencies]\njazz = \"1.0\"", "where is it?"),
            ("[dependencies]\n\"a/b\" = { git = \"x\", version = \"1\" }", "letters, digits"),
            ("[dependencies]\njazz = { git = \"x\", version = \"one\" }", "version \"one\""),
            ("[dependencies]\njazz = { git = \"-x\", version = \"1\" }", "not a git URL"),
            ("[dependencies]\njazz = { git = \"ext::sh -c x\", version = \"1\" }", "not a git URL"),
            ("[dependencies]\njazz = { git = \"x\", version = \"1\", branch = \"main\" }", "unknown"),
            ("[package]\ntyped-music = \"new\"", "typed-music"),
        ] {
            let error = Manifest::parse(text).unwrap_err();
            assert!(error.contains(wanted), "{text:?}: {error}");
        }
    }

    #[test]
    fn the_template_reads_back() {
        let manifest = Manifest::parse(&template("song")).unwrap();
        let std = &manifest.dependencies["std"];
        assert!(std.requirement.matches(&semver::Version::parse(typed_music_semantics::program::STD_VERSION).unwrap()));
        assert!(manifest.typed_music.unwrap().matches(&semver::Version::parse(typed_music_semantics::LANGUAGE_VERSION).unwrap()));
    }

    #[test]
    fn the_std_manifest_reads() {
        let manifest = Manifest::parse(include_str!("../../typed-music-semantics/std/typed-music.toml")).unwrap();
        assert_eq!(manifest.name.as_deref(), Some(STD));
        assert!(manifest.typed_music.unwrap().matches(&semver::Version::parse(typed_music_semantics::LANGUAGE_VERSION).unwrap()));
    }
}
