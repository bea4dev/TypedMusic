//! The TypedMusic grammar.
//!
//! `bnf_rules!` only verifies that the grammar is LR(1), i.e. free of conflicts
//! (`generate_code = false`). The real parser is a hand written recursive descent
//! parser in `typed-music-parser`.
//!
//! # Example
//!
//! ```text
//! import * from "std/interval"
//!
//! // ---- std side (std/core, std/chord) ----
//! const type Interval { degree: int, semitones: int }
//! const Dominant7 = new ChordQuality { symbols: ["7"], intervals: [P1, M3, P5, m7] }
//!
//! const interface ChordTheory {
//!     const static function init() -> This
//!     const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation]
//!     const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] { [] }
//!     const function suggest(let this, ctx: ChordContext) -> [Chord] { [] }
//! }
//!
//! // ---- user side ----
//! const type FunctionalHarmony: ChordTheory {
//!     strictness: int = 1
//!     const static function init() -> This { new FunctionalHarmony {} }
//!     const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { ... }
//! }
//!
//! const KEY = key"Cb major"
//!
//! // A bare type name means `FunctionalHarmony.init()`; a `new` expression is used as is.
//! const chords MAIN: FunctionalHarmony + new VoiceLeading { max_leap: 5 } = chords in KEY, 4/4 {
//!     | Cb | Cbdim7 | !Bbm7 Eb | Dm7:2. Gaug7:4 |
//! }
//!
//! const phrase MELODY: AvoidNote = phrase over MAIN {
//!     | @mf Eb5:4 Gb5:8 Ab5 Bb5:2^ten | (3 Cb6:8 Bb5 Ab5) Gb5:2. |
//!     | { MOTIF } | ?:1 |
//! }
//!
//! function main() {
//!     let piano = Instrument.soundfont("assets/piano.sf2", program: 0)
//!     play(new Song {
//!         tempo: 120,
//!         tracks: [new Track { instrument: piano, phrase: MELODY }],
//!     })
//! }
//! ```
//!
//! # Conventions used by this grammar
//!
//! - **Line feeds** appear as the token `lf` (one token for a run of line feeds and
//!   blank lines).
//!   - Statements and `interface` members are separated by a line feed or `;`.
//!   - Lists inside `( )`, `[ ]` and the `{ }` of `type` / `enum` / `new` / `match`
//!     are separated by `,` or a line feed.
//!   - A line may break right after a binary operator, `=`, a bound's `+`, or an
//!     opening bracket.
//!   - `else` must be on the same line as the `}` before it (as in Go).
//! - **A repetition `{ X }` expands to the right recursion `N ::= ε | X N`.** So any
//!   form where the start of `X` overlaps with what may follow `{ X }` (a trailing
//!   comma, for instance) conflicts. Every separated list is therefore written as
//!   `xs ::= x [ sep [ xs ] ]`. For the same reason the predicates of a `where`
//!   clause are separated by `,`, and functions that may end in a `where` clause
//!   without a body (`interface` members) cannot be separated by `,`.
//! - **Music notation tokens** (`chord_symbol` / `note_symbol` / `degree_symbol` /
//!   `pitch_class`) are approximated here by regex terminals. The real lexer has no
//!   context and splits `C#m7(b9)/E` into `C` `#` `m7` `(` `b9` `)` `/` `E`, so inside
//!   `chords { }` / `phrase { }` the parser joins *runs of tokens adjacent to each
//!   other with no gap* and hands them to a dedicated scanner (the same technique
//!   MenSharp uses to build `>>` out of `>` `>`). A run ends at whitespace, a line
//!   feed or `|`.
//! - Syntactically, a chord symbol is only split into root (pitch class or degree),
//!   body, `(tensions)` and `/bass`. What the body (`m7`, `mM9`, ...) means is decided
//!   when the program is evaluated, by matching it against the `symbols` of the
//!   `ChordQuality` constants in scope.
//! - **Tagged literals** `key"Cb major"` / `chord"C#m7"` / `note"Eb5"` are a single
//!   token: an identifier immediately followed by a string. The content is read by
//!   the music notation scanner the tag selects. They let ordinary expressions hold
//!   a key, a chord or a note as a standalone value.
//! - `chords`, `phrase`, `from`, `as`, `over` and `octave` are written as keywords here,
//!   but the parser treats them as **contextual keywords**: anywhere else they are
//!   ordinary identifiers (`new Track { phrase: MELODY }`, `let chords = ...`). `chords` /
//!   `phrase` start a literal only when a context item (`in`, `over`, a meter, `octave`)
//!   or a body starting with `|` follows.
//! - `This` is the type itself and `this` is the receiver. A method states in its
//!   first parameter whether the receiver is bound by `let this` (immutable) or
//!   `var this` (mutable). A function without a receiver is `static`.
//! - The primitive types are written in lower case (`int`, `rational`, `real`, `bool`,
//!   `string`, `unit`); every other type in CamelCase.

use bnf_rules::bnf_rules_macro::bnf_rules;

bnf_rules! {
    #[generate_code = false]

    // =========================================================================
    // Source file
    // =========================================================================

    source             ::= [ lf ] [ top_items ]

    top_items          ::= top_item [ stmt_sep [ top_items ] ]
    top_item           ::= import_decl | exportable | "export" exportable
    // `export` makes a declaration visible to the modules that import this one
    exportable         ::= item | const_binding

    stmt_sep           ::= ";" [ lf ] | lf

    // Separator of the lists inside ( ), [ ] and the { } of declarations and literals
    list_sep           ::= "," [ lf ] | lf

    // =========================================================================
    // import
    //   import * from "std/interval"
    //   import { Piano, Strings as Str } from "std/instrument"
    // =========================================================================

    import_decl        ::= "import" import_target "from" string
    import_target      ::= "*" | "{" [ lf ] [ import_names ] "}"
    import_names       ::= import_name [ list_sep [ import_names ] ]
    import_name        ::= identifier [ "as" identifier ]

    // =========================================================================
    // Declarations
    //   `const` is a modifier meaning "evaluated at compile time"
    // =========================================================================

    item               ::= [ "const" ] item_body
    item_body          ::= function_def | type_decl | interface_decl | enum_decl

    // ---- Bindings -----------------------------------------------------------
    //   const KEY = key"Cb major"
    //   let piano = Instrument.soundfont("assets/piano.sf2", program: 0)
    //   var count: int = 0
    //
    //   A `chords` / `phrase` binding takes theories after `:`, not a type.
    //   const chords MAIN: FunctionalHarmony + new VoiceLeading { max_leap: 5 } = ...
    //     - a bare type name  -> calls `T.init()` (`const static function init() -> This`) at compile time
    //     - `new T { ... }`   -> uses that value
    //     - `( expr )`        -> uses the value of any expression (`(make_theory(3))`, ...)

    const_binding      ::= "const" binding_rest
    local_binding      ::= ( "const" | "let" | "var" ) binding_rest
    binding_rest       ::= music_kind identifier [ ":" theories ] "=" [ lf ] expr
                         | identifier [ ":" type ] "=" [ lf ] expr
    music_kind         ::= "chords" | "phrase"

    theories           ::= theory { "+" [ lf ] theory }
    theory             ::= path [ generic_args ] | new_expr | "(" [ lf ] expr [ lf ] ")"

    // ---- Functions ----------------------------------------------------------
    //   function main() { ... }
    //   function map<T, U>(xs: [T], f: function(T) -> U) -> [U] { ... }
    //   function best<T>(xs: [T]) -> T? where T: Scored { ... }
    //   const static function init() -> This { ... }
    //   function transpose(var this, by: Interval) { ... }

    function_head      ::= "function" identifier [ generic_params ]
                           "(" [ lf ] [ param_list ] ")" [ "->" type ] [ where_clause ]
    function_def       ::= function_head block
    // Only inside an interface may the body be left out (a body there is a default implementation)
    function_sig       ::= function_head [ block ]

    fn_modifiers       ::= "const" [ "static" ] | "static"

    param_list         ::= receiver [ list_sep [ params ] ] | params
    receiver           ::= ( "let" | "var" ) "this"
    params             ::= param [ list_sep [ params ] ]
    param              ::= identifier [ ":" type ] [ "=" expr ]

    // ---- Types --------------------------------------------------------------
    //   type Interval { degree: int, semitones: int }
    //   const type FunctionalHarmony: Theory { strictness: int = 1  ... }
    //   type Pair<A, B> { first: A, second: B }
    //   type Beat = rational

    type_decl          ::= "type" identifier [ generic_params ] type_decl_rest
    type_decl_rest     ::= [ ":" type ] [ where_clause ] [ type_body ] | "=" type
    type_body          ::= "{" [ lf ] [ members ] "}"
    members            ::= member [ list_sep [ members ] ]
    member             ::= field_decl | [ fn_modifiers ] function_def | assoc_type
    field_decl         ::= identifier ":" type [ "=" expr ]

    // Associated types
    //   in an interface: type Output: Scored          (bound and default are optional)
    //   in a type:       type Output = int
    assoc_type         ::= "type" identifier [ generic_params ] [ ":" type ] [ "=" type ]

    // ---- interface ----------------------------------------------------------
    //   const interface Theory {
    //       const static function init() -> This
    //       const function check(let this, ctx: Context, step: Step) -> [Violation]
    //   }
    //   interface Transposable: Clone { function transpose(var this, by: Interval) }

    interface_decl     ::= "interface" identifier [ generic_params ] [ ":" type ] [ where_clause ]
                           "{" [ lf ] [ interface_members ] "}"
    interface_members  ::= interface_member [ stmt_sep [ interface_members ] ]
    interface_member   ::= [ fn_modifiers ] function_sig | assoc_type

    // ---- enum ---------------------------------------------------------------
    //   enum Mode { Major, Minor, Dorian }
    //   enum Option<T> { Some(T), None }

    enum_decl          ::= "enum" identifier [ generic_params ] [ where_clause ]
                           "{" [ lf ] [ variants ] "}"
    variants           ::= variant [ list_sep [ variants ] ]
    variant            ::= identifier [ "(" [ lf ] [ types ] ")" ]

    // ---- Generics -----------------------------------------------------------
    //   <T, U: Theory + Scored, V = int, const N: int = 4>
    //   where T: Theory, T.Output: Scored

    generic_params     ::= "<" [ lf ] generic_param { "," [ lf ] generic_param } [ lf ] ">"
    generic_param      ::= identifier [ ":" type ] [ "=" type ]
                         | "const" identifier ":" type [ "=" const_arg ]

    where_clause       ::= "where" where_pred { "," [ lf ] where_pred }
    where_pred         ::= type ":" type

    //   Map<K, V> / Tuplet<3> / Grid<{ N * 2 }>
    generic_args       ::= "<" [ lf ] generic_arg { "," [ lf ] generic_arg } [ lf ] ">"
    generic_arg        ::= type | const_arg
    const_arg          ::= literal | "-" integer | block

    // =========================================================================
    // Types
    //   int / [Note] / Candidate? / Map<K, V> / function(int) -> int / This / T.Output
    //   Theory + Scored   (bounds)
    // =========================================================================

    type               ::= type_postfix { "+" [ lf ] type_postfix }
    type_postfix       ::= type_atom [ "?" ] | function_type
    type_atom          ::= path [ generic_args ] | "This" | "[" type "]" | "(" type ")"
    function_type      ::= "function" "(" [ lf ] [ types ] ")" "->" type_postfix
    types              ::= type [ list_sep [ types ] ]

    path               ::= identifier { "." identifier }

    // =========================================================================
    // Statements
    // =========================================================================

    block              ::= "{" [ lf ] [ statements ] "}"
    statements         ::= statement [ stmt_sep [ statements ] ]

    statement          ::= local_binding
                         | [ "const" ] function_def
                         | return_stmt
                         | "break"
                         | "continue"
                         | while_stmt
                         | for_stmt
                         | expr_stmt

    return_stmt        ::= "return" [ expr ]
    while_stmt         ::= "while" expr block
    for_stmt           ::= "for" identifier "in" expr block

    expr_stmt          ::= expr [ assign_op [ lf ] expr ]
    assign_op          ::= "=" | "+=" | "-=" | "*=" | "/="

    // =========================================================================
    // Expressions (binding tighter further down)
    // =========================================================================

    // A lambda binds the loosest: as the right operand of an operator, as in
    // `a + |x| x`, it needs parentheses.
    //   |x| x + 1      |a: int, b: int| a * b      || play(SONG)
    expr               ::= lambda | range
    lambda             ::= "|" [ lambda_params ] "|" expr | "||" expr
    lambda_params      ::= param { "," param }

    range              ::= or_expr [ ".." or_expr ]
    or_expr            ::= and_expr { "||" [ lf ] and_expr }
    and_expr           ::= equality { "&&" [ lf ] equality }
    equality           ::= relational [ equality_op [ lf ] relational ]
    equality_op        ::= "==" | "!="
    relational         ::= additive [ relational_op [ lf ] additive ]
    relational_op      ::= "<" | "<=" | ">" | ">="
    additive           ::= multiplicative { additive_op [ lf ] multiplicative }
    additive_op        ::= "+" | "-"
    // `/` between integers yields a rational (so note values and meters stay exact)
    multiplicative     ::= unary { multiplicative_op [ lf ] unary }
    multiplicative_op  ::= "*" | "/" | "%"
    unary              ::= unary_op unary | postfix
    unary_op           ::= "-" | "!"

    postfix            ::= primary { postfix_op }
    postfix_op         ::= "(" [ lf ] [ arguments ] ")"
                         | "." identifier
                         | "[" [ lf ] expr [ lf ] "]"
                         // explicit type arguments: parse::<int>("1") / Theory::<Strict>.init()
                         | "::" generic_args
    arguments          ::= argument [ list_sep [ arguments ] ]
    // named arguments: Instrument.soundfont("piano.sf2", program: 0)
    argument           ::= identifier ":" expr | expr

    primary            ::= literal
                         | identifier
                         | "this"
                         | "This"
                         | "(" [ lf ] expr [ lf ] ")"
                         | array_literal
                         | new_expr
                         | block
                         | if_expr
                         | match_expr
                         | chords_literal
                         | phrase_literal

    literal            ::= integer | real | string | tagged_literal | "true" | "false" | "none"

    // [1, 2, 3] / ["ja": "...", "de": "..."]; `[:]` is the empty map
    array_literal      ::= "[" [ lf ] [ array_body ] "]"
    array_body         ::= elements | map_entries | ":"
    elements           ::= expr [ list_sep [ elements ] ]
    map_entries        ::= map_entry [ list_sep [ map_entries ] ]
    map_entry          ::= expr ":" [ lf ] expr

    // new Song { tempo: 120, tracks: [...] }
    new_expr           ::= "new" path [ generic_args ] "{" [ lf ] [ field_inits ] "}"
    field_inits        ::= field_init [ list_sep [ field_inits ] ]
    field_init         ::= identifier ":" expr

    if_expr            ::= "if" expr block [ "else" else_branch ]
    else_branch        ::= block | if_expr

    match_expr         ::= "match" expr "{" [ lf ] [ match_arms ] "}"
    match_arms         ::= match_arm [ list_sep [ match_arms ] ]
    match_arm          ::= pattern "=>" expr

    pattern            ::= pattern_atom { "|" pattern_atom }
    pattern_atom       ::= literal
                         | "-" integer
                         | path [ "(" [ lf ] [ patterns ] ")" ]
    patterns           ::= pattern [ list_sep [ patterns ] ]

    // =========================================================================
    // Music notation
    // =========================================================================

    // ---- Context ------------------------------------------------------------
    //   in Cb major / in KEY    key (a constant works too)
    //   4/4                     meter (4/4 when omitted)
    //   over MAIN               chord progression (key and meter are inherited from it)
    //   octave 5                base octave of degree notation (4 when omitted)
    //
    //   chords in Cb major, 3/4 { ... }
    //   phrase over MAIN, octave 5 { ... }

    music_context      ::= context_item { "," context_item }
    context_item       ::= "in" key_spec | "over" path | meter | "octave" integer
    key_spec           ::= pitch_class identifier | path
    meter              ::= integer "/" integer

    // Note value: `:4` is a quarter note, `:2.` a dotted half note, `:1` a whole note.
    // When omitted, the previous note value carries over.
    duration           ::= ":" integer { "." }

    // ---- Chord progression --------------------------------------------------
    //   chords in Cb major, 4/4 {
    //       | Cb | Cbdim7 | !Bbm7 Eb | Dm7:2. Gaug7:4 |
    //       | ? | % |
    //   }
    //
    //   `|`  bar line. Chords within a bar split it evenly (or take explicit note values)
    //   `!`  exempts the transition into this chord from theory checks
    //   `?`  placeholder; reported as an error with candidates suggested by the theories
    //   `%`  repeats the previous bar

    chords_literal     ::= "chords" music_context "{" [ lf ] [ chord_rows ] "}"
    chord_rows         ::= chord_row [ lf [ chord_rows ] ]
    chord_row          ::= "|" { chord_measure "|" }
    chord_measure      ::= chord_item { chord_item } | "%"
    chord_item         ::= [ "!" ] chord_atom [ duration ]
    chord_atom         ::= chord_symbol | "?"

    // ---- Phrase -------------------------------------------------------------
    //   phrase over MAIN {
    //       | @mf Eb5:4 Gb5:8 Ab5 Bb5:2^ten | (3 Cb6:8 Bb5 Ab5) Gb5:2. |
    //       | r:4 [Cb5 Eb5 Gb5]:2.~ | [Cb5 Eb5 Gb5]:4 { MOTIF } |
    //       | 1:4 3 5 1' | b7, ?:2. |
    //   }
    //
    //   Eb5           pitch class + octave (C4 = middle C)
    //   1 b3 #4 5'    scale degree (relative to the key); `'` one octave up, `,` one down
    //   r             rest
    //   [ ]           chord (simultaneous notes)
    //   ~             tie to the next note
    //   ?             placeholder (suggests notes from the current chord and the theories)
    //   !             exempts this note from theory checks (an intentional avoid note, ...)
    //   ^ten ^stacc   articulation (this note only)
    //   @mf @96       dynamics (applies to the following notes; a name or a 0-127 velocity)
    //   (3 ...)       tuplet: `(3 ...)` is a triplet, `(5:4 ...)` fits 5 notes in the time of 4
    //   { expr }      embeds another phrase (`{ MOTIF.transpose(M2) }`, ...)

    phrase_literal     ::= "phrase" [ music_context ] "{" [ lf ] [ phrase_rows ] "}"
    phrase_rows        ::= phrase_row [ lf [ phrase_rows ] ]
    phrase_row         ::= "|" { phrase_measure "|" }
    phrase_measure     ::= phrase_item { phrase_item } | "%"
    phrase_item        ::= note_item | tuplet | dynamic | phrase_embed
    note_item          ::= [ "!" ] phrase_atom [ duration ] { articulation } [ "~" ]
    phrase_atom        ::= note_symbol | degree_symbol | "[" chord_note { chord_note } "]" | "?"
    chord_note         ::= note_symbol | degree_symbol
    tuplet             ::= "(" integer [ ":" integer ] phrase_item { phrase_item } ")"
    dynamic            ::= "@" ( identifier | integer )
    articulation       ::= "^" identifier
    phrase_embed       ::= "{" [ lf ] expr [ lf ] "}"

    // =========================================================================
    // Terminals
    // =========================================================================

    identifier         ::= r"[A-Za-z_][A-Za-z0-9_]*"
    integer            ::= r"[0-9]+"
    real               ::= r"[0-9]+\.[0-9]+"
    string             ::= r#""([^"\\]|\\.)*""#
    // key"Cb major" / chord"C#m7" / note"Eb5"
    tagged_literal     ::= r#"[A-Za-z_][A-Za-z0-9_]*"([^"\\]|\\.)*""#

    // The following four are approximations (see the module documentation)

    // pitch class: C / F# / Bb / Cbb
    pitch_class        ::= r"[A-G](#|b)*"
    // chord symbol: root (pitch class or degree) + body + (tensions) + /bass
    //   Cb / Cbdim7 / Bbm7 / #IVmM9 / bVII7 / C7(b9,#11) / C/E / G7sus4
    chord_symbol       ::= r"((#|b)*(VII|VI|IV|V|III|II|I)|[A-G](#|b)*)[^\s|:()/]*(\([^\s|)]*\))?(/[A-G](#|b)*)?"
    // note: pitch class + octave (C4 = middle C), or the rest r
    note_symbol        ::= r"[A-G](#|b)*-?[0-9]+|r"
    // degree: 1-7 with accidentals and the octave marks ' and ,
    degree_symbol      ::= r"(#|b)*[1-7]('|,)*"

    lf                 ::= r"(\r?\n)([ \t]*\r?\n)*"
}
