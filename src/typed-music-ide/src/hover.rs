//! Hovers: what a name is (its signature and doc comment), and what a piece of music
//! notation means (the tones of a chord, where a note falls, how it sits on the chord).

use std::ops::Range;

use typed_music_diagnostics::Message;
use typed_music_parser::ast::{
    BindingKind, ChordAtom, ChordItem, ChordsLiteral, ContextItem, DynamicValue, Expression, MusicContext,
    MusicKind, NoteItem, PhraseAtom, PhraseLiteral, Tone, TypeDefinition, TypeMember,
};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::{FileId, NodeKey, Rational, SymbolId, SymbolKind, SyntaxRef, Type};

use crate::index::{Target, declaration_span};
use crate::music::{Key, Spelled, chord_root, literal_key, note_value_name, ordinal};
use crate::Ide;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverInfo {
    /// What the hover is about.
    pub span: Range<usize>,
    pub markdown: String,
}

/// A music literal, and the item in it under the cursor.
pub(crate) enum MusicLiteral<'ast> {
    Chords(&'ast ChordsLiteral<'ast, 'ast>),
    Phrase(&'ast PhraseLiteral<'ast, 'ast>),
}

impl<'ast> MusicLiteral<'ast> {
    pub fn span(&self) -> Range<usize> {
        match self {
            MusicLiteral::Chords(literal) => literal.span.clone(),
            MusicLiteral::Phrase(literal) => literal.span.clone(),
        }
    }

    pub fn context(&self) -> Option<&'ast MusicContext<'ast, 'ast>> {
        match self {
            MusicLiteral::Chords(literal) => literal.context.as_ref().ok(),
            MusicLiteral::Phrase(literal) => literal.context.as_ref(),
        }
    }
}

#[derive(Clone, Copy)]
enum Item<'ast> {
    Chord(&'ast ChordItem<'ast>),
    Note(&'ast NoteItem<'ast, 'ast>),
    Dynamic(&'ast typed_music_parser::ast::Dynamic<'ast>),
    Tuplet(&'ast typed_music_parser::ast::Tuplet<'ast, 'ast>),
}

fn code(text: &str) -> String {
    format!("```typedmusic\n{text}\n```")
}

/// Runs of whitespace as one space.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl<'a, 'ast> Ide<'a, 'ast> {
    pub fn hover(&self, file: FileId, offset: usize) -> Option<HoverInfo> {
        if let Some(hover) = self.music_hover(file, offset) {
            return Some(hover);
        }
        if let Some(reference) = self.index.at(file, offset) {
            return Some(HoverInfo {
                span: reference.span.clone(),
                markdown: self.describe(reference.target),
            });
        }
        let (key, ty) = self
            .analysis
            .bodies
            .expression_types
            .iter()
            .filter(|(key, _)| key.file == file && key.start <= offset && offset < key.end)
            .min_by_key(|(key, _)| key.end - key.start)?;
        Some(HoverInfo {
            span: key.start..key.end,
            markdown: code(&self.display(ty)),
        })
    }

    /// A target's signature and documentation, as markdown.
    pub fn describe(&self, target: Target) -> String {
        match target {
            Target::Local(local) => {
                let info = &self.analysis.bodies.locals[local.0 as usize];
                let word = if info.mutable { "var" } else { "let" };
                code(&format!("{word} {}: {}", info.name, self.display(&info.ty)))
            }
            Target::Module(file) => code(&format!("import \"{}\"", self.analysis.program.unit(file).module)),
            Target::Symbol(symbol) => {
                let mut text = code(&self.signature(symbol));
                let declared = self.analysis.table.symbol(symbol);
                if let Some(parent) = declared.parent
                    && self.analysis.table.symbol(parent).kind != SymbolKind::Module
                    && !matches!(declared.kind, SymbolKind::TypeParameter | SymbolKind::ConstParameter)
                {
                    let owner = self.display(&self.analysis.system().self_type(parent));
                    text.push_str("\n\n");
                    text.push_str(&self.say(Message::key("ide.in_type").arg("name", owner)));
                }
                let docs = self.doc_comment(declared.file, declaration_span(declared.syntax).start);
                if !docs.is_empty() {
                    text.push_str("\n\n---\n\n");
                    text.push_str(&docs);
                }
                text
            }
        }
    }

    /// The `///` comment right above a declaration that starts at `start`, in the reader's
    /// language when it has sections for several (see [`typed_music_semantics::docs`]).
    pub fn doc_comment(&self, file: FileId, start: usize) -> String {
        typed_music_semantics::docs::localize(&self.raw_doc_comment(file, start), self.catalog.language())
    }

    /// The `///` comment right above a declaration, every language in it.
    pub fn raw_doc_comment(&self, file: FileId, start: usize) -> String {
        let ast = &self.analysis.program.unit(file).ast;
        let source = ast.source();
        let mut lines: Vec<&str> = Vec::new();
        let mut boundary = source[..start].rfind('\n').map(|at| at + 1).unwrap_or(0);
        for comment in ast.comments().iter().rev() {
            if comment.span.end > boundary {
                continue;
            }
            let between = &source[comment.span.end..boundary];
            let line_start = source[..comment.span.start].rfind('\n').map(|at| at + 1).unwrap_or(0);
            let alone = source[line_start..comment.span.start].trim().is_empty();
            if !alone || between.trim() != "" || between.matches('\n').count() > 1 || !comment.text.starts_with("///") {
                break;
            }
            let text = &comment.text[3..];
            lines.push(text.strip_prefix(' ').unwrap_or(text).trim_end());
            boundary = line_start;
        }
        lines.reverse();
        lines.join("\n")
    }

    fn syntax_text(&self, file: FileId, span: Range<usize>) -> String {
        collapse(&self.text(file)[span])
    }

    /// How a symbol is declared, as source.
    pub fn signature(&self, symbol: SymbolId) -> String {
        let table = &self.analysis.table;
        let declared = table.symbol(symbol);
        let file = declared.file;
        match declared.syntax {
            SyntaxRef::Function(function) => {
                let Some(signature) = self.analysis.signatures.functions.get(&symbol) else {
                    return self.syntax_text(file, function.span.clone());
                };
                let mut text = String::new();
                if function.modifiers.const_keyword.is_some() {
                    text.push_str("const ");
                }
                if function.modifiers.static_keyword.is_some() {
                    text.push_str("static ");
                }
                text.push_str("function ");
                text.push_str(declared.name);
                if let Some(generics) = function.generic_params {
                    text.push_str(&self.syntax_text(file, generics.span.clone()));
                }
                let mut params: Vec<String> = Vec::new();
                if let Some(receiver) = signature.receiver {
                    params.push(match receiver {
                        typed_music_parser::ast::Mutability::Immutable => "let this".to_string(),
                        typed_music_parser::ast::Mutability::Mutable => "var this".to_string(),
                    });
                }
                let written = function.params.as_ref().map(|list| list.params).unwrap_or(&[]);
                for (index, param) in signature.params.iter().enumerate() {
                    let mut text = format!("{}: {}", param.name, self.display(&param.ty));
                    if let Some(Some(Ok(default))) = written.get(index).map(|param| param.default_value.as_ref()) {
                        text.push_str(" = ");
                        text.push_str(&self.syntax_text(file, default.span()));
                    }
                    params.push(text);
                }
                text.push('(');
                text.push_str(&params.join(", "));
                text.push(')');
                if signature.ret != Type::named(self.analysis.lang.unit) {
                    text.push_str(" -> ");
                    text.push_str(&self.display(&signature.ret));
                }
                if let Some(clause) = function.where_clause {
                    text.push(' ');
                    text.push_str(&self.syntax_text(file, clause.span.clone()));
                }
                text
            }
            SyntaxRef::Type(declaration) => {
                let header_end = match &declaration.definition {
                    TypeDefinition::Nominal { body: Some(body), .. } => body.span.start,
                    _ => declaration.span.end,
                };
                let mut text = self.syntax_text(file, declaration.span.start..header_end);
                if let TypeDefinition::Nominal { body: Some(body), .. } = &declaration.definition {
                    let fields: Vec<String> = body
                        .members
                        .iter()
                        .filter_map(|member| match member {
                            TypeMember::Field(field) => Some(format!("    {}", self.syntax_text(file, field.span.clone()))),
                            _ => None,
                        })
                        .collect();
                    if fields.is_empty() {
                        text.push_str(" { ... }");
                    } else {
                        text.push_str(" {\n");
                        text.push_str(&fields.join("\n"));
                        text.push_str("\n}");
                    }
                }
                text
            }
            SyntaxRef::Interface(declaration) => {
                let header_end = match &declaration.members {
                    Ok(members) => members.first().map(|member| match member {
                        typed_music_parser::ast::InterfaceMember::Function(function) => function.span.start,
                        typed_music_parser::ast::InterfaceMember::AssociatedType(associated) => associated.span.start,
                    }),
                    Err(()) => None,
                }
                .unwrap_or(declaration.span.end);
                let header = self.syntax_text(file, declaration.span.start..header_end);
                let header = header.trim_end_matches('{').trim_end().to_string();
                let members: Vec<String> = declared
                    .members
                    .iter()
                    .take(24)
                    .map(|member| format!("    {}", self.signature(*member)))
                    .collect();
                format!("{header} {{\n{}\n}}", members.join("\n"))
            }
            SyntaxRef::Enum(declaration) => {
                let header_end = declaration
                    .variants
                    .as_ref()
                    .ok()
                    .and_then(|variants| variants.first())
                    .map(|variant| variant.span.start)
                    .unwrap_or(declaration.span.end);
                let header = self.syntax_text(file, declaration.span.start..header_end);
                let header = header.trim_end_matches('{').trim_end().to_string();
                let variants: Vec<String> = declaration
                    .variants
                    .as_ref()
                    .map(|variants| variants.iter().map(|variant| format!("    {}", self.syntax_text(file, variant.span.clone()))).collect())
                    .unwrap_or_default();
                format!("{header} {{\n{}\n}}", variants.join("\n"))
            }
            SyntaxRef::Field(field) => {
                let ty = self
                    .analysis
                    .signatures
                    .fields
                    .get(&symbol)
                    .map(|ty| self.display(ty))
                    .unwrap_or_default();
                let mut text = format!("{}: {ty}", declared.name);
                if let Some(Ok(default)) = &field.default_value {
                    text.push_str(" = ");
                    text.push_str(&self.syntax_text(file, default.span()));
                }
                text
            }
            SyntaxRef::Const(binding) => {
                let mut text = String::from(match binding.kind.value {
                    BindingKind::Const => "const ",
                    BindingKind::Let => "let ",
                    BindingKind::Var => "var ",
                });
                match binding.music_kind.as_ref().map(|kind| kind.value) {
                    Some(MusicKind::Chords) => text.push_str("chords "),
                    Some(MusicKind::Phrase) => text.push_str("phrase "),
                    None => {}
                }
                text.push_str(declared.name);
                match (&binding.annotation, self.analysis.bodies.const_types.get(&symbol)) {
                    (Some(typed_music_parser::ast::BindingAnnotation::Theories(theories)), _) if !theories.is_empty() => {
                        let start = theories[0].span().start;
                        let end = theories[theories.len() - 1].span().end;
                        text.push_str(": ");
                        text.push_str(&self.syntax_text(file, start..end));
                    }
                    (_, Some(ty)) => {
                        text.push_str(": ");
                        text.push_str(&self.display(ty));
                    }
                    _ => {}
                }
                if let Ok(value) = &binding.value {
                    let value = &self.text(file)[value.span()];
                    if value.len() <= 60 && !value.contains('\n') {
                        text.push_str(" = ");
                        text.push_str(value);
                    }
                }
                text
            }
            SyntaxRef::Variant(variant) => {
                let owner = declared.parent.map(|parent| table.symbol(parent).name).unwrap_or_default();
                format!("{owner}.{}", self.syntax_text(file, variant.span.clone()))
            }
            SyntaxRef::AssociatedType(associated) => self.syntax_text(file, associated.span.clone()),
            SyntaxRef::GenericParam(_) | SyntaxRef::Module(_) => {
                let span = declaration_span(declared.syntax);
                match declared.kind {
                    SymbolKind::Module => format!("module {}", declared.name),
                    _ => self.syntax_text(file, span),
                }
            }
        }
    }

    // ---- music ------------------------------------------------------------------

    /// The innermost music literal around `offset`, and the item it is on.
    fn music_at(&self, file: FileId, offset: usize) -> Option<(MusicLiteral<'ast>, Option<Item<'ast>>)> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut literal: Option<MusicLiteral<'ast>> = None;
        let mut item: Option<(usize, Item<'ast>)> = None;
        let contains = |span: &Range<usize>| span.start <= offset && offset < span.end;
        walk(ast, &mut |node| match node {
            Node::Expression(Expression::Chords(chords)) if contains(&chords.span) => literal = Some(MusicLiteral::Chords(chords)),
            Node::Expression(Expression::Phrase(phrase)) if contains(&phrase.span) => literal = Some(MusicLiteral::Phrase(phrase)),
            Node::ChordItem(chord) if contains(&chord.span) => item = Some((chord.span.len(), Item::Chord(chord))),
            Node::NoteItem(note) if contains(&note.span) => item = Some((note.span.len(), Item::Note(note))),
            Node::Dynamic(dynamic) if contains(&dynamic.span) => item = Some((dynamic.span.len(), Item::Dynamic(dynamic))),
            Node::Tuplet(tuplet) if contains(&tuplet.count.span) => item = Some((tuplet.span.len(), Item::Tuplet(tuplet))),
            _ => {}
        });
        Some((literal?, item.map(|(_, item)| item)))
    }

    fn music_hover(&self, file: FileId, offset: usize) -> Option<HoverInfo> {
        let (literal, item) = self.music_at(file, offset)?;
        let item = item?;
        let key = literal_key(self.analysis, &self.resolver, file, literal.context());
        let layout = self.analysis.bodies.music.get(&NodeKey::new(file, &literal.span()));
        let mut lines: Vec<String> = Vec::new();

        let slot_info = |span: &Range<usize>, lines: &mut Vec<String>| {
            let layout = layout?;
            let slot = layout.slots.iter().find(|slot| &slot.span == span)?;
            let measure_start = layout
                .slots
                .iter()
                .filter(|other| other.measure == slot.measure)
                .map(|other| other.start)
                .min()
                .unwrap_or(slot.start);
            let beat_unit = Rational::new(1, layout.meter.1.max(1));
            let beat = (slot.start - measure_start) / beat_unit;
            let beat = format_number(beat.to_f64() + 1.0);
            lines.push(self.say(Message::key("ide.position").arg("bar", slot.measure + 1).arg("beat", beat)));
            lines.push(self.say(Message::key("ide.length").arg("length", self.length_text(slot.length))));
            Some(slot.start)
        };

        match item {
            Item::Chord(chord) => {
                let title = match &chord.chord {
                    Ok(ChordAtom::Symbol(symbol)) => symbol.text.value.to_string(),
                    Ok(ChordAtom::Placeholder(_)) => {
                        lines.push(self.say(Message::key("ide.placeholder_chord")));
                        "?".to_string()
                    }
                    Err(()) => return None,
                };
                if let Ok(ChordAtom::Symbol(symbol)) = &chord.chord {
                    lines.extend(self.chord_lines(symbol, key.as_ref()));
                }
                if chord.unchecked.is_some() {
                    lines.push(self.say(Message::key("ide.unchecked")));
                }
                slot_info(&chord.span, &mut lines);
                Some(HoverInfo {
                    span: chord.span.clone(),
                    markdown: format!("**{title}**\n\n{}", lines.join("  \n")),
                })
            }
            Item::Note(note) => {
                let octave = context_octave(literal.context()).unwrap_or(4);
                let title = match &note.atom {
                    Ok(PhraseAtom::Tone(tone)) => {
                        let (name, midi, pitch) = tone_pitch(tone, key.as_ref(), octave)?;
                        if let Tone::Degree(degree) = tone
                            && let Some(key) = &key
                        {
                            lines.push(self.say(
                                Message::key("ide.degree_note")
                                    .arg("degree", degree.degree)
                                    .arg("key", key_name(key))
                                    .arg("note", &name),
                            ));
                        }
                        lines.push(self.midi_line(midi));
                        if let Some(start) = slot_info(&note.span, &mut lines)
                            && let MusicLiteral::Phrase(phrase) = &literal
                        {
                            lines.extend(self.over_line(file, phrase, start, pitch, &name));
                        }
                        name
                    }
                    Ok(PhraseAtom::Chord { tones, .. }) => {
                        let names: Vec<String> = tones
                            .iter()
                            .filter_map(|tone| tone_pitch(tone, key.as_ref(), octave).map(|(name, _, _)| name))
                            .collect();
                        slot_info(&note.span, &mut lines);
                        format!("[{}]", names.join(" "))
                    }
                    Ok(PhraseAtom::Rest(_)) => {
                        slot_info(&note.span, &mut lines);
                        self.say(Message::key("ide.rest"))
                    }
                    Ok(PhraseAtom::Placeholder(_)) => {
                        lines.push(self.say(Message::key("ide.placeholder_note")));
                        slot_info(&note.span, &mut lines);
                        "?".to_string()
                    }
                    Err(()) => return None,
                };
                let articulations: Vec<&str> = note
                    .articulations
                    .iter()
                    .filter_map(|articulation| articulation.as_ref().ok().map(|name| name.value))
                    .collect();
                if !articulations.is_empty() {
                    lines.push(self.say(Message::key("ide.articulations").arg("names", articulations.join(", "))));
                }
                if note.tie.is_some() {
                    lines.push(self.say(Message::key("ide.tie")));
                }
                if note.unchecked.is_some() {
                    lines.push(self.say(Message::key("ide.unchecked")));
                }
                Some(HoverInfo {
                    span: note.span.clone(),
                    markdown: format!("**{title}**\n\n{}", lines.join("  \n")),
                })
            }
            Item::Dynamic(dynamic) => {
                let text = match &dynamic.value {
                    Ok(DynamicValue::Name(name)) => match typed_music_eval::music::dynamic_velocity(name.value) {
                        Some((velocity, None)) => {
                            self.say(Message::key("ide.dynamic").arg("name", name.value).arg("velocity", velocity))
                        }
                        Some((velocity, Some(after))) => self.say(
                            Message::key("ide.dynamic_once")
                                .arg("name", name.value)
                                .arg("velocity", velocity)
                                .arg("after", if after == 0 { "-".to_string() } else { after.to_string() }),
                        ),
                        None => return None,
                    },
                    Ok(DynamicValue::Velocity(value)) => self.say(Message::key("ide.velocity").arg("velocity", value.value)),
                    Err(()) => return None,
                };
                Some(HoverInfo {
                    span: dynamic.span.clone(),
                    markdown: text,
                })
            }
            Item::Tuplet(tuplet) => {
                let count: i64 = tuplet.count.value.parse().ok()?;
                let space = match &tuplet.in_time_of {
                    Some(Ok(space)) => space.value.parse().ok()?,
                    _ => typed_music_eval::music::default_tuplet_space(count),
                };
                Some(HoverInfo {
                    span: tuplet.count.span.clone(),
                    markdown: self.say(Message::key("ide.tuplet").arg("count", count).arg("space", space)),
                })
            }
        }
    }

    fn midi_line(&self, midi: i32) -> String {
        let hz = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
        self.say(Message::key("ide.note").arg("midi", midi).arg("hz", format!("{hz:.1}")))
    }

    fn length_text(&self, length: Rational) -> String {
        let fraction = length.to_string();
        match note_value_name(length.numerator(), length.denominator()) {
            Some(name) => format!("{fraction} ({})", self.say(Message::key(format!("ide.value_{name}")))),
            None => fraction,
        }
    }

    /// Tones, quality and degree of a chord symbol.
    pub(crate) fn chord_lines(&self, symbol: &typed_music_parser::ast::ChordSymbol, key: Option<&Key>) -> Vec<String> {
        let mut lines = Vec::new();
        let Some(root) = chord_root(&symbol.root, key) else {
            return lines;
        };
        match self.theory.tones(root, symbol) {
            Some(tones) => {
                let names: Vec<String> = tones.iter().map(|(_, pitch)| pitch.name()).collect();
                lines.push(self.say(Message::key("ide.tones").arg("tones", names.join(" "))));
                if let Some(quality) = self.theory.quality(symbol.body.value) {
                    lines.push(self.say(Message::key("ide.quality").arg("name", &quality.name)));
                }
            }
            None => lines.push(self.say(Message::key("ide.unknown_quality").arg("body", symbol.body.value))),
        }
        if let Some(bass) = &symbol.slash
            && let typed_music_parser::ast::ChordRoot::Pitch(pitch) = bass
        {
            lines.push(self.say(Message::key("ide.bass").arg("note", Spelled::of(pitch).name())));
        }
        if let Some(key) = key {
            match &symbol.root {
                typed_music_parser::ast::ChordRoot::Pitch(_) => {
                    let roman = self.theory.roman(key, root, symbol.body.value);
                    lines.push(self.say(Message::key("ide.in_key").arg("key", key_name(key)).arg("roman", roman)));
                }
                typed_music_parser::ast::ChordRoot::Degree(_) => {
                    let name = format!("{}{}", root.name(), symbol.body.value);
                    lines.push(self.say(Message::key("ide.degree_chord").arg("key", key_name(key)).arg("chord", name)));
                }
            }
        }
        lines
    }

    /// How a phrase note at `start` sits on the chord of the progression it is over.
    fn over_line(&self, file: FileId, phrase: &PhraseLiteral, start: Rational, pitch: Spelled, name: &str) -> Option<String> {
        let (chords, chords_file) = self.progression_of(file, phrase.context.as_ref()?)?;
        let layout = self.analysis.bodies.music.get(&NodeKey::new(chords_file, &chords.span))?;
        let slot = layout
            .slots
            .iter()
            .find(|slot| slot.start <= start && start < slot.start + slot.length)?;
        let item = chord_item_at(chords, &slot.span)?;
        let Ok(ChordAtom::Symbol(symbol)) = &item.chord else { return None };
        let key = literal_key(self.analysis, &self.resolver, chords_file, chords.context.as_ref().ok());
        let root = chord_root(&symbol.root, key.as_ref())?;
        let tones = self.theory.tones(root, symbol)?;
        let names: Vec<String> = tones.iter().map(|(_, tone)| tone.name()).collect();
        let chord = symbol.text.value.to_string();
        let found = tones.iter().find(|(_, tone)| tone.pitch_class() == pitch.pitch_class());
        Some(match found {
            Some((degree, _)) => {
                let role = if *degree == 1 {
                    self.say(Message::key("ide.root"))
                } else {
                    self.say(Message::key("ide.chord_degree").arg("degree", degree).arg("ordinal", ordinal(*degree)))
                };
                self.say(
                    Message::key("ide.chord_tone")
                        .arg("chord", chord)
                        .arg("tones", names.join(" "))
                        .arg("note", name)
                        .arg("role", role),
                )
            }
            None => self.say(
                Message::key("ide.non_chord_tone")
                    .arg("chord", chord)
                    .arg("tones", names.join(" "))
                    .arg("note", name),
            ),
        })
    }

    /// The `chords` literal a phrase is `over`, through the constant it names.
    pub(crate) fn progression_of(
        &self,
        file: FileId,
        context: &MusicContext<'ast, 'ast>,
    ) -> Option<(&'ast ChordsLiteral<'ast, 'ast>, FileId)> {
        for item in context.items.iter() {
            if let ContextItem::Over { progression: Ok(path), .. } = item {
                let segment = path.segments.last()?;
                let symbol = self.resolver.resolve(file, segment.value, segment.span.start)?;
                let declared = self.analysis.table.symbol(symbol);
                let SyntaxRef::Const(binding) = declared.syntax else { return None };
                if let Ok(Expression::Chords(literal)) = &binding.value {
                    return Some((literal, declared.file));
                }
            }
        }
        None
    }
}

fn chord_item_at<'ast>(literal: &'ast ChordsLiteral<'ast, 'ast>, span: &Range<usize>) -> Option<&'ast ChordItem<'ast>> {
    let rows = literal.rows.as_ref().ok()?;
    rows.iter()
        .flat_map(|row| row.measures.iter())
        .filter_map(|measure| match measure {
            typed_music_parser::ast::ChordMeasure::Chords { items, .. } => Some(items.iter()),
            _ => None,
        })
        .flatten()
        .find(|item| &item.span == span)
}

fn context_octave(context: Option<&MusicContext>) -> Option<i32> {
    context?.items.iter().find_map(|item| match item {
        ContextItem::Octave { octave: Ok(text), .. } => text.value.parse().ok(),
        _ => None,
    })
}

pub(crate) fn key_name(key: &Key) -> String {
    let mode = match key.scale {
        [0, 2, 4, 5, 7, 9, 11] => "major",
        [0, 2, 3, 5, 7, 8, 10] => "minor",
        [0, 2, 3, 5, 7, 9, 10] => "dorian",
        [0, 1, 3, 5, 7, 8, 10] => "phrygian",
        [0, 2, 4, 6, 7, 9, 11] => "lydian",
        [0, 2, 4, 5, 7, 9, 10] => "mixolydian",
        [0, 1, 3, 5, 6, 8, 10] => "locrian",
        [0, 2, 3, 5, 7, 8, 11] => "harmonic_minor",
        _ => "melodic_minor",
    };
    format!("{} {mode}", key.tonic.name())
}

/// A tone's name with its octave, MIDI number and pitch class.
fn tone_pitch(tone: &Tone, key: Option<&Key>, octave: i32) -> Option<(String, i32, Spelled)> {
    let natural = [0, 2, 4, 5, 7, 9, 11];
    match tone {
        Tone::Note(note) => {
            let pitch = Spelled::of(&note.pitch);
            let midi = (note.octave + 1) * 12 + natural[pitch.letter as usize] + pitch.accidental as i32;
            Some((format!("{}{}", pitch.name(), note.octave), midi, pitch))
        }
        Tone::Degree(degree) => {
            let key = key?;
            let octave = octave + degree.octave_shift as i32;
            let tonic_midi = (octave + 1) * 12 + natural[key.tonic.letter as usize] + key.tonic.accidental as i32;
            let index = (degree.degree.clamp(1, 7) - 1) as usize;
            let midi = tonic_midi + key.scale[index] + degree.accidental as i32;
            let pitch = key.degree(degree.degree, degree.accidental);
            let written_octave = (midi - natural[pitch.letter as usize] - pitch.accidental as i32) / 12 - 1;
            Some((format!("{}{written_octave}", pitch.name()), midi, pitch))
        }
    }
}

fn format_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}
