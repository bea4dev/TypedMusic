//! `typed-music`: check, run and export TypedMusic programs.
//!
//! ```text
//! typed-music check  song.tm [--format json] [--lang ja]
//! typed-music run    song.tm [--no-audio] [--format json]
//! typed-music export song.tm -o song.mid|song.wav [--rate 48000]
//! typed-music fmt    [--check] [song.tm ...]
//! typed-music lsp
//! typed-music init   [--agents] [dir]
//! typed-music add    <git-url> [--name jazz] [--version 1.2] [--path dir]
//! typed-music fetch
//! typed-music update [name ...]
//! ```
//!
//! `fmt` rewrites the files in place (with `--check`, only says which are not formatted;
//! with no file, formats standard input to standard output). `lsp` is the language server,
//! talking LSP over standard input and output.
//!
//! The root modules are found from is the project's: the nearest directory above the file
//! with a `typed-music.toml`, else the file's own directory (`import ... from "lib/x"` is
//! `lib/x.tm` there). SoundFont paths are relative to it too. `init`, `add`, `fetch` and
//! `update` work on the project of the current directory: see `typed-music-package`. Diagnostics go to
//! standard error, what the program prints to standard output. `--format json` prints
//! the whole report as one JSON object instead, for editors and AIs.
//!
//! Exit status: 0 when nothing is an error, 1 when something is, 2 for a bad command
//! line or a file that cannot be read or written.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use typed_music_diagnostics::{Catalog, Message, language_from_locale};
use typed_music_eval::{Host, Score};
use typed_music_package::Project;
use typed_music_render::{FileFonts, RenderOptions, Renderer};
use typed_music_session::{Report, Session};

const USAGE: &str = "\
usage: typed-music <command> <file.tm> [options]

commands:
  check    check a program: syntax, types, constants and theories
  run      run its `main` and play what it plays
  export   run its `main` and write what it plays to a .mid or .wav file
  fmt      format files in place (`--check`: only report); no file: stdin to stdout
  lsp      run the language server on standard input and output

project commands (in the directory of typed-music.toml, or below it):
  init     write a typed-music.toml here (pinning this toolchain and its std), with an
           AGENTS.md and a CLAUDE.md for AI agents; `init --agents`: write AGENTS.md again
  add      add a package from a git repository: add <url> [--name n] [--version v] [--path dir]
  fetch    fetch the packages typed-music.toml asks for, and write typed-music.lock
  update   move packages (all, or those named) to their newest compatible versions

options:
  --format text|json    how to report (default: text)
  --lang <language>     the language of messages: en, ja (default: from LANG)
  --no-audio            run: do not play, only report
  -o, --output <path>   export: the file to write
  --rate <hertz>        the sample rate for playing and .wav files (default: 48000)
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Check,
    Run,
    Export,
}

#[derive(Debug)]
struct Options {
    action: Action,
    file: PathBuf,
    json: bool,
    language: String,
    audio: bool,
    output: Option<PathBuf>,
    rate: u32,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("fmt") => return format_files(&args[1..]),
        Some("lsp") => return typed_music_lsp::serve_stdio(),
        Some(command @ ("init" | "add" | "fetch" | "update")) => return project_command(command, &args[1..]),
        _ => {}
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(problem) => {
            if !problem.is_empty() {
                eprintln!("typed-music: {problem}\n");
            }
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let catalog = Catalog::for_language(&options.language);
    let say = |message: Message| catalog.render(&message);

    if let Err(error) = std::fs::metadata(&options.file) {
        eprintln!(
            "{}",
            say(Message::key("cli.cannot_read")
                .arg("path", options.file.display())
                .arg("error", error))
        );
        return ExitCode::from(2);
    }
    let file = std::path::absolute(&options.file).unwrap_or_else(|_| options.file.clone());
    let project = Project::of_file(&file);
    for problem in &project.problems {
        eprintln!("typed-music: {}", say(problem.clone()));
    }
    let root = project.root.clone();
    let module = project.module_of(&file).unwrap_or_default();

    let report = evaluate(&options, &project, &module);

    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("a report is plain data")
        );
    } else if !report.rendered.is_empty() {
        eprint!("{}", report.rendered);
    }
    if report.has_errors() {
        return ExitCode::from(1);
    }

    match options.action {
        Action::Check => ExitCode::SUCCESS,
        Action::Run => {
            if options.audio {
                for score in &report.scores {
                    if let Err(code) = play(score, &root, options.rate, &say, options.json) {
                        return code;
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Action::Export => export(&report, &options, &root, &say),
    }
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut args = args.iter();
    let action = match args.next().map(String::as_str) {
        Some("check") => Action::Check,
        Some("run") => Action::Run,
        Some("export") => Action::Export,
        Some("-h" | "--help" | "help") | None => return Err(String::new()),
        Some(other) => return Err(format!("unknown command `{other}`")),
    };
    let mut file = None;
    let mut json = false;
    let mut language = None;
    let mut audio = true;
    let mut output = None;
    let mut rate = 48_000;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().cloned().ok_or_else(|| format!("`{name}` needs a value"));
        match arg.as_str() {
            "--format" => match value("--format")?.as_str() {
                "json" => json = true,
                "text" => json = false,
                other => return Err(format!("unknown format `{other}`")),
            },
            "--lang" => language = Some(value("--lang")?),
            "--no-audio" => audio = false,
            "-o" | "--output" => output = Some(PathBuf::from(value("--output")?)),
            "--rate" => {
                rate = value("--rate")?
                    .parse()
                    .ok()
                    .filter(|rate| (8_000..=192_000).contains(rate))
                    .ok_or("`--rate` is a sample rate from 8000 to 192000")?;
            }
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            other => {
                if file.replace(PathBuf::from(other)).is_some() {
                    return Err("give one file".to_string());
                }
            }
        }
    }
    let file = file.ok_or("which file?")?;
    if action == Action::Export && output.is_none() {
        return Err("`export` needs `-o <file.mid|file.wav>`".to_string());
    }
    let language = language.unwrap_or_else(system_language);
    Ok(Options {
        action,
        file,
        json,
        language,
        audio,
        output,
        rate,
    })
}

/// The language of messages, from the locale.
fn system_language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|locale| language_from_locale(&locale))
        .unwrap_or("en")
        .to_string()
}

/// `typed-music fmt [--check] [file ...]`
fn format_files(args: &[String]) -> ExitCode {
    let catalog = Catalog::for_language(&system_language());
    let say = |message: Message| catalog.render(&message);
    let check = args.iter().any(|arg| arg == "--check");
    let files: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--check").collect();
    if let Some(unknown) = files.iter().find(|arg| arg.starts_with('-') && arg.as_str() != "-") {
        eprintln!("typed-music: unknown option `{unknown}`\n");
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }

    if files.is_empty() || files == ["-"] {
        let mut source = String::new();
        if let Err(error) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut source) {
            eprintln!("{}", say(Message::key("cli.cannot_read").arg("path", "-").arg("error", error)));
            return ExitCode::from(2);
        }
        return match typed_music_format::format(&source) {
            Ok(formatted) if check => ExitCode::from(u8::from(formatted != source)),
            Ok(formatted) => {
                print!("{formatted}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", say(Message::key("cli.cannot_format").arg("path", "-").arg("error", error)));
                ExitCode::from(1)
            }
        };
    }

    let mut status = ExitCode::SUCCESS;
    for file in files {
        let source = match std::fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("{}", say(Message::key("cli.cannot_read").arg("path", file).arg("error", error)));
                status = ExitCode::from(2);
                continue;
            }
        };
        let formatted = match typed_music_format::format(&source) {
            Ok(formatted) => formatted,
            Err(error) => {
                eprintln!("{}", say(Message::key("cli.cannot_format").arg("path", file).arg("error", error)));
                status = ExitCode::from(1);
                continue;
            }
        };
        if formatted == source {
            continue;
        }
        if check {
            eprintln!("{}", say(Message::key("cli.not_formatted").arg("path", file)));
            status = ExitCode::from(1);
        } else if let Err(error) = std::fs::write(file, formatted) {
            eprintln!("{}", say(Message::key("cli.cannot_write").arg("path", file).arg("error", error)));
            status = ExitCode::from(2);
        } else {
            eprintln!("{}", say(Message::key("cli.formatted_file").arg("path", file)));
        }
    }
    status
}

/// `typed-music init|add|fetch|update ...`
fn project_command(command: &str, args: &[String]) -> ExitCode {
    use typed_music_package::commands;

    let catalog = Catalog::for_language(&system_language());
    let say = |message: &Message| catalog.render(message);
    let usage = |problem: &str| {
        eprintln!("typed-music: {problem}\n");
        eprint!("{USAGE}");
        ExitCode::from(2)
    };
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cache = || typed_music_package::cache_root().ok_or_else(|| Message::key("package.no_cache"));

    let outcome = match command {
        "init" => {
            let agents = args.iter().any(|arg| arg == "--agents");
            let rest: Vec<&String> = args.iter().filter(|arg| *arg != "--agents").collect();
            let dir = match rest.as_slice() {
                [] => here.clone(),
                [dir] if !dir.starts_with('-') => PathBuf::from(dir),
                [option] => return usage(&format!("unknown option `{option}`")),
                _ => return usage("`init` takes at most a directory"),
            };
            // without a cache the guide points at the repository instead of a local copy
            let cache = typed_music_package::cache_root();
            if agents {
                typed_music_package::agents::write_agent_files(&Project::root_of(&dir), cache.as_deref(), true)
            } else {
                commands::init(&dir, cache.as_deref())
            }
        }
        "fetch" if !args.is_empty() => return usage("`fetch` takes no arguments"),
        "add" => {
            let mut url = None;
            let mut name = None;
            let mut version = None;
            let mut path = None;
            let mut args = args.iter();
            while let Some(arg) = args.next() {
                let slot = match arg.as_str() {
                    "--name" => &mut name,
                    "--version" => &mut version,
                    "--path" => &mut path,
                    other if other.starts_with('-') => return usage(&format!("unknown option `{other}`")),
                    other => {
                        if url.replace(other.to_string()).is_some() {
                            return usage("give one repository URL");
                        }
                        continue;
                    }
                };
                match args.next() {
                    Some(value) => *slot = Some(value.clone()),
                    None => return usage(&format!("`{arg}` needs a value")),
                }
            }
            let Some(url) = url else { return usage("which repository? `add <git-url>`") };
            let root = Project::root_of(&here);
            cache().and_then(|cache| {
                let mut git = typed_music_package::Git { cache: cache.clone() };
                commands::add(&root, &url, name.as_deref(), path.as_deref(), version.as_deref(), &mut git, &cache)
            })
        }
        _ => {
            if let Some(option) = args.iter().find(|arg| arg.starts_with('-')) {
                return usage(&format!("unknown option `{option}`"));
            }
            let root = Project::root_of(&here);
            cache().and_then(|cache| {
                let mut git = typed_music_package::Git { cache: cache.clone() };
                if command == "fetch" {
                    commands::fetch(&root, &mut git, &cache)
                } else {
                    commands::update(&root, args, &mut git, &cache)
                }
            })
        }
    };
    match outcome {
        Ok(lines) => {
            for line in &lines {
                eprintln!("{}", say(line));
            }
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("typed-music: {}", say(&problem));
            ExitCode::from(1)
        }
    }
}

/// What the program prints, as it prints it.
struct Terminal {
    echo: bool,
}

impl Host for Terminal {
    fn play(&mut self, _: Score) {}

    fn print(&mut self, text: &str) {
        if self.echo {
            println!("{text}");
        }
    }
}

fn evaluate(options: &Options, project: &Project, module: &str) -> Report {
    typed_music_eval::with_stack(|| {
        let mut session = Session::new(Box::new(project.loader()));
        session.language = options.language.clone();
        match options.action {
            Action::Check => session.check(module, None),
            Action::Run | Action::Export => {
                let mut terminal = Terminal { echo: !options.json };
                session.run(module, &mut terminal, None)
            }
        }
    })
}

fn renderer(score: &Score, root: &Path, rate: u32, say: &dyn Fn(Message) -> String) -> Result<Renderer, ExitCode> {
    let options = RenderOptions {
        sample_rate: rate,
        ..RenderOptions::default()
    };
    Renderer::new(score, options, &mut FileFonts::new(root)).map_err(|error| {
        eprintln!("{}", say(Message::key("cli.render_failed").arg("error", error)));
        ExitCode::from(1)
    })
}

fn play(score: &Score, root: &Path, rate: u32, say: &dyn Fn(Message) -> String, quiet: bool) -> Result<(), ExitCode> {
    let renderer = renderer(score, root, rate, say)?;
    match typed_music_render::player::Player::start(renderer) {
        Ok(player) => {
            if !quiet {
                let seconds = format!("{:.1}", player.duration_seconds());
                eprintln!("{}", say(Message::key("cli.playing").arg("seconds", seconds)));
            }
            player.wait();
            Ok(())
        }
        Err(error) => {
            eprintln!("{}", say(error.message()));
            eprintln!("{}", say(Message::key("cli.no_sound_device")));
            Ok(())
        }
    }
}

fn export(report: &Report, options: &Options, root: &Path, say: &dyn Fn(Message) -> String) -> ExitCode {
    let path = options.output.as_ref().expect("checked when parsing");
    let Some(score) = report.scores.first() else {
        eprintln!("{}", say(Message::key("cli.nothing_played")));
        return ExitCode::from(1);
    };
    if report.scores.len() > 1 {
        eprintln!("{}", say(Message::key("cli.several_songs").arg("count", report.scores.len())));
    }
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    let bytes = match extension.as_deref() {
        Some("mid" | "midi") => typed_music_render::to_midi(score),
        Some("wav") => {
            let mut renderer = match renderer(score, root, options.rate, say) {
                Ok(renderer) => renderer,
                Err(code) => return code,
            };
            typed_music_render::to_wav(&renderer.render_all(), options.rate)
        }
        _ => {
            eprintln!("{}", say(Message::key("cli.unknown_output").arg("path", path.display())));
            return ExitCode::from(2);
        }
    };
    if let Err(error) = std::fs::write(path, bytes) {
        eprintln!(
            "{}",
            say(Message::key("cli.cannot_write")
                .arg("path", path.display())
                .arg("error", error))
        );
        return ExitCode::from(2);
    }
    if !options.json {
        eprintln!("{}", say(Message::key("cli.wrote_file").arg("path", path.display())));
    }
    ExitCode::SUCCESS
}
