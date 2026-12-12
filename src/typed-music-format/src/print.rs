//! Lines, indentation and the spaces between tokens.

use std::ops::Range;

use typed_music_parser::lexer::{Lexer, TokenKind};

use crate::FormatOptions;
use crate::roles::Roles;

/// A token, comments included, whitespace and line feeds not.
#[derive(Debug, Clone)]
pub struct Tok<'s> {
    pub kind: TokenKind,
    pub text: &'s str,
    pub span: Range<usize>,
}

impl Tok<'_> {
    /// What is written for it: a line comment loses its trailing blanks.
    fn output(&self) -> &str {
        match self.kind {
            TokenKind::LineComment => self.text.trim_end(),
            _ => self.text,
        }
    }

    fn is_comment(&self) -> bool {
        self.kind.is_comment()
    }
}

/// Every token, line feeds included (as [`TokenKind::LineFeed`]).
pub fn tokens(source: &str) -> Vec<Tok<'_>> {
    Lexer::new(source)
        .enable_comment_token()
        .map(|token| Tok {
            kind: token.kind,
            text: token.text,
            span: token.span,
        })
        .collect()
}

fn is_opener(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::ParenthesisLeft | TokenKind::BracketLeft | TokenKind::BraceLeft
    )
}

/// The keywords that start the head of a block: what follows the head is its body.
fn is_block_keyword(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::If | TokenKind::While | TokenKind::For | TokenKind::Match | TokenKind::Function
    )
}

fn is_closer(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::ParenthesisRight | TokenKind::BracketRight | TokenKind::BraceRight
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Space {
    None,
    One,
}

struct Open {
    /// The indentation of the line the bracket is on.
    indent: usize,
    /// It is the body of a music literal: its lines never continue one another.
    music_body: bool,
}

/// A line, laid out but not yet written.
struct Laid {
    indent: usize,
    /// Token indices; empty for a blank line.
    tokens: Vec<usize>,
    /// A music row: the line is in a music body and starts with a bar line. The region.
    row: Option<usize>,
}

pub struct Printer<'t, 's> {
    tokens: &'t [Tok<'s>],
    roles: &'t Roles,
    options: &'t FormatOptions,
}

impl<'t, 's> Printer<'t, 's> {
    pub fn new(tokens: &'t [Tok<'s>], roles: &'t Roles, options: &'t FormatOptions) -> Self {
        Printer {
            tokens,
            roles,
            options,
        }
    }

    pub fn print(&self, source: &str) -> String {
        let newline = if source.contains("\r\n") { "\r\n" } else { "\n" };
        let lines = self.lay_out();
        let rendered = self.render(&lines);

        let mut out = String::with_capacity(source.len() + source.len() / 8);
        let mut blank_pending = false;
        let mut previous: Option<&Laid> = None;
        for (line, text) in lines.iter().zip(&rendered) {
            if line.tokens.is_empty() {
                blank_pending = previous.is_some();
                continue;
            }
            if blank_pending {
                let after_opener = previous
                    .and_then(|line| line.tokens.last())
                    .is_some_and(|&last| is_opener(self.tokens[last].kind));
                let before_closer = is_closer(self.tokens[line.tokens[0]].kind);
                if !after_opener && !before_closer {
                    out.push_str(newline);
                }
                blank_pending = false;
            }
            out.extend(std::iter::repeat_n(' ', line.indent * self.options.indent));
            out.push_str(text);
            out.push_str(newline);
            previous = Some(line);
        }
        out
    }

    /// Splits the tokens into lines and works out each line's indentation.
    fn lay_out(&self) -> Vec<Laid> {
        let mut physical: Vec<Vec<usize>> = vec![Vec::new()];
        for (index, token) in self.tokens.iter().enumerate() {
            if token.kind == TokenKind::LineFeed {
                physical.push(Vec::new());
            } else {
                physical.last_mut().unwrap().push(index);
            }
        }

        let mut stack: Vec<Open> = Vec::new();
        let mut last_code: Option<usize> = None;
        // the indentation of the line a statement starts on, and whether that line opens
        // the head of a block (`if`, `while`, ...), for a head that goes on over lines
        let mut statement_indent = 0;
        let mut block_head = false;
        let mut lines = Vec::with_capacity(physical.len());
        for tokens in physical {
            let Some(&first) = tokens.first() else {
                lines.push(Laid {
                    indent: 0,
                    tokens,
                    row: None,
                });
                continue;
            };
            let first_token = &self.tokens[first];
            let mut continues = false;
            let indent = if is_closer(first_token.kind) && !stack.is_empty() {
                stack.last().unwrap().indent
            } else {
                let base = stack.last().map(|open| open.indent + 1).unwrap_or(0);
                let in_music_body = stack.last().is_some_and(|open| open.music_body);
                continues = !in_music_body
                    && last_code.is_some_and(|last| self.continues_line(&self.tokens[last]));
                base + continues as usize
            };
            if !continues {
                statement_indent = indent;
                block_head = tokens.iter().any(|&index| is_block_keyword(self.tokens[index].kind));
            }
            let last_on_line = tokens.iter().rev().find(|&&index| !self.tokens[index].is_comment()).copied();

            let row = match self.roles.region(first_token) {
                Some(region) if self.roles.bars.contains(&first_token.span.start) => Some(region),
                _ => None,
            };

            for &index in &tokens {
                let token = &self.tokens[index];
                if is_opener(token.kind) {
                    let music_body = self.roles.music.iter().any(|region| region.body_open == Some(token.span.start));
                    // the body of a block whose head went on over lines belongs to the
                    // statement, not to the head's last line:
                    //     if a &&
                    //         b {
                    //         body
                    //     }
                    let body_of_head =
                        continues && block_head && token.kind == TokenKind::BraceLeft && last_on_line == Some(index);
                    let indent = if body_of_head { statement_indent } else { indent };
                    stack.push(Open { indent, music_body });
                } else if is_closer(token.kind) {
                    stack.pop();
                }
            }
            if let Some(&last) = tokens.iter().rev().find(|&&index| !self.tokens[index].is_comment()) {
                last_code = Some(last);
            }
            lines.push(Laid { indent, tokens, row });
        }
        lines
    }

    /// Whether a line ending in `token` goes on on the next one.
    fn continues_line(&self, token: &Tok) -> bool {
        let start = token.span.start;
        match token.kind {
            TokenKind::LessThan | TokenKind::GreaterThan => {
                !self.roles.generic_open.contains(&start) && !self.roles.generic_close.contains(&start)
            }
            TokenKind::VerticalLine | TokenKind::DoubleVerticalLine => {
                !self.roles.lambda_open.contains(&start)
                    && !self.roles.lambda_close.contains(&start)
                    && !self.roles.bars.contains(&start)
            }
            TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Asterisk
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::DoubleEqual
            | TokenKind::ExclamationEqual
            | TokenKind::LessThanEqual
            | TokenKind::DoubleAmpersand
            | TokenKind::Equal
            | TokenKind::PlusEqual
            | TokenKind::MinusEqual
            | TokenKind::AsteriskEqual
            | TokenKind::SlashEqual
            | TokenKind::Arrow
            | TokenKind::FatArrow
            | TokenKind::Colon
            | TokenKind::Dot
            | TokenKind::DotDot => self.roles.region(token).is_none(),
            _ => false,
        }
    }

    /// Each line's text, without its indentation.
    fn render(&self, lines: &[Laid]) -> Vec<String> {
        let mut rendered: Vec<String> = lines.iter().map(|line| self.join(&line.tokens)).collect();

        // rows of bars, aligned group by group
        let mut index = 0;
        while index < lines.len() {
            let Some(region) = lines[index].row else {
                index += 1;
                continue;
            };
            let start = index;
            while index < lines.len()
                && lines[index].row == Some(region)
                && lines[index].indent == lines[start].indent
            {
                index += 1;
            }
            let rows: Vec<Row> = lines[start..index].iter().map(|line| self.row(&line.tokens)).collect();
            let aligned = self.align(&rows, lines[start].indent);
            for (offset, text) in aligned.into_iter().enumerate() {
                rendered[start + offset] = text;
            }
        }
        rendered
    }

    /// Tokens joined with the spaces between them.
    fn join(&self, tokens: &[usize]) -> String {
        let mut text = String::new();
        let mut previous: Option<&Tok> = None;
        for &index in tokens {
            let token = &self.tokens[index];
            if let Some(previous) = previous
                && self.space(previous, token) == Space::One
            {
                text.push(' ');
            }
            text.push_str(token.output());
            previous = Some(token);
        }
        text
    }

    /// A music row split at its bar lines.
    fn row(&self, tokens: &[usize]) -> Row {
        let mut row = Row::default();
        let mut cell: Vec<usize> = Vec::new();
        for &index in tokens {
            let token = &self.tokens[index];
            if self.roles.bars.contains(&token.span.start) {
                if !row.bars.is_empty() {
                    row.cells.push(self.join(&cell));
                }
                cell.clear();
                row.bars.push(token.output().to_string());
            } else {
                cell.push(index);
            }
        }
        if !cell.is_empty() {
            row.tail = Some(self.join(&cell));
        }
        row
    }

    fn align(&self, rows: &[Row], indent: usize) -> Vec<String> {
        let mut widths: Vec<usize> = Vec::new();
        if self.options.align_bars && rows.len() > 1 {
            for row in rows {
                for (column, cell) in row.cells.iter().enumerate() {
                    let width = cell.chars().count();
                    match widths.get_mut(column) {
                        Some(max) => *max = (*max).max(width),
                        None => widths.push(width),
                    }
                }
            }
        }
        let aligned: Vec<String> = rows.iter().map(|row| row.write(&widths)).collect();
        let too_wide = aligned
            .iter()
            .any(|text| indent * self.options.indent + text.chars().count() > self.options.max_width);
        if widths.is_empty() || !too_wide {
            return aligned;
        }
        rows.iter().map(|row| row.write(&[])).collect()
    }

    /// The spaces between two tokens on one line.
    fn space(&self, previous: &Tok, next: &Tok) -> Space {
        if previous.is_comment() || next.is_comment() {
            return Space::One;
        }
        let adjacent = previous.span.end == next.span.start;
        let region = self.roles.region(next);
        let space = if let Some(index) = region
            && region == self.roles.region(previous)
        {
            self.music_space(index, previous, next, adjacent)
        } else {
            self.code_space(previous, next, adjacent)
        };
        // Two tokens that were apart must not run together into a different token:
        // `| |` is not `||`, `key "x"` is not `key"x"`.
        if space == Space::None && !adjacent && !lexes_apart(previous, next) {
            return Space::One;
        }
        space
    }

    fn music_space(&self, region: usize, previous: &Tok, next: &Tok, adjacent: bool) -> Space {
        let region = &self.roles.music[region];
        let is = |token: &Tok, at: Option<usize>| at == Some(token.span.start);
        if is(next, region.body_open) {
            return Space::One;
        }
        if is(previous, region.body_open) {
            return if is(next, region.body_close) { Space::None } else { Space::One };
        }
        if is(next, region.body_close)
            || self.roles.bars.contains(&previous.span.start)
            || self.roles.bars.contains(&next.span.start)
        {
            return Space::One;
        }
        let in_header = region.body_open.is_none_or(|open| next.span.start < open);
        if in_header {
            if next.kind == TokenKind::Comma {
                return Space::None;
            }
            if previous.kind == TokenKind::Comma {
                return Space::One;
            }
        }
        if adjacent { Space::None } else { Space::One }
    }

    fn code_space(&self, previous: &Tok, next: &Tok, adjacent: bool) -> Space {
        use TokenKind as K;
        let (p, n) = (previous.kind, next.kind);
        let roles = self.roles;
        let at = |set: &std::collections::HashSet<usize>, token: &Tok| set.contains(&token.span.start);

        // `>` `=` written together is `>=`
        if p == K::GreaterThan && n == K::Equal && adjacent && !at(&roles.generic_close, previous) {
            return Space::None;
        }
        if matches!(n, K::Comma | K::Semicolon | K::ParenthesisRight | K::BracketRight) {
            return Space::None;
        }
        if matches!(p, K::ParenthesisLeft | K::BracketLeft) {
            return Space::None;
        }
        if matches!(p, K::Dot | K::DoubleColon | K::DotDot) || matches!(n, K::Dot | K::DoubleColon | K::DotDot) {
            return Space::None;
        }
        if n == K::Colon || n == K::QuestionMark {
            return Space::None;
        }
        if at(&roles.unary, previous) {
            return Space::None;
        }
        if at(&roles.generic_open, next) || at(&roles.generic_open, previous) || at(&roles.generic_close, next) {
            return Space::None;
        }
        if at(&roles.generic_close, previous) {
            return if matches!(n, K::ParenthesisLeft | K::GreaterThan | K::QuestionMark) {
                Space::None
            } else {
                Space::One
            };
        }
        if at(&roles.lambda_open, previous) && p == K::VerticalLine {
            return Space::None;
        }
        if at(&roles.lambda_close, next) {
            return Space::None;
        }
        let callable = |kind: TokenKind| {
            kind == K::Identifier
                || kind.is_contextual_keyword()
                || matches!(
                    kind,
                    K::ParenthesisRight | K::BracketRight | K::This | K::ThisType | K::StringLiteral
                )
        };
        if n == K::ParenthesisLeft {
            return if callable(p) || p == K::Function { Space::None } else { Space::One };
        }
        if n == K::BracketLeft {
            return if callable(p) { Space::None } else { Space::One };
        }
        if p == K::BraceLeft && n == K::BraceRight {
            return Space::None;
        }
        Space::One
    }
}

/// Whether two tokens written together still lex as the same two tokens.
fn lexes_apart(previous: &Tok, next: &Tok) -> bool {
    let joined = format!("{}{}", previous.text, next.text);
    let tokens = tokens(&joined);
    tokens.len() == 2 && tokens[0].kind == previous.kind && tokens[1].kind == next.kind
}

#[derive(Debug, Default)]
struct Row {
    bars: Vec<String>,
    /// The cells between bars, each closed by the bar after it.
    cells: Vec<String>,
    /// What follows the last bar: an unclosed bar, a comment, a `}`.
    tail: Option<String>,
}

impl Row {
    fn write(&self, widths: &[usize]) -> String {
        let mut text = self.bars[0].clone();
        for (column, cell) in self.cells.iter().enumerate() {
            text.push(' ');
            text.push_str(cell);
            let width = widths.get(column).copied().unwrap_or(0);
            let used = cell.chars().count();
            if !cell.is_empty() || width > 0 {
                text.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
                text.push(' ');
            }
            text.push_str(&self.bars[column + 1]);
        }
        if let Some(tail) = &self.tail {
            text.push(' ');
            text.push_str(tail);
        }
        text
    }
}
