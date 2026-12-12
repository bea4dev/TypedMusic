//! The documents the editor has open, where they are, and the programs they make.
//!
//! A file's root is its project's, as with the command line: the nearest directory above
//! it with a `typed-music.toml`, else its own directory. `song.tm` is module `song` of
//! its root, and `import "lib/x"` is `lib/x.tm` there. An open document stands in for
//! its file in every root above it, so unsaved edits to `lib/x.tm` are seen by
//! `song.tm`. The packages a project uses are where its lock says, in the package cache;
//! their files, opened from "go to definition", belong to the project that led there.
//!
//! The compiled-in std modules have no files; they are written once to a cache
//! directory so that "go to definition" can open them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;
use typed_music_ide::LineIndex;
use typed_music_semantics::program::{EXTENSION, STD_MODULES};
use typed_music_package::{Project, ProjectLoader, Stamp};
use typed_music_semantics::{FileId, Program, SourceLoader};

pub struct Document {
    pub text: String,
    pub index: LineIndex,
    pub path: PathBuf,
    /// The client's version of the text.
    pub version: i32,
}

impl Document {
    pub fn new(text: String, path: PathBuf) -> Document {
        Document {
            index: LineIndex::new(&text),
            text,
            path,
            version: 0,
        }
    }

    pub fn set_text(&mut self, text: String) {
        self.index = LineIndex::new(&text);
        self.text = text;
    }
}

/// The program a request is answered from.
pub struct Built {
    pub program: Program,
    /// The file the request is about.
    pub file: FileId,
    /// Where non-std modules were found from.
    pub root: PathBuf,
}

pub struct Workspace {
    /// By URI.
    pub documents: HashMap<String, Document>,
    /// Where the std modules are written, if that worked.
    pub std_dir: Option<PathBuf>,
    /// The projects read so far, by root, and when their files were read.
    projects: RefCell<HashMap<PathBuf, (Project, Stamp)>>,
    /// The package directories those projects use, and the root of the project.
    owners: RefCell<HashMap<PathBuf, PathBuf>>,
}

/// The module name the std entry program is given; it imports every std module.
const STD_ENTRY: &str = "__typed_music_std__";

impl Workspace {
    pub fn new() -> Workspace {
        Workspace {
            documents: HashMap::new(),
            std_dir: write_std(),
            projects: RefCell::new(HashMap::new()),
            owners: RefCell::new(HashMap::new()),
        }
    }

    /// The project at `root`, read again when its manifest or lock changed, or when it
    /// was waiting for packages to be fetched.
    pub fn project(&self, root: &Path) -> Project {
        let stamp = Project::stamp(root);
        if let Some((project, read)) = self.projects.borrow().get(root)
            && *read == stamp
            && !project.needs_fetch
        {
            return project.clone();
        }
        let project = Project::open(root);
        let mut owners = self.owners.borrow_mut();
        for dir in project.package_dirs() {
            owners.insert(dir, root.to_path_buf());
        }
        self.projects.borrow_mut().insert(root.to_path_buf(), (project.clone(), stamp));
        project
    }

    /// The root of the project a file belongs to: the one using the package it is in,
    /// else the nearest directory above it with a `typed-music.toml`, else its own.
    pub fn root_of(&self, path: &Path) -> PathBuf {
        if let Some(root) = self.owner_of(path) {
            return root;
        }
        Project::root_of(path.parent().unwrap_or(Path::new("")))
    }

    fn owner_of(&self, path: &Path) -> Option<PathBuf> {
        self.owners
            .borrow()
            .iter()
            .find(|(dir, _)| path.starts_with(dir))
            .map(|(_, root)| root.clone())
    }

    /// The module a file is in the project at `root`: `lib/x` for `<root>/lib/x.tm`,
    /// `@jazz/ii-v` for a file of package `jazz`.
    pub fn module_of(&self, root: &Path, path: &Path) -> Option<String> {
        self.project(root).module_of(path)
    }

    /// The file a module of the project at `root` is.
    pub fn module_file(&self, root: &Path, module: &str) -> Option<PathBuf> {
        if let Some(path) = self.project(root).module_path(module) {
            return Some(path);
        }
        // the compiled-in std
        module
            .starts_with("std/")
            .then(|| self.std_dir.as_ref().map(|dir| dir.join(format!("{module}.{EXTENSION}"))))
            .flatten()
    }

    /// Whether a file is a library's -- std's or a fetched package's -- rather than one
    /// the user works on: it is not checked, and has no lenses.
    pub fn is_library_file(&self, path: &Path) -> bool {
        self.is_std_file(path) || self.owner_of(path).is_some()
    }

    /// The module a file is under `root`: `lib/x` for `<root>/lib/x.tm`.
    pub fn module_in(root: &Path, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(root).ok()?;
        let relative = relative.with_extension("");
        let parts: Vec<String> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    pub fn is_std_file(&self, path: &Path) -> bool {
        self.std_dir.as_ref().is_some_and(|dir| path.starts_with(dir))
    }

    /// The open documents of the project at `root`, by module.
    pub fn documents_under(&self, root: &Path) -> HashMap<String, &Document> {
        let project = self.project(root);
        self.documents
            .values()
            .filter(|document| !self.is_library_file(&document.path))
            .filter_map(|document| Some((project.module_of(&document.path)?, document)))
            .collect()
    }

    /// Loads the program of the file at `path`, with its text replaced by `patched`
    /// when given (completion analyses a patched text).
    pub fn build(&self, path: &Path, patched: Option<&str>) -> Option<Built> {
        if self.is_std_file(path) {
            let dir = self.std_dir.as_ref()?;
            let module = Workspace::module_in(dir, path)?;
            let imports: String = STD_MODULES.iter().map(|(name, _)| format!("import * from \"{name}\"\n")).collect();
            let mut loader = typed_music_semantics::MemoryLoader::new([(STD_ENTRY, imports.as_str())]);
            let program = Program::load(STD_ENTRY, &mut loader);
            let file = program.file_of(&module)?;
            return Some(Built {
                program,
                file,
                root: dir.clone(),
            });
        }
        let root = self.root_of(path);
        let project = self.project(&root);
        let module = project.module_of(path)?;
        let mut texts: HashMap<String, String> = self
            .documents_under(&root)
            .into_iter()
            .map(|(module, document)| (module, document.text.clone()))
            .collect();
        if let Some(patched) = patched {
            texts.insert(module.clone(), patched.to_string());
        }
        let mut loader = Overlay {
            texts,
            disk: project.loader(),
        };
        let program = Program::load(&module, &mut loader);
        let file = program.file_of(&module)?;
        Some(Built { program, file, root })
    }

    /// Where a file of a program is on disk.
    pub fn path_of(&self, built: &Built, file: FileId) -> Option<PathBuf> {
        let unit = built.program.unit(file);
        if unit.is_std && self.std_dir.as_ref() == Some(&built.root) {
            return self.std_dir.as_ref().map(|dir| dir.join(format!("{}.{EXTENSION}", unit.module)));
        }
        self.module_file(&built.root, &unit.module)
    }

    pub fn uri_of(&self, built: &Built, file: FileId) -> Option<Uri> {
        self.path_of(built, file).and_then(|path| path_to_uri(&path))
    }

    /// The text of a module of `root`: the open document, or the file.
    pub fn text_of(&self, path: &Path) -> Option<String> {
        if let Some(uri) = path_to_uri(path)
            && let Some(document) = self.documents.get(uri.as_str())
        {
            return Some(document.text.clone());
        }
        std::fs::read_to_string(path).ok()
    }
}

/// Open documents over the files of a project.
struct Overlay {
    texts: HashMap<String, String>,
    disk: ProjectLoader,
}

impl SourceLoader for Overlay {
    fn load(&mut self, module: &str) -> Option<String> {
        match self.texts.get(module) {
            Some(text) => Some(text.clone()),
            None => self.disk.load(module),
        }
    }

    fn display_name(&self, module: &str) -> String {
        self.disk.display_name(module)
    }

    fn resolve(&self, importer: &str, path: &str) -> String {
        self.disk.resolve(importer, path)
    }

    fn std_module(&mut self, module: &str) -> Option<(String, String)> {
        self.disk.std_module(module)
    }
}

/// Writes the std sources under the user's cache directory, once per version of them.
fn write_std() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
    // a hash of the sources names the directory, so an update gets a fresh copy
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, source) in STD_MODULES {
        for byte in name.bytes().chain(source.bytes()) {
            hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let dir = base.join("typed-music").join(format!("std-{hash:016x}"));
    for (name, source) in STD_MODULES {
        let path = dir.join(format!("{name}.{EXTENSION}"));
        if std::fs::read_to_string(&path).ok().as_deref() != Some(source) {
            std::fs::create_dir_all(path.parent()?).ok()?;
            std::fs::write(&path, source).ok()?;
        }
    }
    Some(dir)
}

// ---- URIs ----------------------------------------------------------------------

/// `file:///home/a%20b/x.tm` -> `/home/a b/x.tm`
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let text = uri.as_str();
    let rest = text.strip_prefix("file://")?;
    let decoded = percent_decode(rest)?;
    // `file:///C:/x` on Windows
    #[cfg(windows)]
    let decoded = decoded.strip_prefix('/').map(str::to_string).unwrap_or(decoded);
    Some(PathBuf::from(decoded))
}

pub fn path_to_uri(path: &Path) -> Option<Uri> {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::from("file://");
    if !text.starts_with('/') {
        encoded.push('/');
    }
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => encoded.push(byte as char),
            b':' if cfg!(windows) => encoded.push(':'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    Uri::from_str(&encoded).ok()
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        let path = PathBuf::from("/home/me/曲 1/song.tm");
        let uri = path_to_uri(&path).unwrap();
        assert!(uri.as_str().starts_with("file:///home/me/%E6"));
        assert_eq!(uri_to_path(&uri).unwrap(), path);
    }

    #[test]
    fn modules_under_a_root() {
        let root = Path::new("/w");
        assert_eq!(Workspace::module_in(root, Path::new("/w/lib/x.tm")).as_deref(), Some("lib/x"));
        assert_eq!(Workspace::module_in(root, Path::new("/elsewhere/x.tm")), None);
    }
}
