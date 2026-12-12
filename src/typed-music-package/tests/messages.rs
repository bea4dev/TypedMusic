//! Every message key the package crate produces has an entry in the catalogs.

use typed_music_diagnostics::Catalog;

#[test]
fn package_messages_are_defined() {
    let sources = [
        include_str!("../src/cache.rs"),
        include_str!("../src/commands.rs"),
        include_str!("../src/lock.rs"),
        include_str!("../src/manifest.rs"),
        include_str!("../src/project.rs"),
        include_str!("../src/remote.rs"),
        include_str!("../src/resolve.rs"),
    ];
    let mut keys = Vec::new();
    for source in sources {
        let mut rest = source;
        while let Some(start) = rest.find("\"package.") {
            let after = &rest[start + 1..];
            let end = after.find('"').unwrap();
            keys.push(after[..end].to_string());
            rest = &after[end..];
        }
    }
    assert!(keys.len() > 20, "{keys:?}");
    for language in ["en", "ja"] {
        let defined = Catalog::keys_of(language);
        let missing: Vec<&String> = keys.iter().filter(|key| !defined.contains(key)).collect();
        assert!(missing.is_empty(), "{language} lacks {missing:?}");
    }
}
