//! A project as the checker sees it: its root, and where each module is -- read from the
//! manifest, the lock and the cache, with no network and no git. What is missing (a
//! package not fetched, a lock older than the manifest) is a [problem](Project::problems)
//! to report, not a reason to fetch: fetching is `typed-music fetch`, asked for.
//!
//! Modules are named as the semantics crate expects:
//!
//! - `song`, `lib/x`: `<root>/song.tm`, `<root>/lib/x.tm`;
//! - `@<id>/x`: module `x` of the package with that id in the lock. The project's own
//!   dependencies have their own names as ids, so `@jazz/ii-v` stays `@jazz/ii-v`;
//!   which package an `@name` of a package's file means is that package's business;
//! - `std/x`: the pinned std, when the lock has another version than the compiled-in.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use semver::Version;
use typed_music_diagnostics::Message;
use typed_music_semantics::program::{EXTENSION, resolve_module_path};
use typed_music_semantics::{LANGUAGE_VERSION, SourceLoader};

use crate::cache::{cache_root, package_dir};
use crate::lock::Lock;
use crate::manifest::{LOCK, MANIFEST, Manifest};
use crate::resolve::is_compiled_in_std;

#[derive(Debug, Clone)]
pub struct Project {
    /// The directory of the manifest, or the file's own directory when there is none.
    pub root: PathBuf,
    pub manifest: Option<Manifest>,
    /// What keeps the project from being checked as it says: each a whole sentence.
    pub problems: Vec<Message>,
    /// Whether `typed-music fetch` would mend the problems.
    pub needs_fetch: bool,
    layout: Arc<Layout>,
}

/// Where the modules are.
#[derive(Debug, Default)]
struct Layout {
    root: PathBuf,
    /// The project's dependencies: name to package id.
    dependencies: BTreeMap<String, String>,
    /// By id.
    packages: HashMap<String, Installed>,
    /// The pinned std's directory, when it is not the compiled-in one.
    std_dir: Option<PathBuf>,
}

#[derive(Debug)]
struct Installed {
    dir: PathBuf,
    dependencies: BTreeMap<String, String>,
}

/// When the manifest and the lock last changed, to tell when to read them again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp(Option<SystemTime>, Option<SystemTime>);

impl Project {
    /// The root of the project a directory is in: the nearest directory holding a
    /// `typed-music.toml`, else the directory itself.
    pub fn root_of(dir: &Path) -> PathBuf {
        dir.ancestors()
            .find(|ancestor| ancestor.join(MANIFEST).is_file())
            .unwrap_or(dir)
            .to_path_buf()
    }

    /// The project of a source file.
    pub fn of_file(path: &Path) -> Project {
        let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Project::open(&Project::root_of(dir))
    }

    /// Reads the project at `root`.
    pub fn open(root: &Path) -> Project {
        Project::open_with(root, cache_root())
    }

    pub fn open_with(root: &Path, cache: Option<PathBuf>) -> Project {
        let mut project = Project {
            root: root.to_path_buf(),
            manifest: None,
            problems: Vec::new(),
            needs_fetch: false,
            layout: Arc::new(Layout {
                root: root.to_path_buf(),
                ..Layout::default()
            }),
        };
        let manifest_path = root.join(MANIFEST);
        if !manifest_path.is_file() {
            return project;
        }
        let manifest = match Manifest::read(&manifest_path) {
            Ok(manifest) => manifest,
            Err(problem) => {
                project.problems.push(problem);
                return project;
            }
        };
        if let Some(required) = &manifest.typed_music
            && !Version::parse(LANGUAGE_VERSION).is_ok_and(|current| required.matches(&current))
        {
            project.problems.push(
                Message::key("package.toolchain_too_old")
                    .arg("required", required)
                    .arg("current", LANGUAGE_VERSION),
            );
        }
        let dependencies = !manifest.dependencies.is_empty();
        project.manifest = Some(manifest);
        if !dependencies {
            return project;
        }

        let lock = match Lock::read(&root.join(LOCK)) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                project.needs_fetch = true;
                project.problems.push(Message::key("package.not_fetched"));
                return project;
            }
            Err(problem) => {
                project.needs_fetch = true;
                project.problems.push(problem);
                return project;
            }
        };
        if !lock.answers(project.manifest.as_ref().expect("read above")) {
            project.needs_fetch = true;
            project.problems.push(Message::key("package.lock_out_of_date"));
        }
        let Some(cache) = cache else {
            project.problems.push(Message::key("package.no_cache"));
            return project;
        };

        let mut layout = Layout {
            root: root.to_path_buf(),
            dependencies: lock.dependencies.clone(),
            ..Layout::default()
        };
        let mut missing = false;
        for package in &lock.packages {
            if package.is_std() && package.version().is_some_and(|version| is_compiled_in_std(&version)) {
                continue;
            }
            let dir = package_dir(&cache, package);
            missing |= package.commit.is_empty() || !dir.is_dir();
            if package.is_std() {
                layout.std_dir = Some(dir);
            } else {
                layout.packages.insert(
                    package.id.clone(),
                    Installed {
                        dir,
                        dependencies: package.dependencies.clone(),
                    },
                );
            }
        }
        if missing && !project.needs_fetch {
            project.needs_fetch = true;
            project.problems.push(Message::key("package.not_fetched"));
        }
        project.layout = Arc::new(layout);
        project
    }

    pub fn stamp(root: &Path) -> Stamp {
        let modified = |name: &str| std::fs::metadata(root.join(name)).and_then(|meta| meta.modified()).ok();
        Stamp(modified(MANIFEST), modified(LOCK))
    }

    pub fn has_manifest(&self) -> bool {
        self.root.join(MANIFEST).is_file()
    }

    /// The loader of the project's modules.
    pub fn loader(&self) -> ProjectLoader {
        ProjectLoader {
            layout: self.layout.clone(),
        }
    }

    /// The file a module is, if it has one (the compiled-in std has none).
    pub fn module_path(&self, module: &str) -> Option<PathBuf> {
        self.layout.module_path(module)
    }

    /// The module a file is: under the root, in a package, or in the pinned std.
    pub fn module_of(&self, path: &Path) -> Option<String> {
        let module_in = |dir: &Path| -> Option<String> {
            let relative = path.strip_prefix(dir).ok()?.with_extension("");
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            (!parts.is_empty()).then(|| parts.join("/"))
        };
        for (id, package) in &self.layout.packages {
            if let Some(module) = module_in(&package.dir) {
                return Some(format!("@{id}/{module}"));
            }
        }
        if let Some(dir) = &self.layout.std_dir
            && let Some(module) = module_in(dir)
        {
            return Some(format!("std/{module}"));
        }
        module_in(&self.root)
    }

    /// The directories of the fetched packages (and of the pinned std).
    pub fn package_dirs(&self) -> Vec<PathBuf> {
        self.layout
            .packages
            .values()
            .map(|package| package.dir.clone())
            .chain(self.layout.std_dir.clone())
            .collect()
    }

    /// The module an import path in `importer` names.
    pub fn resolve(&self, importer: &str, path: &str) -> String {
        self.layout.resolve(importer, path)
    }
}

impl Layout {
    fn module_path(&self, module: &str) -> Option<PathBuf> {
        let file = |dir: &Path, rest: &str| dir.join(format!("{rest}.{EXTENSION}"));
        if let Some(rest) = module.strip_prefix("std/") {
            return self.std_dir.as_ref().map(|dir| file(dir, rest));
        }
        if let Some(rest) = module.strip_prefix('@') {
            let (id, rest) = rest.split_once('/')?;
            return self.packages.get(id).map(|package| file(&package.dir, rest));
        }
        Some(file(&self.root, module))
    }

    fn resolve(&self, importer: &str, path: &str) -> String {
        let Some(rest) = path.strip_prefix('@') else {
            return resolve_module_path(importer, path);
        };
        let (name, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let rest = rest.strip_suffix(".tm").unwrap_or(rest);
        let dependencies = match importer.strip_prefix('@').and_then(|importer| importer.split('/').next()) {
            Some(package) => self.packages.get(package).map(|package| &package.dependencies),
            None => Some(&self.dependencies),
        };
        // `..` never climbs out of the package
        let mut parts: Vec<&str> = Vec::new();
        for part in rest.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        let rest = parts.join("/");
        match dependencies.and_then(|dependencies| dependencies.get(name)) {
            Some(id) => format!("@{id}/{rest}"),
            // a name no one depends on: a module that cannot exist
            None => format!("@?{name}/{rest}"),
        }
    }
}

/// Reads the modules of a project from disk.
pub struct ProjectLoader {
    layout: Arc<Layout>,
}

impl SourceLoader for ProjectLoader {
    fn load(&mut self, module: &str) -> Option<String> {
        std::fs::read_to_string(self.layout.module_path(module)?).ok()
    }

    fn display_name(&self, module: &str) -> String {
        match self.layout.module_path(module) {
            Some(path) => path.display().to_string(),
            None => format!("{module}.{EXTENSION}"),
        }
    }

    fn resolve(&self, importer: &str, path: &str) -> String {
        self.layout.resolve(importer, path)
    }

    fn std_module(&mut self, module: &str) -> Option<(String, String)> {
        let path = self.layout.std_dir.as_ref()?.join(format!("{}.{EXTENSION}", module.strip_prefix("std/")?));
        let source = std::fs::read_to_string(&path).ok()?;
        Some((source, path.display().to_string()))
    }
}
