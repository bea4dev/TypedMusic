//! The set of source files one analysis runs over, and how they are found.
//!
//! A module is named by a path without extension: `std/core`, `main`, `songs/verse`. The
//! std modules are compiled into this crate; every other module comes from a
//! [`SourceLoader`]. Loading starts at `std/core` (the prelude, always [`FileId`] 0), then
//! the entry module, then follows `import`s breadth first, so the file order -- and with
//! it every diagnostic order -- depends only on the sources.
//!
//! Packages are modules too: `@jazz/progressions` is module `progressions` of package
//! `jazz`. Which package an `@name` means depends on who imports it, so the loader
//! resolves import paths ([`SourceLoader::resolve`]); it can also serve `std` modules
//! of another version than the compiled-in ones ([`SourceLoader::std_module`]). The
//! prelude, `std/core`, is always the compiled-in one: the evaluator implements it.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;

use typed_music_parser::{
    TypedMusicAST,
    ast::TopItem,
    error::{ParseError, ParseErrorKind},
};

use crate::symbol::FileId;

/// The std modules: name and source.
pub const STD_MODULES: &[(&str, &str)] = &[
    ("std/core", include_str!("../std/core.tm")),
    ("std/interval", include_str!("../std/interval.tm")),
    ("std/chord", include_str!("../std/chord.tm")),
    ("std/harmony", include_str!("../std/harmony.tm")),
    ("std/theory", include_str!("../std/theory.tm")),
    ("std/texture", include_str!("../std/texture.tm")),
    ("std/progressions", include_str!("../std/progressions.tm")),
    ("std/futurebass", include_str!("../std/futurebass.tm")),
];

/// The module every other module imports implicitly.
pub const PRELUDE: &str = "std/core";

/// The chord qualities chord symbols are matched against even where the module is not
/// imported. It is always loaded, after everything the entry module needs.
pub const CHORD_QUALITIES: &str = "std/chord";

/// The version of the std modules compiled in, other than the prelude. It is tagged
/// `std-v<version>` in the TypedMusic repository, which is where a project that pins
/// another version fetches it from.
pub const STD_VERSION: &str = "0.3.0";

/// The file extension of a TypedMusic source file.
pub const EXTENSION: &str = "tm";

/// Where non-std modules come from.
pub trait SourceLoader {
    /// The source of a module, or `None` when there is no such module.
    fn load(&mut self, module: &str) -> Option<String>;

    /// The name diagnostics show for a module: a file path, say.
    fn display_name(&self, module: &str) -> String {
        format!("{module}.{EXTENSION}")
    }

    /// The module an import path names, seen from `importer`: [`resolve_module_path`]
    /// unless the loader knows packages.
    fn resolve(&self, importer: &str, path: &str) -> String {
        resolve_module_path(importer, path)
    }

    /// The source and display name of a `std` module other than the prelude, when the
    /// loader serves another version of std than the compiled-in one. Asked before the
    /// compiled-in modules; `None` is "use the compiled-in one".
    fn std_module(&mut self, module: &str) -> Option<(String, String)> {
        let _ = module;
        None
    }
}

/// Loads `<root>/<module>.tm`.
pub struct FileSystemLoader {
    pub root: PathBuf,
}

impl SourceLoader for FileSystemLoader {
    fn load(&mut self, module: &str) -> Option<String> {
        std::fs::read_to_string(self.path(module)).ok()
    }

    fn display_name(&self, module: &str) -> String {
        self.path(module).display().to_string()
    }
}

impl FileSystemLoader {
    fn path(&self, module: &str) -> PathBuf {
        self.root.join(format!("{module}.{EXTENSION}"))
    }
}

/// Modules held in memory, for tests and editors.
#[derive(Default)]
pub struct MemoryLoader {
    pub modules: HashMap<String, String>,
}

impl MemoryLoader {
    pub fn new<'a>(modules: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        MemoryLoader {
            modules: modules
                .into_iter()
                .map(|(name, source)| (name.to_string(), source.to_string()))
                .collect(),
        }
    }
}

impl SourceLoader for MemoryLoader {
    fn load(&mut self, module: &str) -> Option<String> {
        self.modules.get(module).cloned()
    }
}

#[derive(Debug)]
pub struct SourceUnit {
    /// `std/core`, `main`, ...
    pub module: String,
    /// What diagnostics call the file.
    pub display_name: String,
    pub ast: TypedMusicAST,
    pub is_std: bool,
    /// Syntax errors worth reporting. In a std module, a missing function body is not one:
    /// that is how an intrinsic is declared.
    pub parse_errors: Vec<ParseError>,
}

#[derive(Debug)]
pub struct Program {
    pub units: Vec<SourceUnit>,
    /// What each `import` in each file refers to: the import's span start to the file, or
    /// `None` when the module does not exist.
    pub imports: HashMap<(FileId, usize), Option<FileId>>,
    /// The module each import path of each file was resolved to.
    pub resolved: HashMap<(FileId, String), String>,
}

impl Program {
    /// Loads the entry module and everything it imports.
    pub fn load(entry: &str, loader: &mut dyn SourceLoader) -> Program {
        let mut program = Program {
            units: Vec::new(),
            imports: HashMap::new(),
            resolved: HashMap::new(),
        };
        let mut by_name: HashMap<String, Option<FileId>> = HashMap::new();
        let mut queue = VecDeque::new();

        for name in [PRELUDE, entry] {
            if let Some(file) = program.load_module(name, loader, &mut by_name) {
                queue.push_back(file);
            }
        }

        loop {
            while let Some(file) = queue.pop_front() {
                let unit = &program.units[file.0 as usize];
                let requests: Vec<(usize, String, String)> = unit
                    .ast
                    .ast()
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        TopItem::Import(import) => import.module.as_ref().ok().map(|module| {
                            let path = unquote(module.value);
                            (import.span.start, path.to_string(), loader.resolve(&unit.module, path))
                        }),
                        _ => None,
                    })
                    .collect();

                for (span_start, path, name) in requests {
                    program.resolved.insert((file, path), name.clone());
                    let known = by_name.contains_key(&name);
                    let target = match by_name.get(&name) {
                        Some(target) => *target,
                        None => program.load_module(&name, loader, &mut by_name),
                    };
                    if !known && let Some(target) = target {
                        queue.push_back(target);
                    }
                    program.imports.insert((file, span_start), target);
                }
            }
            if by_name.contains_key(CHORD_QUALITIES) {
                break;
            }
            match program.load_module(CHORD_QUALITIES, loader, &mut by_name) {
                Some(file) => queue.push_back(file),
                None => break,
            }
        }

        program
    }

    fn load_module(
        &mut self,
        name: &str,
        loader: &mut dyn SourceLoader,
        by_name: &mut HashMap<String, Option<FileId>>,
    ) -> Option<FileId> {
        let pinned = (name.starts_with("std/") && name != PRELUDE)
            .then(|| loader.std_module(name))
            .flatten();
        let std_source = STD_MODULES
            .iter()
            .find(|(module, _)| *module == name)
            .map(|(_, source)| (source.to_string(), format!("<{name}>")));
        let std_source = pinned.or(std_source);
        let is_std = std_source.is_some();
        let (source, display_name) = match std_source {
            Some(found) => found,
            None if name.starts_with("std/") => {
                by_name.insert(name.to_string(), None);
                return None;
            }
            None => match loader.load(name) {
                Some(source) => (source, loader.display_name(name)),
                None => {
                    by_name.insert(name.to_string(), None);
                    return None;
                }
            },
        };

        let ast = TypedMusicAST::parse(source);
        let parse_errors = ast
            .errors()
            .iter()
            .filter(|error| !(is_std && error.kind == ParseErrorKind::MissingFunctionBody))
            .cloned()
            .collect();
        let file = FileId(self.units.len() as u32);
        self.units.push(SourceUnit {
            module: name.to_string(),
            display_name,
            ast,
            is_std,
            parse_errors,
        });
        by_name.insert(name.to_string(), Some(file));
        Some(file)
    }

    /// The entry module: the first one loaded after the prelude, unless it was missing.
    pub fn entry(&self) -> Option<FileId> {
        match self.units.get(1) {
            Some(unit) if !unit.is_std => Some(FileId(1)),
            _ => None,
        }
    }

    pub fn unit(&self, file: FileId) -> &SourceUnit {
        &self.units[file.0 as usize]
    }

    pub fn files(&self) -> impl Iterator<Item = FileId> + use<'_> {
        (0..self.units.len() as u32).map(FileId)
    }

    /// The file a module was loaded into.
    pub fn file_of(&self, module: &str) -> Option<FileId> {
        self.units
            .iter()
            .position(|unit| unit.module == module)
            .map(|index| FileId(index as u32))
    }

    /// The module an import path of `file` names, as it was resolved when loading (or
    /// would be, for a path no import has).
    pub fn resolve(&self, file: FileId, path: &str) -> String {
        let path = path.trim_matches('"');
        match self.resolved.get(&(file, path.to_string())) {
            Some(module) => module.clone(),
            None => resolve_module_path(&self.unit(file).module, path),
        }
    }

    /// Every syntax error, by file.
    pub fn parse_errors(&self) -> impl Iterator<Item = (FileId, &ParseError)> + use<'_> {
        self.files().flat_map(move |file| {
            self.unit(file)
                .parse_errors
                .iter()
                .map(move |error| (file, error))
        })
    }

    /// The text of a span.
    pub fn text(&self, file: FileId, span: &Range<usize>) -> &str {
        self.unit(file).ast.text(span)
    }
}

impl typed_music_diagnostics::Sources for Program {
    fn name(&self, file: u32) -> &str {
        &self.units[file as usize].display_name
    }

    fn text(&self, file: u32) -> &str {
        self.units[file as usize].ast.source()
    }
}

/// `"std/theory"` -> `std/theory`. Escapes are not expected in module paths.
pub(crate) fn unquote(literal: &str) -> &str {
    literal
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(literal)
}

/// The module an import path names, seen from `importer`.
///
/// - `std/...` is a std module.
/// - `@name/...` is a module of a package, named as-is: a loader that knows packages
///   maps the name to the package the importer depends on.
/// - `./x` and `../x` are relative to the importing module's directory.
/// - Anything else is relative to the root -- of the importer's package, when the
///   importer is in one (`@jazz/a` importing `lib/b` gets `@jazz/lib/b`). A path never
///   climbs out of the package it starts in.
pub fn resolve_module_path(importer: &str, path: &str) -> String {
    let path = path.strip_suffix(".tm").unwrap_or(path);
    if path.starts_with("std/") || path.starts_with('@') {
        return path.to_string();
    }
    // the importer's package, which `..` stops at
    let package = importer.starts_with('@').then(|| importer.split('/').next().unwrap_or(importer));

    let mut segments: Vec<&str> = if path.starts_with("./") || path.starts_with("../") {
        let mut directory: Vec<&str> = importer.split('/').collect();
        directory.pop();
        directory
    } else {
        package.into_iter().collect()
    };
    let floor = usize::from(package.is_some());

    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.len() > floor {
                    segments.pop();
                }
            }
            segment => segments.push(segment),
        }
    }
    segments.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths() {
        assert_eq!(resolve_module_path("main", "std/theory"), "std/theory");
        assert_eq!(resolve_module_path("songs/verse", "./chorus"), "songs/chorus");
        assert_eq!(resolve_module_path("songs/verse", "../lib/a.tm"), "lib/a");
        assert_eq!(resolve_module_path("songs/verse", "lib/a"), "lib/a");
    }

    #[test]
    fn module_paths_in_packages() {
        assert_eq!(resolve_module_path("main", "@jazz/ii-v"), "@jazz/ii-v");
        assert_eq!(resolve_module_path("@jazz/voicing/drop2", "./close"), "@jazz/voicing/close");
        assert_eq!(resolve_module_path("@jazz/voicing/drop2", "lib/a"), "@jazz/lib/a");
        assert_eq!(resolve_module_path("@jazz/a", "../../../b"), "@jazz/b");
        assert_eq!(resolve_module_path("@jazz/a", "std/chord"), "std/chord");
    }

    /// Serves `@pkg` modules and a std of its own.
    struct Packages(MemoryLoader);

    impl SourceLoader for Packages {
        fn load(&mut self, module: &str) -> Option<String> {
            self.0.load(module)
        }

        fn resolve(&self, importer: &str, path: &str) -> String {
            // `@j` is package `jazz.v1`, from anywhere
            match path.strip_prefix("@j/") {
                Some(rest) => format!("@jazz.v1/{rest}"),
                None => resolve_module_path(importer, path),
            }
        }

        fn std_module(&mut self, module: &str) -> Option<(String, String)> {
            (module == "std/theory").then(|| ("const PINNED = 1".to_string(), "pinned/theory.tm".to_string()))
        }
    }

    #[test]
    fn a_loader_resolves_packages_and_serves_std() {
        let mut loader = Packages(MemoryLoader::new([
            ("main", "import * from \"@j/a\"\nimport * from \"std/theory\""),
            ("@jazz.v1/a", "import * from \"./b\""),
            ("@jazz.v1/b", ""),
        ]));
        let program = Program::load("main", &mut loader);
        let modules: Vec<&str> = program.units.iter().map(|unit| unit.module.as_str()).collect();
        assert_eq!(modules, ["std/core", "main", "@jazz.v1/a", "std/theory", "@jazz.v1/b", "std/chord", "std/interval"]);
        let theory = program.unit(program.file_of("std/theory").unwrap());
        assert!(theory.is_std);
        assert_eq!(theory.display_name, "pinned/theory.tm");
        assert_eq!(program.resolve(FileId(1), "\"@j/a\""), "@jazz.v1/a");
    }
}
