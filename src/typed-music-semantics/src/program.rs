//! The set of source files one analysis runs over, and how they are found.
//!
//! A module is named by a path without extension: `std/core`, `main`, `songs/verse`. The
//! std modules are compiled into this crate; every other module comes from a
//! [`SourceLoader`]. Loading starts at `std/core` (the prelude, always [`FileId`] 0), then
//! the entry module, then follows `import`s breadth first, so the file order -- and with
//! it every diagnostic order -- depends only on the sources.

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
    ("std/theory", include_str!("../std/theory.tm")),
];

/// The module every other module imports implicitly.
pub const PRELUDE: &str = "std/core";

/// The chord qualities chord symbols are matched against even where the module is not
/// imported. It is always loaded, after everything the entry module needs.
pub const CHORD_QUALITIES: &str = "std/chord";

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
}

impl Program {
    /// Loads the entry module and everything it imports.
    pub fn load(entry: &str, loader: &mut dyn SourceLoader) -> Program {
        let mut program = Program {
            units: Vec::new(),
            imports: HashMap::new(),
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
                let requests: Vec<(usize, String)> = unit
                    .ast
                    .ast()
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        TopItem::Import(import) => import.module.as_ref().ok().map(|module| {
                            (
                                import.span.start,
                                resolve_module_path(&unit.module, unquote(module.value)),
                            )
                        }),
                        _ => None,
                    })
                    .collect();

                for (span_start, name) in requests {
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
        let std_source = STD_MODULES
            .iter()
            .find(|(module, _)| *module == name)
            .map(|(_, source)| *source);
        let is_std = std_source.is_some();
        let (source, display_name) = match std_source {
            Some(source) => (source.to_string(), format!("<{name}>")),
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
/// - `./x` and `../x` are relative to the importing module's directory.
/// - Anything else is relative to the root.
pub fn resolve_module_path(importer: &str, path: &str) -> String {
    let path = path.strip_suffix(".tm").unwrap_or(path);
    if path.starts_with("std/") {
        return path.to_string();
    }

    let mut segments: Vec<&str> = if path.starts_with("./") || path.starts_with("../") {
        let mut directory: Vec<&str> = importer.split('/').collect();
        directory.pop();
        directory
    } else {
        Vec::new()
    };

    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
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
}
