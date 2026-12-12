mod common;

use typed_music_semantics::{analyze, program::STD_MODULES};

#[test]
fn the_std_modules_are_clean() {
    let imports: String = STD_MODULES
        .iter()
        .map(|(name, _)| format!("import * from \"{name}\"\n"))
        .collect();
    let program = common::program(&imports, &[]);
    let analysis = analyze(&program);
    assert!(
        analysis.diagnostics().is_empty(),
        "{}",
        common::report(&analysis)
    );
}
