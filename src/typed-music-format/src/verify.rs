//! The check every result passes: parsed again, it is the same program.

use typed_music_parser::TypedMusicAST;
use typed_music_parser::lexer::TokenKind;

use crate::FormatError;
use crate::print::tokens;

pub fn same_program(before: &TypedMusicAST, after: &str) -> Result<(), FormatError> {
    let parsed = TypedMusicAST::parse(after);

    let significant = |source: &str| -> Vec<(TokenKind, String)> {
        tokens(source)
            .into_iter()
            .filter(|token| token.kind != TokenKind::LineFeed)
            .map(|token| {
                let text = match token.kind {
                    TokenKind::LineComment => token.text.trim_end(),
                    _ => token.text,
                };
                (token.kind, text.to_string())
            })
            .collect()
    };
    let (old, new) = (significant(before.source()), significant(after));
    if old != new {
        let at = old.iter().zip(&new).position(|(a, b)| a != b).unwrap_or(old.len().min(new.len()));
        return Err(FormatError::Unstable(format!(
            "the tokens differ from token {at}: {:?} became {:?}",
            old.get(at),
            new.get(at)
        )));
    }

    let kinds = |ast: &TypedMusicAST| ast.errors().iter().map(|error| error.kind).collect::<Vec<_>>();
    if kinds(before) != kinds(&parsed) {
        return Err(FormatError::Unstable("the syntax errors differ".to_string()));
    }

    let (old, new) = (shape(before), shape(&parsed));
    if old != new {
        let at = old.bytes().zip(new.bytes()).position(|(a, b)| a != b).unwrap_or(0);
        let context = |text: &str| text.get(at.saturating_sub(80)..(at + 80).min(text.len())).unwrap_or("").to_string();
        return Err(FormatError::Unstable(format!(
            "the syntax tree differs: `{}` became `{}`",
            context(&old),
            context(&new)
        )));
    }
    Ok(())
}

/// The tree without its positions: every `start..end` in its debug form is dropped.
fn shape(ast: &TypedMusicAST) -> String {
    let text = format!("{:?}", ast.ast());
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() && (index == 0 || !bytes[index - 1].is_ascii_alphanumeric()) {
            let mut end = index;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if text[end..].starts_with("..") {
                let mut after = end + 2;
                let digits = after;
                while after < bytes.len() && bytes[after].is_ascii_digit() {
                    after += 1;
                }
                if after > digits {
                    out.push('_');
                    index = after;
                    continue;
                }
            }
            out.push_str(&text[index..end]);
            index = end;
            continue;
        }
        let character = text[index..].chars().next().unwrap();
        out.push(character);
        index += character.len_utf8();
    }
    out
}
