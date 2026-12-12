//! The TypedMusic formatter.
//!
//! It works on tokens, the way `gofmt` does, and keeps the lines the way they were
//! written: line feeds end statements in TypedMusic, so moving tokens across lines could
//! change what a program means. What it does decide:
//!
//! - **Indentation**: four spaces per open bracket, one more for a line that continues
//!   the one before (after a binary operator, `=`, `=>`, ...).
//! - **Spacing** between the tokens of a line: `f(x, y)`, `a + b`, `x: int`, `-x`,
//!   `Array<int>`, `|x| x + 1`, `{ a }`.
//! - **Blank lines**: at most one in a row, none at the start or end of a block or file.
//! - **Music**: inside `chords` and `phrase` literals, tokens that touch keep touching
//!   (`C#m7(b9)`, `E5:4.`, `^ten`) and gaps become one space. Bar lines get a space on
//!   each side, and the bars of consecutive rows are aligned into columns:
//!
//! ```
//! let source = "const chords A = chords in C major {\n|C|Am7|\n|Dm7 G7|C|\n}\n";
//! assert_eq!(
//!     typed_music_format::format(source).unwrap(),
//!     "const chords A = chords in C major {\n    | C      | Am7 |\n    | Dm7 G7 | C   |\n}\n",
//! );
//! ```
//!
//! The formatter never adds or removes a token. Every result is parsed again and compared
//! with the original -- the same tokens, the same syntax tree -- so a bug here shows up as
//! [`FormatError::Unstable`] instead of a changed program.

mod print;
mod roles;
mod verify;

use typed_music_parser::{TypedMusicAST, error::ParseErrorKind};

/// How to format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOptions {
    /// Spaces per indentation level.
    pub indent: usize,
    /// Align the bar lines of consecutive music rows.
    pub align_bars: bool,
    /// Rows that would grow wider than this when aligned are left unaligned.
    pub max_width: usize,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions {
            indent: 4,
            align_bars: true,
            max_width: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The source has syntax errors; it is left alone. The count of them.
    Syntax(usize),
    /// The formatted text would not mean the same as the source: a formatter bug. The
    /// source is left alone.
    Unstable(String),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::Syntax(count) => write!(f, "the source has {count} syntax error(s)"),
            FormatError::Unstable(what) => write!(f, "formatting would change the program: {what}"),
        }
    }
}

impl std::error::Error for FormatError {}

/// Formats a source file with the default options.
pub fn format(source: &str) -> Result<String, FormatError> {
    format_with(source, &FormatOptions::default())
}

/// Formats a source file.
pub fn format_with(source: &str, options: &FormatOptions) -> Result<String, FormatError> {
    let ast = TypedMusicAST::parse(source);
    let errors = significant_errors(&ast);
    if errors > 0 {
        return Err(FormatError::Syntax(errors));
    }
    let tokens = print::tokens(source);
    let roles = roles::Roles::collect(&ast, &tokens);
    let formatted = print::Printer::new(&tokens, &roles, options).print(source);
    verify::same_program(&ast, &formatted)?;
    Ok(formatted)
}

/// Syntax errors, except a missing function body: that is how a std module declares an
/// intrinsic, and the formatter is happy to format those.
fn significant_errors(ast: &TypedMusicAST) -> usize {
    ast.errors()
        .iter()
        .filter(|error| error.kind != ParseErrorKind::MissingFunctionBody)
        .count()
}
