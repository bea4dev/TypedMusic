//! The std tagged in the TypedMusic repository is the one compiled in. Goes to the
//! network: `cargo test -p typed-music-package --test published_std -- --ignored`.

use semver::Version;
use typed_music_package::manifest::{Manifest, Source};
use typed_music_package::{Git, Remote};
use typed_music_semantics::program::{STD_MODULES, STD_VERSION};

#[test]
#[ignore = "fetches from GitHub"]
fn the_published_std_is_the_compiled_in_one() {
    let cache = tempfile::tempdir().unwrap();
    let mut git = Git { cache: cache.path().to_path_buf() };
    let source = Source::std(None);
    let versions = git.versions(&source).unwrap();
    let version = Version::parse(STD_VERSION).unwrap();
    let (tag, _) = versions.get(&version).unwrap_or_else(|| panic!("no tag for std {STD_VERSION}: {versions:?}"));

    let snapshot = git.snapshot(&source, tag).unwrap();
    let manifest = Manifest::parse(&snapshot.manifest().expect("std has a typed-music.toml")).unwrap();
    assert_eq!(manifest.name.as_deref(), Some("std"));
    for (module, source) in STD_MODULES {
        let file = format!("{}.tm", module.strip_prefix("std/").unwrap());
        let (_, published) = snapshot
            .files
            .iter()
            .find(|(path, _)| *path == file)
            .unwrap_or_else(|| panic!("{tag} has no {file}"));
        assert_eq!(std::str::from_utf8(published).unwrap(), *source, "{tag}: {file} differs from the compiled-in one");
    }
}
