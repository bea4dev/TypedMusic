//! Every message key the compiler can produce has an entry in the catalogs.

use typed_music_diagnostics::Catalog;

/// The `"section.key"` strings in a source file.
fn keys_in(source: &str, section: &str) -> Vec<String> {
    let prefix = format!("\"{section}.");
    let mut keys = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find(&prefix) {
        let after = &rest[start + 1..];
        let end = after.find('"').unwrap();
        keys.push(after[..end].to_string());
        rest = &after[end..];
    }
    assert!(!keys.is_empty(), "no `{section}.` keys found");
    keys
}

fn assert_defined(keys: &[String]) {
    for language in ["en", "ja"] {
        let defined = Catalog::keys_of(language);
        let missing: Vec<&String> = keys.iter().filter(|key| !defined.contains(key)).collect();
        assert!(missing.is_empty(), "{language} lacks {missing:?}");
    }
}

#[test]
fn syntax_messages_are_defined() {
    assert_defined(&keys_in(
        include_str!("../../typed-music-parser/src/error.rs"),
        "syntax",
    ));
}

#[test]
fn semantic_messages_are_defined() {
    assert_defined(&keys_in(include_str!("../src/error.rs"), "semantics"));
    assert_defined(&keys_in(include_str!("../src/semantics/collect.rs"), "ui"));
}
