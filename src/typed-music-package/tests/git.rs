//! Packages fetched with the real `git`, from repositories on disk, then checked.

use std::path::Path;
use std::process::Command;

use typed_music_diagnostics::Catalog;
use typed_music_package::commands::{add, fetch, init, update};
use typed_music_package::{Git, Project};
use typed_music_semantics::{Program, analyze};

/// Runs git in `dir`, away from the user's configuration.
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

fn commit(dir: &Path, files: &[(&str, &str)], tag: &str, annotated: bool) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", tag]);
    if annotated {
        git(dir, &["tag", "-a", tag, "-m", tag]);
    } else {
        git(dir, &["tag", tag]);
    }
}

fn say(messages: &[typed_music_diagnostics::Message]) -> String {
    let catalog = Catalog::for_language("en");
    messages.iter().map(|message| catalog.render(message)).collect::<Vec<_>>().join("\n")
}

#[test]
fn packages_from_git_are_fetched_and_checked() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let cache = workspace.path().join("cache");

    // a voicing package at the top of its repository
    let voicing = workspace.path().join("tm-voicing");
    std::fs::create_dir_all(&voicing).unwrap();
    git(&voicing, &["init", "-q", "-b", "main"]);
    let shell = |name: &str| format!("/// The {name} voicing.\nexport const {name}: int = 4\n");
    commit(&voicing, &[("typed-music.toml", "[package]\nname = \"voicing\"\n"), ("shell.tm", &shell("SHELL"))], "v1.0.0", true);
    commit(&voicing, &[("shell.tm", &format!("{}export const ROOTLESS: int = 3\n", shell("SHELL")))], "v1.1.0", false);

    // a jazz package in a directory of a bigger repository, needing voicing 1.1
    let mono = workspace.path().join("mono");
    std::fs::create_dir_all(&mono).unwrap();
    git(&mono, &["init", "-q", "-b", "main"]);
    let jazz_manifest = format!(
        "[package]\nname = \"jazz\"\n\n[dependencies]\nvoicing = {{ git = \"{}\", version = \"1.1\" }}\n",
        voicing.display()
    );
    commit(
        &mono,
        &[
            ("jazz/typed-music.toml", &jazz_manifest),
            ("jazz/ii-v.tm", "import { ROOTLESS } from \"@voicing/shell\"\nimport * from \"./lib/tones\"\n\nexport const VOICES: int = ROOTLESS + TONES\n"),
            ("jazz/lib/tones.tm", "export const TONES: int = 1\n"),
            ("README.md", "not a package file"),
        ],
        "jazz/v0.2.0",
        false,
    );

    // the project
    let song = workspace.path().join("song");
    std::fs::create_dir_all(song.join("parts")).unwrap();
    init(&song, None).unwrap();
    let mut remote = Git { cache: cache.clone() };
    let mono_url = mono.display().to_string();
    let said = add(&song, &mono_url, Some("jazz"), Some("jazz"), None, &mut remote, &cache).unwrap();
    let said = say(&said);
    assert!(said.contains("added jazz = \"0.2.0\""), "{said}");
    assert!(said.contains("fetched jazz 0.2.0") && said.contains("fetched voicing 1.1.0"), "{said}");
    std::fs::write(
        song.join("parts/verse.tm"),
        "import { VOICES } from \"@jazz/ii-v\"\nimport { SHELL } from \"@jazz/../../voicing\"\n\nconst ALL: int = VOICES\n",
    )
    .unwrap();

    let project = Project::open_with(&song, Some(cache.clone()));
    assert!(project.problems.is_empty(), "{}", say(&project.problems));
    let mut loader = project.loader();
    let program = Program::load("parts/verse", &mut loader);
    let analysis = analyze(&program);
    let modules: Vec<&str> = program.units.iter().map(|unit| unit.module.as_str()).collect();
    assert!(modules.contains(&"@jazz/ii-v") && modules.contains(&"@jazz/lib/tones") && modules.contains(&"@voicing/shell"), "{modules:?}");
    // the second import climbs out of jazz: there is no such module, and the hint says why
    let errors: Vec<String> = analysis.diagnostics().iter().map(|d| Catalog::for_language("en").render(&d.message)).collect();
    assert_eq!(errors, ["there is no module `@jazz/../../voicing`"], "{errors:?}");
    // only package files were fetched, the manifest included
    let jazz_file = project.module_path("@jazz/ii-v").unwrap();
    let jazz_dir = jazz_file.parent().unwrap();
    assert!(jazz_dir.join("typed-music.toml").is_file() && !jazz_dir.join("README.md").exists());
    assert_eq!(project.module_of(&jazz_dir.join("lib/tones.tm")).as_deref(), Some("@jazz/lib/tones"));

    // a new release is not taken until asked for
    commit(&mono, &[("jazz/ii-v.tm", "export const VOICES: int = 0\n")], "jazz/v0.2.1", false);
    let said = say(&fetch(&song, &mut remote, &cache).unwrap());
    assert_eq!(said, "the packages are up to date");
    let said = say(&update(&song, &["jazz".to_string()], &mut remote, &cache).unwrap());
    assert!(said.contains("jazz: 0.2.0 -> 0.2.1"), "{said}");
    let project = Project::open_with(&song, Some(cache.clone()));
    assert_eq!(std::fs::read_to_string(project.module_path("@jazz/ii-v").unwrap()).unwrap(), "export const VOICES: int = 0\n");

    // a tag moved under the lock is refused
    git(&mono, &["tag", "-f", "jazz/v0.2.1", "HEAD~1"]);
    let error = fetch(&song, &mut remote, &workspace.path().join("fresh-cache")).unwrap_err();
    assert_eq!(error.key, "package.tag_moved");
}

#[test]
fn std_can_be_pinned_to_a_version_from_git() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("no git: skipped");
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let cache = workspace.path().join("cache");

    // a TypedMusic repository with an older std, whose chord file says so
    let repository = workspace.path().join("TypedMusic");
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "-q", "-b", "main"]);
    let std_dir = "src/typed-music-semantics/std";
    let chord = format!("// the pinned std\n{}", include_str!("../../typed-music-semantics/std/chord.tm"));
    commit(
        &repository,
        &[
            (&format!("{std_dir}/typed-music.toml"), include_str!("../../typed-music-semantics/std/typed-music.toml")),
            (&format!("{std_dir}/chord.tm"), &chord),
            (&format!("{std_dir}/interval.tm"), include_str!("../../typed-music-semantics/std/interval.tm")),
            (&format!("{std_dir}/theory.tm"), include_str!("../../typed-music-semantics/std/theory.tm")),
        ],
        "std-v0.0.9",
        false,
    );

    let song = workspace.path().join("song");
    std::fs::create_dir_all(&song).unwrap();
    std::fs::write(
        song.join("typed-music.toml"),
        format!("[dependencies]\nstd = {{ version = \"=0.0.9\", git = \"{}\" }}\n", repository.display()),
    )
    .unwrap();
    std::fs::write(song.join("main.tm"), "const chords A = chords in C major { | Dm7 G7 | C | }\n").unwrap();
    let mut remote = Git { cache: cache.clone() };
    let said = say(&fetch(&song, &mut remote, &cache).unwrap());
    assert!(said.contains("fetched std 0.0.9"), "{said}");

    let project = Project::open_with(&song, Some(cache.clone()));
    assert!(project.problems.is_empty(), "{}", say(&project.problems));
    let program = Program::load("main", &mut project.loader());
    let analysis = analyze(&program);
    assert!(analysis.errors.is_empty(), "{:?}", analysis.errors);
    let chord = program.unit(program.file_of("std/chord").unwrap());
    assert!(chord.is_std && chord.ast.source().starts_with("// the pinned std"));
    assert!(chord.display_name.ends_with("chord.tm") && chord.display_name.contains("std-0.0.9"), "{}", chord.display_name);
    // the prelude is always the compiled-in one
    assert_eq!(program.unit(program.file_of("std/core").unwrap()).display_name, "<std/core>");
}
