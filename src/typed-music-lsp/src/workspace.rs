//! The documents the editor has open, where they are, and the programs they make.
//!
//! A file's directory is the root its imports are found from, as with the command line:
//! `song.tm` is module `song` of its directory, and `import "lib/x"` is `lib/x.tm` next
//! to it. An open document stands in for its file in every root above it, so unsaved
//! edits to `lib/x.tm` are seen by `song.tm`.
//!
//! The std modules have no files; they are written once to a cache directory so that
//! "go to definition" can open them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;
use typed_music_ide::LineIndex;
use typed_music_semantics::program::{EXTENSION, STD_MODULES};
use typed_music_semantics::{FileId, FileSystemLoader, Program, SourceLoader};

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
}

/// The module name the std entry program is given; it imports every std module.
const STD_ENTRY: &str = "__typed_music_std__";

impl Workspace {
    pub fn new() -> Workspace {
        Workspace {
            documents: HashMap::new(),
            std_dir: write_std(),
        }
    }

    /// The root a file's program is found from: its directory.
    pub fn root_of(path: &Path) -> PathBuf {
        path.parent().map(Path::to_path_buf).unwrap_or_default()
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

    /// The open documents under `root`, by module.
    pub fn documents_under(&self, root: &Path) -> HashMap<String, &Document> {
        self.documents
            .values()
            .filter(|document| !self.is_std_file(&document.path))
            .filter_map(|document| Some((Workspace::module_in(root, &document.path)?, document)))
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
        let root = Workspace::root_of(path);
        let module = Workspace::module_in(&root, path)?;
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
            disk: FileSystemLoader { root: root.clone() },
        };
        let program = Program::load(&module, &mut loader);
        let file = program.file_of(&module)?;
        Some(Built { program, file, root })
    }

    /// Where a file of a program is on disk.
    pub fn path_of(&self, built: &Built, file: FileId) -> Option<PathBuf> {
        let unit = built.program.unit(file);
        if unit.is_std {
            return self.std_dir.as_ref().map(|dir| dir.join(format!("{}.{EXTENSION}", unit.module)));
        }
        Some(built.root.join(format!("{}.{EXTENSION}", unit.module)))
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

/// Open documents over the files of a root.
struct Overlay {
    texts: HashMap<String, String>,
    disk: FileSystemLoader,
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
