//! Doc comments in more than one language.
//!
//! A `///` comment may be split into sections by marker lines: `---ja` starts the
//! Japanese text, `---en` the English. What comes before the first marker is English, so
//! an English comment becomes bilingual by adding a `---ja` section at its end:
//!
//! ```text
//! /// Royal road
//! ///
//! /// The standard J-pop chorus: from IV, landing on vi.
//! /// ---ja
//! /// 王道進行
//! ///
//! /// J-POP のサビの定番。IV から入って vi に着地する。
//! ```
//!
//! The reader gets the section for their language, else the English one, else the
//! first. A section's first paragraph is its summary: the name a completion list shows.
//! Markers never reach the reader. A line of only `---` is no marker (Markdown's rule),
//! and neither is `---` followed by anything but a language code.

use std::ops::Range;

use typed_music_diagnostics::language_matches;

use crate::error::{SemanticError, SemanticErrorKind};
use crate::program::Program;
use crate::symbol::FileId;

/// One language's part of a doc comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSection {
    /// `None` for the text before the first marker, which is English.
    pub language: Option<String>,
    pub text: String,
}

impl DocSection {
    /// The language code the section is in.
    pub fn code(&self) -> &str {
        self.language.as_deref().unwrap_or("en")
    }
}

/// The language code of a marker line (`---ja`, `--- pt-BR`), if the line is one.
pub fn marker(line: &str) -> Option<&str> {
    let code = line.trim().strip_prefix("---")?.trim_start();
    let mut parts = code.split(['-', '_']);
    let primary = parts.next()?;
    let primary_ok = (2..=3).contains(&primary.len()) && primary.chars().all(|c| c.is_ascii_alphabetic());
    let rest_ok = parts.all(|part| (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()));
    (primary_ok && rest_ok).then_some(code)
}

/// The sections of a doc comment's text (its lines without `///`). Sections that hold
/// nothing are left out.
pub fn sections(doc: &str) -> Vec<DocSection> {
    let mut sections: Vec<DocSection> = Vec::new();
    let mut current = DocSection {
        language: None,
        text: String::new(),
    };
    for line in doc.lines() {
        if let Some(code) = marker(line) {
            sections.push(current);
            current = DocSection {
                language: Some(code.to_string()),
                text: String::new(),
            };
            continue;
        }
        if !current.text.is_empty() {
            current.text.push('\n');
        }
        current.text.push_str(line);
    }
    sections.push(current);
    for section in &mut sections {
        section.text = section.text.trim_matches('\n').to_string();
    }
    sections.retain(|section| !section.text.trim().is_empty());
    sections
}

/// The doc comment for a reader of `language`: their section, else English, else the
/// first. A comment with no markers is returned as it is.
pub fn localize(doc: &str, language: &str) -> String {
    let sections = sections(doc);
    let pick = sections
        .iter()
        .find(|section| language_matches(language, section.code()))
        .or_else(|| sections.iter().find(|section| section.code() == "en"))
        .or_else(|| sections.first());
    pick.map(|section| section.text.clone()).unwrap_or_default()
}

/// The first paragraph: what a list of names shows for an entry.
pub fn summary(doc: &str) -> &str {
    let doc = doc.trim_start_matches('\n');
    let end = doc.find("\n\n").unwrap_or(doc.len());
    doc[..end].trim()
}

/// The rest after the summary.
pub fn details(doc: &str) -> &str {
    let doc = doc.trim_start_matches('\n');
    match doc.find("\n\n") {
        Some(end) => doc[end..].trim(),
        None => "",
    }
}

/// Whether a language code names a language: its first part is an ISO 639-1 code.
pub fn is_known_language(code: &str) -> bool {
    let primary = code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    ISO_639_1.split_whitespace().any(|known| known == primary)
}

const ISO_639_1: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co \
cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi \
ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk kl km kn ko kr ks ku kv kw \
ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc \
oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr ss st su sv \
sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu";

/// Warnings for the markers of every doc comment in the program's own files: a code that
/// names no language (`---jp`), and a language given twice in one comment.
pub(crate) fn lint(program: &Program) -> Vec<SemanticError> {
    let mut errors = Vec::new();
    for file in program.files() {
        let unit = program.unit(file);
        if unit.is_std {
            continue;
        }
        let source = unit.ast.source();
        // runs of `///` lines, each line on the one after the last
        let mut group: Vec<(String, Range<usize>)> = Vec::new();
        let mut last_end: Option<usize> = None;
        for comment in unit.ast.comments() {
            if !comment.text.starts_with("///") {
                continue;
            }
            let adjacent = last_end.is_some_and(|end| {
                let between = &source[end..comment.span.start];
                between.trim().is_empty() && between.matches('\n').count() == 1
            });
            if !adjacent {
                lint_group(file, &group, &mut errors);
                group.clear();
            }
            let text = comment.text[3..].to_string();
            group.push((text, comment.span.clone()));
            last_end = Some(comment.span.end);
        }
        lint_group(file, &group, &mut errors);
    }
    errors
}

fn lint_group(file: FileId, group: &[(String, Range<usize>)], errors: &mut Vec<SemanticError>) {
    let has_english_text = group
        .iter()
        .take_while(|(line, _)| marker(line).is_none())
        .any(|(line, _)| !line.trim().is_empty());
    let mut seen: Vec<String> = Vec::new();
    if has_english_text {
        seen.push("en".to_string());
    }
    for (line, span) in group {
        let Some(code) = marker(line) else { continue };
        let normalized = code.replace('_', "-").to_ascii_lowercase();
        if !is_known_language(code) {
            errors.push(SemanticError::new(
                SemanticErrorKind::UnknownDocLanguage {
                    language: code.to_string(),
                },
                file,
                span.clone(),
            ));
        } else if seen.contains(&normalized) {
            errors.push(SemanticError::new(
                SemanticErrorKind::DuplicateDocLanguage {
                    language: code.to_string(),
                },
                file,
                span.clone(),
            ));
        }
        seen.push(normalized);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "Royal road\n\nThe standard J-pop chorus.\n---ja\n王道進行\n\nJ-POP のサビの定番。";

    #[test]
    fn picks_the_reader_s_language() {
        assert_eq!(localize(DOC, "ja"), "王道進行\n\nJ-POP のサビの定番。");
        assert_eq!(localize(DOC, "ja-JP"), "王道進行\n\nJ-POP のサビの定番。");
        assert_eq!(localize(DOC, "en"), "Royal road\n\nThe standard J-pop chorus.");
        assert_eq!(localize(DOC, "de"), "Royal road\n\nThe standard J-pop chorus.");
        assert_eq!(localize("only\nEnglish", "ja"), "only\nEnglish");
        // no English: the first
        assert_eq!(localize("---ja\nにほんご\n---fr\nfrançais", "de"), "にほんご");
        assert_eq!(summary(&localize(DOC, "ja")), "王道進行");
        assert_eq!(details(&localize(DOC, "ja")), "J-POP のサビの定番。");
    }

    #[test]
    fn markers_are_language_codes_only() {
        assert_eq!(marker("---ja"), Some("ja"));
        assert_eq!(marker(" --- pt-BR"), Some("pt-BR"));
        assert_eq!(marker("---"), None);
        assert_eq!(marker("--- and then"), None);
        assert_eq!(marker("---x"), None);
        assert!(is_known_language("zh-Hans"));
        assert!(!is_known_language("jp"));
    }
}
