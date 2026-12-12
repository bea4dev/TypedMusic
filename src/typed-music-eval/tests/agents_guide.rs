//! The examples of the AGENTS.md that `typed-music init` writes: every ```tm block in it
//! is checked as a program of its own, and must check with no diagnostic at all, so the
//! guide given to AI agents cannot drift from the language.

mod common;

use common::{check, render};

const GUIDE: &str = include_str!("../../typed-music-package/templates/AGENTS.md");

fn examples() -> Vec<String> {
    let mut examples = Vec::new();
    let mut current: Option<String> = None;
    for line in GUIDE.lines() {
        match &mut current {
            None if line.trim() == "```tm" => current = Some(String::new()),
            Some(_) if line.trim() == "```" => examples.push(current.take().expect("in a block")),
            Some(example) => {
                example.push_str(line);
                example.push('\n');
            }
            None => {}
        }
    }
    assert!(current.is_none(), "an unclosed ```tm block");
    examples
}

#[test]
fn the_examples_of_the_guide_check_cleanly() {
    let examples = examples();
    assert!(examples.len() >= 2, "the guide has lost its examples");
    for example in examples {
        let (program, outcome) = check(&example);
        assert!(
            outcome.diagnostics.is_empty(),
            "{example}\n{}",
            render(&program, &outcome.diagnostics)
        );
    }
}
