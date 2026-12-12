//! The TypedMusic lexer.
//!
//! The whole source is tokenized once, up front, without any context: every tokenizer
//! that can start with the byte under the cursor is tried and the longest match wins.
//! The parser then walks the token vector and backtracks by resetting an index.
//!
//! Music notation is *not* tokenized specially. `C#m7(b9)/E` arrives as
//! `C` `#` `m7` `(` `b9` `)` `/` `E`; inside `chords { }` and `phrase { }` the parser
//! joins runs of adjacent tokens back together (see [`Lexer::take_adjacent_run`]) and
//! hands the text to the scanners in [`crate::music`].

use std::ops::Range;

use extension_fn::extension_fn;
use regex::Regex;

use crate::ast::Spanned;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    // ==================== trivia ====================
    /// ' ', '\t', ...
    Whitespace,
    /// "\r\n" | "\n" | "\r"
    ///
    /// Not trivia to the parser: statements end at line feeds.
    LineFeed,
    /// `// comment`
    LineComment,
    /// `/* comment */`
    BlockComment,

    // ==================== literals ====================
    /// e.g. `0`, `1_000`
    IntegerLiteral,
    /// e.g. `1.5`
    RealLiteral,
    /// e.g. `"literal"`
    StringLiteral,
    /// e.g. `key"Cb major"`: an identifier immediately followed by a string.
    TaggedLiteral,

    /// e.g. `name`, `_name`, `CΔ7`
    Identifier,

    // ==================== punctuation ====================
    /// (
    ParenthesisLeft,
    /// )
    ParenthesisRight,
    /// {
    BraceLeft,
    /// }
    BraceRight,
    /// [
    BracketLeft,
    /// ]
    BracketRight,
    /// ;
    Semicolon,
    /// ,
    Comma,
    /// .
    Dot,
    /// ..
    DotDot,
    /// :
    Colon,
    /// ::
    DoubleColon,
    /// ?
    QuestionMark,
    /// ->
    Arrow,
    /// =>
    FatArrow,
    /// +
    Plus,
    /// +=
    PlusEqual,
    /// -
    Minus,
    /// -=
    MinusEqual,
    /// *
    Asterisk,
    /// *=
    AsteriskEqual,
    /// /
    Slash,
    /// /=
    SlashEqual,
    /// %
    Percent,
    /// &&
    DoubleAmpersand,
    /// |
    VerticalLine,
    /// ||
    DoubleVerticalLine,
    /// ^
    Circumflex,
    /// ~
    Tilde,
    /// !
    Exclamation,
    /// !=
    ExclamationEqual,
    /// =
    Equal,
    /// ==
    DoubleEqual,
    /// <
    LessThan,
    /// <=
    LessThanEqual,
    /// `>`
    ///
    /// NOTE: `>=` is intentionally **not** a single token, so that `let x: List<int>= y`
    /// still closes the generic argument list. The parser re-joins an adjacent `>` `=`
    /// into `>=` via [`Token::is_adjacent_to`].
    GreaterThan,
    /// @
    At,
    /// #
    Hash,
    /// '
    Apostrophe,

    // ==================== reserved keywords ====================
    Break,
    Const,
    Continue,
    Else,
    Enum,
    Export,
    False,
    For,
    Function,
    If,
    Import,
    In,
    Interface,
    Let,
    Match,
    New,
    NoneValue,
    Return,
    Static,
    This,
    ThisType,
    True,
    Type,
    Var,
    Where,
    While,

    // ==================== contextual keywords ====================
    // These may legally appear as ordinary identifiers.
    // Use `TokenKind::can_be_identifier` where an identifier is expected.
    As,
    Chords,
    From,
    Octave,
    Over,
    Phrase,

    /// A character that no tokenizer accepted.
    UnexpectedCharacter,
    /// Not a real token, returned by [`get_kind`] when the token is `None` (end of input).
    None,
}

/// The tokenizer table.
///
/// Every tokenizer that can start with the byte under the cursor (see
/// [`dispatch_table`]) is tried, and the **longest** match wins (maximal munch). On a
/// tie the tokenizer that appears **earlier** in this table wins, which is why keywords
/// are listed before [`TokenKind::Identifier`].
static TOKENIZERS: &[Tokenizer] = &[
    // ---------- trivia ----------
    Tokenizer::Custom(TokenKind::LineComment, scan::line_comment),
    Tokenizer::Custom(TokenKind::BlockComment, scan::block_comment),
    Tokenizer::Custom(TokenKind::LineFeed, scan::line_feed),
    Tokenizer::Custom(TokenKind::Whitespace, scan::whitespace),
    // ---------- string-like literals ----------
    Tokenizer::Custom(TokenKind::StringLiteral, scan::string),
    // Longer than the identifier it starts with, so `key"..."` wins over `key`.
    Tokenizer::Custom(TokenKind::TaggedLiteral, scan::tagged_string),
    // ---------- numeric literals ----------
    // No sign is consumed here: `a-1` must lex as `a`, `-`, `1`.
    Tokenizer::Regex(TokenKind::IntegerLiteral, r"[0-9](_*[0-9])*"),
    // `1.5` -- a digit is required after the dot, so `0..4` and the dotted note
    // value `:2.` both keep their dots.
    Tokenizer::Regex(TokenKind::RealLiteral, r"[0-9](_*[0-9])*\.[0-9](_*[0-9])*"),
    // ---------- punctuation ----------
    Tokenizer::Keyword(TokenKind::ParenthesisLeft, "("),
    Tokenizer::Keyword(TokenKind::ParenthesisRight, ")"),
    Tokenizer::Keyword(TokenKind::BraceLeft, "{"),
    Tokenizer::Keyword(TokenKind::BraceRight, "}"),
    Tokenizer::Keyword(TokenKind::BracketLeft, "["),
    Tokenizer::Keyword(TokenKind::BracketRight, "]"),
    Tokenizer::Keyword(TokenKind::Semicolon, ";"),
    Tokenizer::Keyword(TokenKind::Comma, ","),
    Tokenizer::Keyword(TokenKind::Dot, "."),
    Tokenizer::Keyword(TokenKind::DotDot, ".."),
    Tokenizer::Keyword(TokenKind::Colon, ":"),
    Tokenizer::Keyword(TokenKind::DoubleColon, "::"),
    Tokenizer::Keyword(TokenKind::QuestionMark, "?"),
    Tokenizer::Keyword(TokenKind::Arrow, "->"),
    Tokenizer::Keyword(TokenKind::FatArrow, "=>"),
    Tokenizer::Keyword(TokenKind::Plus, "+"),
    Tokenizer::Keyword(TokenKind::PlusEqual, "+="),
    Tokenizer::Keyword(TokenKind::Minus, "-"),
    Tokenizer::Keyword(TokenKind::MinusEqual, "-="),
    Tokenizer::Keyword(TokenKind::Asterisk, "*"),
    Tokenizer::Keyword(TokenKind::AsteriskEqual, "*="),
    Tokenizer::Keyword(TokenKind::Slash, "/"),
    Tokenizer::Keyword(TokenKind::SlashEqual, "/="),
    Tokenizer::Keyword(TokenKind::Percent, "%"),
    Tokenizer::Keyword(TokenKind::DoubleAmpersand, "&&"),
    Tokenizer::Keyword(TokenKind::VerticalLine, "|"),
    Tokenizer::Keyword(TokenKind::DoubleVerticalLine, "||"),
    Tokenizer::Keyword(TokenKind::Circumflex, "^"),
    Tokenizer::Keyword(TokenKind::Tilde, "~"),
    Tokenizer::Keyword(TokenKind::Exclamation, "!"),
    Tokenizer::Keyword(TokenKind::ExclamationEqual, "!="),
    Tokenizer::Keyword(TokenKind::Equal, "="),
    Tokenizer::Keyword(TokenKind::DoubleEqual, "=="),
    Tokenizer::Keyword(TokenKind::LessThan, "<"),
    Tokenizer::Keyword(TokenKind::LessThanEqual, "<="),
    Tokenizer::Keyword(TokenKind::GreaterThan, ">"),
    Tokenizer::Keyword(TokenKind::At, "@"),
    Tokenizer::Keyword(TokenKind::Hash, "#"),
    Tokenizer::Keyword(TokenKind::Apostrophe, "'"),
    // ---------- reserved keywords ----------
    Tokenizer::Keyword(TokenKind::Break, "break"),
    Tokenizer::Keyword(TokenKind::Const, "const"),
    Tokenizer::Keyword(TokenKind::Continue, "continue"),
    Tokenizer::Keyword(TokenKind::Else, "else"),
    Tokenizer::Keyword(TokenKind::Enum, "enum"),
    Tokenizer::Keyword(TokenKind::Export, "export"),
    Tokenizer::Keyword(TokenKind::False, "false"),
    Tokenizer::Keyword(TokenKind::For, "for"),
    Tokenizer::Keyword(TokenKind::Function, "function"),
    Tokenizer::Keyword(TokenKind::If, "if"),
    Tokenizer::Keyword(TokenKind::Import, "import"),
    Tokenizer::Keyword(TokenKind::In, "in"),
    Tokenizer::Keyword(TokenKind::Interface, "interface"),
    Tokenizer::Keyword(TokenKind::Let, "let"),
    Tokenizer::Keyword(TokenKind::Match, "match"),
    Tokenizer::Keyword(TokenKind::New, "new"),
    Tokenizer::Keyword(TokenKind::NoneValue, "none"),
    Tokenizer::Keyword(TokenKind::Return, "return"),
    Tokenizer::Keyword(TokenKind::Static, "static"),
    Tokenizer::Keyword(TokenKind::This, "this"),
    Tokenizer::Keyword(TokenKind::ThisType, "This"),
    Tokenizer::Keyword(TokenKind::True, "true"),
    Tokenizer::Keyword(TokenKind::Type, "type"),
    Tokenizer::Keyword(TokenKind::Var, "var"),
    Tokenizer::Keyword(TokenKind::Where, "where"),
    Tokenizer::Keyword(TokenKind::While, "while"),
    // ---------- contextual keywords ----------
    Tokenizer::Keyword(TokenKind::As, "as"),
    Tokenizer::Keyword(TokenKind::Chords, "chords"),
    Tokenizer::Keyword(TokenKind::From, "from"),
    Tokenizer::Keyword(TokenKind::Octave, "octave"),
    Tokenizer::Keyword(TokenKind::Over, "over"),
    Tokenizer::Keyword(TokenKind::Phrase, "phrase"),
    // ---------- identifier ----------
    // Must come after every keyword: on an exact-length tie the keyword wins,
    // while `interfaces` still lexes as one identifier (longest match).
    Tokenizer::Custom(TokenKind::Identifier, scan::identifier),
];

impl TokenKind {
    /// The fixed spelling of a punctuation or keyword token, if it has one.
    pub fn fixed_text(&self) -> Option<&'static str> {
        TOKENIZERS.iter().find_map(|tokenizer| match tokenizer {
            Tokenizer::Keyword(kind, keyword) if kind == self => Some(*keyword),
            _ => None,
        })
    }

    /// Whitespace and comments. Line feeds are not trivia: they separate statements.
    pub fn is_trivia(&self) -> bool {
        matches!(
            self,
            TokenKind::Whitespace | TokenKind::LineComment | TokenKind::BlockComment
        )
    }

    pub fn is_comment(&self) -> bool {
        matches!(self, TokenKind::LineComment | TokenKind::BlockComment)
    }

    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            TokenKind::IntegerLiteral
                | TokenKind::RealLiteral
                | TokenKind::StringLiteral
                | TokenKind::TaggedLiteral
                | TokenKind::True
                | TokenKind::False
                | TokenKind::NoneValue
        )
    }

    /// A keyword that can never be used as a plain identifier.
    ///
    /// Relies on the reserved keywords being declared contiguously,
    /// from [`TokenKind::Break`] to [`TokenKind::While`].
    pub fn is_reserved_keyword(&self) -> bool {
        (TokenKind::Break as u32..=TokenKind::While as u32).contains(&(*self as u32))
    }

    /// A keyword that is only a keyword in certain syntactic positions,
    /// and is otherwise a valid identifier.
    ///
    /// Relies on the contextual keywords being declared contiguously,
    /// from [`TokenKind::As`] to [`TokenKind::Phrase`].
    pub fn is_contextual_keyword(&self) -> bool {
        (TokenKind::As as u32..=TokenKind::Phrase as u32).contains(&(*self as u32))
    }

    pub fn is_keyword(&self) -> bool {
        self.is_reserved_keyword() || self.is_contextual_keyword()
    }

    pub fn can_be_identifier(&self) -> bool {
        *self == TokenKind::Identifier || self.is_contextual_keyword()
    }
}

enum Tokenizer {
    /// Matches a literal string.
    Keyword(TokenKind, &'static str),
    /// Matches an anchored regular expression. Compiled once per process
    /// (see [`compiled_regexes`]).
    ///
    /// Only the numeric literals are regexes: they are tried at digits only.
    /// Everything that is tried at most positions has a hand written scanner.
    Regex(TokenKind, &'static str),
    /// Matches with a hand written scanner. Returns the accepted byte length, or 0 to reject.
    Custom(TokenKind, fn(&str) -> usize),
}

/// For every byte that can stand under the cursor, the indices into [`TOKENIZERS`]
/// of the tokenizers that could possibly match there: slots `0..128` for ASCII, and
/// slot `128` for any non-ASCII lead byte. Each list keeps table order, so the
/// longest-match / earliest-on-tie rule is exactly what it would be if every
/// tokenizer were tried; the table only skips the ones that cannot match.
fn dispatch_table() -> &'static [Vec<usize>; DISPATCH_SLOTS] {
    static TABLE: std::sync::OnceLock<[Vec<usize>; DISPATCH_SLOTS]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: [Vec<usize>; DISPATCH_SLOTS] = std::array::from_fn(|_| Vec::new());
        for (index, tokenizer) in TOKENIZERS.iter().enumerate() {
            let (bytes, non_ascii) = tokenizer.first_bytes();
            for byte in bytes {
                table[byte as usize].push(index);
            }
            if non_ascii {
                table[NON_ASCII_SLOT].push(index);
            }
        }
        table
    })
}

const NON_ASCII_SLOT: usize = 128;
const DISPATCH_SLOTS: usize = NON_ASCII_SLOT + 1;

/// The dispatch slot for the byte that starts `input`.
fn dispatch_slot(input: &str) -> usize {
    let byte = input.as_bytes()[0];
    if byte.is_ascii() {
        byte as usize
    } else {
        NON_ASCII_SLOT
    }
}

/// The Unicode identifier rule, used by [`scan::identifier`] once it meets a non-ASCII
/// byte: `[_\p{L}\p{Nl}][_\p{L}\p{Nl}\p{Mn}\p{Mc}\p{Nd}\p{Cf}]*`.
///
/// `Δ` and `ø` are letters, so `CΔ7` and `Cø7` are single identifiers.
fn identifier_regex() -> &'static Regex {
    static REGEX: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"^([_\p{L}\p{Nl}][_\p{L}\p{Nl}\p{Mn}\p{Mc}\p{Nd}\p{Cf}]*)").unwrap()
    })
}

/// The regular expressions of [`TOKENIZERS`], compiled once for the whole
/// process and indexed like the table (`None` where the tokenizer is not a regex).
fn compiled_regexes() -> &'static [Option<Regex>] {
    static COMPILED: std::sync::OnceLock<Vec<Option<Regex>>> = std::sync::OnceLock::new();
    COMPILED.get_or_init(|| {
        TOKENIZERS
            .iter()
            .map(|tokenizer| match tokenizer {
                Tokenizer::Regex(_, regex) => {
                    Some(Regex::new(format!("^({regex})").as_str()).unwrap())
                }
                _ => None,
            })
            .collect()
    })
}

impl Tokenizer {
    /// The bytes a match can start with (`0..128`), and whether it can also start
    /// with a non-ASCII character. This is the [`dispatch_table`] key, so it must
    /// name every byte the tokenizer accepts first; a byte missing here silently
    /// disables the tokenizer at that byte (`dispatch_table_agrees_with_the_tokenizers`
    /// guards against that).
    fn first_bytes(&self) -> (Vec<u8>, bool) {
        match self {
            Tokenizer::Keyword(_, keyword) => (vec![keyword.as_bytes()[0]], false),
            Tokenizer::Regex(kind, _) | Tokenizer::Custom(kind, _) => match kind {
                TokenKind::LineComment | TokenKind::BlockComment => (vec![b'/'], false),
                TokenKind::LineFeed => (vec![b'\r', b'\n'], false),
                TokenKind::Whitespace => (vec![b' ', b'\t', 0x0B, 0x0C], true),
                TokenKind::StringLiteral => (vec![b'"'], false),
                TokenKind::IntegerLiteral | TokenKind::RealLiteral => {
                    ((b'0'..=b'9').collect(), false)
                }
                TokenKind::Identifier | TokenKind::TaggedLiteral => (
                    (b'a'..=b'z').chain(b'A'..=b'Z').chain(*b"_").collect(),
                    true,
                ),
                other => unreachable!("no first bytes known for {other:?}"),
            },
        }
    }

    fn tokenize(&self, current_input: &str, index: usize, regexes: &[Option<Regex>]) -> usize {
        match self {
            Tokenizer::Keyword(_, keyword) => {
                if current_input.starts_with(keyword) {
                    keyword.len()
                } else {
                    0
                }
            }
            Tokenizer::Regex(_, _) => {
                let regex = regexes[index]
                    .as_ref()
                    .expect("every Regex tokenizer is compiled by compiled_regexes");

                regex
                    .find(current_input)
                    .map(|matched| matched.end())
                    .unwrap_or(0)
            }
            Tokenizer::Custom(_, scanner) => scanner(current_input),
        }
    }

    fn kind(&self) -> TokenKind {
        match self {
            Tokenizer::Keyword(kind, _)
            | Tokenizer::Regex(kind, _)
            | Tokenizer::Custom(kind, _) => *kind,
        }
    }
}

/// Hand written scanners for constructs a regular expression handles badly.
///
/// Every scanner returns the accepted byte length, or 0 if it does not match at all.
/// An unterminated literal or comment is still accepted, consuming up to the point
/// where the construct must have ended (end of line, or end of file).
/// Callers can detect this with [`Token::is_terminated`].
pub(crate) mod scan {
    /// `//` up to, but not including, the line terminator.
    pub fn line_comment(input: &str) -> usize {
        if !input.starts_with("//") {
            return 0;
        }

        input.find(['\n', '\r']).unwrap_or(input.len())
    }

    /// `/* ... */`, not nested. Unterminated: up to the end of the file.
    pub fn block_comment(input: &str) -> usize {
        if !input.starts_with("/*") {
            return 0;
        }

        match input[2..].find("*/") {
            Some(end) => 2 + end + 2,
            None => input.len(),
        }
    }

    /// `\r\n`, `\n` or `\r`.
    pub fn line_feed(input: &str) -> usize {
        let bytes = input.as_bytes();
        match bytes.first() {
            Some(b'\r') if bytes.get(1) == Some(&b'\n') => 2,
            Some(b'\r' | b'\n') => 1,
            _ => 0,
        }
    }

    /// One or more of ' ', '\t', U+000B, U+000C, U+00A0, U+3000 and U+FEFF.
    pub fn whitespace(input: &str) -> usize {
        let bytes = input.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b' ' | b'\t' | 0x0B | 0x0C => index += 1,
                // U+00A0 is C2 A0, U+3000 is E3 80 80, U+FEFF is EF BB BF
                0xC2 if bytes.get(index + 1) == Some(&0xA0) => index += 2,
                0xE3 if bytes.get(index + 1..index + 3) == Some(&[0x80, 0x80]) => index += 3,
                0xEF if bytes.get(index + 1..index + 3) == Some(&[0xBB, 0xBF]) => index += 3,
                _ => break,
            }
        }
        index
    }

    /// `[_\p{L}\p{Nl}][_\p{L}\p{Nl}\p{Mn}\p{Mc}\p{Nd}\p{Cf}]*`.
    ///
    /// ASCII is scanned by hand. The first non-ASCII byte hands the identifier over
    /// to the regular expression instead.
    pub fn identifier(input: &str) -> usize {
        let bytes = input.as_bytes();
        let mut index = 0;
        while let Some(&byte) = bytes.get(index) {
            let accepted = if index == 0 {
                byte == b'_' || byte.is_ascii_alphabetic()
            } else {
                byte == b'_' || byte.is_ascii_alphanumeric()
            };

            if accepted {
                index += 1;
            } else if byte.is_ascii() {
                break;
            } else {
                return match super::identifier_regex().find(input) {
                    Some(matched) => matched.end(),
                    None => 0,
                };
            }
        }

        index
    }

    /// `"..."` with `\` escapes. Unterminated: up to, but not including, the line end.
    pub fn string(input: &str) -> usize {
        let bytes = input.as_bytes();
        if bytes.first() != Some(&b'"') {
            return 0;
        }

        let mut index = 1;
        while let Some(&byte) = bytes.get(index) {
            match byte {
                b'"' => return index + 1,
                b'\\' => {
                    // never step over a line end, so an unterminated string stops there
                    match bytes.get(index + 1) {
                        Some(b'\n' | b'\r') | None => index += 1,
                        Some(_) => index += 2,
                    }
                }
                b'\n' | b'\r' => return index,
                _ => index += 1,
            }
        }

        bytes.len()
    }

    /// An identifier immediately followed by a string: `key"Cb major"`.
    pub fn tagged_string(input: &str) -> usize {
        let tag = identifier(input);
        if tag == 0 || !input[tag..].starts_with('"') {
            return 0;
        }

        tag + string(&input[tag..])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Token<'input> {
    pub kind: TokenKind,
    pub text: &'input str,
    pub span: Range<usize>,
}

impl<'input> Token<'input> {
    /// Whether `other` starts exactly where this token ends, with no trivia between.
    ///
    /// The parser uses this to re-join `>` `=` into `>=`, and to join the tokens of a
    /// chord symbol or a note back together.
    pub fn is_adjacent_to(&self, other: &Token<'_>) -> bool {
        self.span.end == other.span.start
    }

    /// Whether a literal or block comment reached its closing delimiter.
    /// Always true for tokens that have no closing delimiter.
    pub fn is_terminated(&self) -> bool {
        let closing = match self.kind {
            TokenKind::StringLiteral => "\"",
            TokenKind::TaggedLiteral => {
                let quote = self.text.find('"').unwrap_or(0);
                return self.text.len() > quote + 1 && self.text.ends_with('"');
            }
            TokenKind::BlockComment => "*/",
            _ => return true,
        };

        // the opening delimiter alone must not count as the closing one
        self.text.len() > closing.len() && self.text.ends_with(closing)
    }
}

#[extension_fn(Option<Token<'_>>)]
pub fn get_kind(&self) -> TokenKind {
    self.as_ref()
        .map(|token| token.kind)
        .unwrap_or(TokenKind::None)
}

pub struct Lexer<'input> {
    source: &'input str,
    /// Every token of `source`, trivia included, produced in one pass by
    /// [`tokenize_all`] when the lexer is built. Backtracking is an index reset.
    tokens: Vec<Token<'input>>,
    /// Index into `tokens` of the next token to hand out.
    index: usize,
    /// End of the last token handed out or skipped. `source.len()` once the input is
    /// exhausted.
    current_byte_position: usize,
    /// Comments already recorded in [`Lexer::comments`], so that re-lexing the same
    /// region (via [`Lexer::current`] or [`Lexer::back_to_anchor`]) does not duplicate them.
    comment_scan_position: usize,
    /// Every comment passed over while it was set to be ignored, in source order.
    pub comments: Vec<Token<'input>>,
    pub ignore_whitespace: bool,
    /// TypedMusic is line sensitive, so line feeds reach the parser by default.
    pub ignore_line_feed: bool,
    pub ignore_comment: bool,
}

impl<'input> Lexer<'input> {
    pub fn new(source: &'input str) -> Self {
        Self {
            source,
            tokens: tokenize_all(source),
            index: 0,
            current_byte_position: 0,
            comment_scan_position: 0,
            comments: Vec::new(),
            ignore_whitespace: true,
            ignore_line_feed: false,
            ignore_comment: true,
        }
    }

    pub fn source(&self) -> &'input str {
        self.source
    }

    /// The next token without consuming it.
    pub fn current(&mut self) -> Option<Token<'input>> {
        let anchor = self.cast_anchor();
        let token = self.next();
        self.back_to_anchor(anchor);
        token
    }

    pub fn cast_anchor(&self) -> Anchor {
        Anchor {
            index: self.index,
            byte_position: self.current_byte_position,
        }
    }

    pub fn skip_line_feed(&mut self) {
        while let TokenKind::LineFeed = self.current().get_kind() {
            self.next();
        }
    }

    pub fn back_to_anchor(&mut self, anchor: Anchor) {
        self.index = anchor.index;
        self.current_byte_position = anchor.byte_position;
    }

    /// End of the last token consumed.
    pub fn previous_end(&self) -> usize {
        self.current_byte_position
    }

    pub fn enable_comment_token(mut self) -> Self {
        self.ignore_comment = false;
        self
    }

    pub fn enable_whitespace_token(mut self) -> Self {
        self.ignore_whitespace = false;
        self
    }

    pub fn disable_line_feed_token(mut self) -> Self {
        self.ignore_line_feed = true;
        self
    }

    /// Consumes the token at the cursor and every token directly adjacent to it, as long
    /// as `stop` rejects none of them, and returns the source text they cover together.
    ///
    /// This is how music notation is read: the lexer has no idea that `C#m7(b9)/E` is
    /// one chord, so the parser collects the run here and scans the text itself. A run
    /// ends at the first gap (whitespace, a comment) or the first token `stop` accepts.
    /// Returns `None`, consuming nothing, when the token at the cursor is itself a stop
    /// token, a line feed, or the end of input.
    pub fn take_adjacent_run(
        &mut self,
        stop: impl Fn(TokenKind) -> bool,
    ) -> Option<Spanned<&'input str>> {
        let first = self.current()?;
        if first.kind == TokenKind::LineFeed || stop(first.kind) {
            return None;
        }
        self.next();

        let start = first.span.start;
        let mut end = first.span.end;

        while let Some(token) = self.current() {
            if token.span.start != end || token.kind == TokenKind::LineFeed || stop(token.kind) {
                break;
            }
            end = token.span.end;
            self.next();
        }

        Some(Spanned::new(&self.source[start..end], start..end))
    }
}

/// Splits `source` into every token it contains, trivia included, in source order.
/// Never fails: a byte no tokenizer accepts becomes a one character
/// [`TokenKind::UnexpectedCharacter`].
fn tokenize_all(source: &str) -> Vec<Token<'_>> {
    tokenize_all_with(source, |input| &dispatch_table()[dispatch_slot(input)])
}

/// [`tokenize_all`] with the choice of which tokenizers to try at each position
/// left to `candidates`, so tests can compare the dispatch table against trying
/// every tokenizer.
fn tokenize_all_with<'input, 'table>(
    source: &'input str,
    candidates: impl Fn(&str) -> &'table [usize],
) -> Vec<Token<'input>> {
    let mut tokens = Vec::with_capacity(source.len() / 4 + 1);
    let regexes = compiled_regexes();
    let mut position = 0;

    while position < source.len() {
        let current_input = &source[position..];

        let mut current_max_length = 0;
        let mut current_token_kind = TokenKind::UnexpectedCharacter;

        for &index in candidates(current_input) {
            let byte_length = TOKENIZERS[index].tokenize(current_input, index, regexes);

            if byte_length > current_max_length {
                current_max_length = byte_length;
                current_token_kind = TOKENIZERS[index].kind();
            }
        }

        let length = if current_max_length == 0 {
            current_input.chars().next().unwrap().len_utf8()
        } else {
            current_max_length
        };
        let end = position + length;

        tokens.push(Token {
            kind: current_token_kind,
            text: &source[position..end],
            span: position..end,
        });
        position = end;
    }

    tokens
}

impl<'input> Iterator for Lexer<'input> {
    type Item = Token<'input>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(token) = self.tokens.get(self.index) {
            self.index += 1;

            let kind = token.kind;
            let start_position = token.span.start;
            let end_position = token.span.end;
            self.current_byte_position = end_position;

            if kind.is_comment() && self.ignore_comment {
                if start_position >= self.comment_scan_position {
                    self.comment_scan_position = end_position;
                    let token = token.clone();
                    self.comments.push(token);
                }
                continue;
            }

            match kind {
                TokenKind::Whitespace if self.ignore_whitespace => continue,
                TokenKind::LineFeed if self.ignore_line_feed => continue,
                _ => {}
            }

            return Some(token.clone());
        }

        None
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    index: usize,
    byte_position: usize,
}

impl Anchor {
    /// The range from the first token after this anchor to the last token consumed since.
    pub fn elapsed(&self, lexer: &Lexer) -> Range<usize> {
        let start = lexer.tokens[self.index.min(lexer.tokens.len())..]
            .iter()
            .find(|token| !token.kind.is_trivia() && token.kind != TokenKind::LineFeed)
            .map(|token| token.span.start)
            .unwrap_or(self.byte_position);

        let end = lexer.current_byte_position.max(start);

        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<TokenKind> {
        Lexer::new(source).map(|token| token.kind).collect()
    }

    fn texts(source: &str) -> Vec<&str> {
        Lexer::new(source).map(|token| token.text).collect()
    }

    #[test]
    fn keywords_and_identifiers() {
        assert_eq!(
            kinds("const function interfaces This this phrase"),
            [
                TokenKind::Const,
                TokenKind::Function,
                TokenKind::Identifier,
                TokenKind::ThisType,
                TokenKind::This,
                TokenKind::Phrase,
            ]
        );
    }

    #[test]
    fn line_feeds_reach_the_parser_and_comments_do_not() {
        let mut lexer = Lexer::new("a // c\n/* d */ b");
        let kinds: Vec<_> = lexer.by_ref().map(|token| token.kind).collect();
        assert_eq!(
            kinds,
            [
                TokenKind::Identifier,
                TokenKind::LineFeed,
                TokenKind::Identifier
            ]
        );
        assert_eq!(lexer.comments.len(), 2);
    }

    #[test]
    fn greater_equal_is_split() {
        assert_eq!(
            kinds("a >= b"),
            [
                TokenKind::Identifier,
                TokenKind::GreaterThan,
                TokenKind::Equal,
                TokenKind::Identifier
            ]
        );
    }

    #[test]
    fn numbers_keep_their_dots() {
        assert_eq!(
            kinds("0..4 1.5 2."),
            [
                TokenKind::IntegerLiteral,
                TokenKind::DotDot,
                TokenKind::IntegerLiteral,
                TokenKind::RealLiteral,
                TokenKind::IntegerLiteral,
                TokenKind::Dot,
            ]
        );
    }

    #[test]
    fn tagged_literal() {
        assert_eq!(
            texts(r#"key"Cb major" key "x""#),
            [r#"key"Cb major""#, "key", r#""x""#]
        );
        assert_eq!(kinds(r#"key"Cb major""#), [TokenKind::TaggedLiteral]);
    }

    #[test]
    fn chord_symbols_are_split_and_rejoined() {
        assert_eq!(
            texts("C#m7(b9)/E"),
            ["C", "#", "m7", "(", "b9", ")", "/", "E"]
        );
        assert_eq!(texts("CΔ7"), ["CΔ7"]);

        let mut lexer = Lexer::new("C#m7(b9)/E:2 G");
        let run = lexer
            .take_adjacent_run(|kind| kind == TokenKind::Colon)
            .unwrap();
        assert_eq!(run.value, "C#m7(b9)/E");
        assert_eq!(run.span, 0..10);
        assert_eq!(lexer.next().unwrap().kind, TokenKind::Colon);
    }

    #[test]
    fn unterminated_literals() {
        let tokens: Vec<_> = Lexer::new("\"abc\nx").collect();
        assert_eq!(tokens[0].text, "\"abc");
        assert!(!tokens[0].is_terminated());
        assert_eq!(tokens[1].kind, TokenKind::LineFeed);
    }

    #[test]
    fn dispatch_table_agrees_with_the_tokenizers() {
        let every: Vec<usize> = (0..TOKENIZERS.len()).collect();
        let source = r#"
import * from "std/theory"
const chords MAIN: FunctionalHarmony + new VoiceLeading { max_leap: 5 } = chords in Cb major, 4/4 {
    | Cb | Cbdim7 | !Bbm7 Eb | Dm7:2. Gaug7:4 | C#m7(b9)/E | CΔ7 |
}
let x = key"Cb major" // comment
/* block */ x >= 1.5 && y <= 0..4 || z != w -> q => r :: s ^ ~ @ # ' ? %
"#;
        let with_table: Vec<_> = tokenize_all(source)
            .into_iter()
            .map(|token| (token.kind, token.span))
            .collect();
        let with_every: Vec<_> = tokenize_all_with(source, |_| every.as_slice())
            .into_iter()
            .map(|token| (token.kind, token.span))
            .collect();
        assert_eq!(with_table, with_every);
        assert!(
            with_table
                .iter()
                .all(|(kind, _)| *kind != TokenKind::UnexpectedCharacter)
        );
    }
}
