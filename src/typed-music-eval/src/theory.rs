//! Running the theories of `const chords X: Theory = ...` / `const phrase X: Theory = ...`,
//! and suggesting what to write in place of each `?`.
//!
//! Every chord of a progression (every note of a phrase) is shown to every theory's
//! `check`, with the music around it as context; each `Violation` becomes a diagnostic,
//! an error or a warning as the theory says. A chord written with `!` is not checked.
//!
//! A `?` has no sound, so it is an error. Its candidates come from every theory's
//! `suggest`, or, when none suggests anything, from the key (or the chords used
//! elsewhere). A candidate any theory rejects with an error is dropped -- at the `?` and
//! at the chord after it -- and the rest are ranked by their points: the sum of the
//! `Reason`s every theory's `score` gives, less [`WARNING_POINTS`] for each warning. Each
//! candidate is a fix -- the text that replaces `?` -- carrying its points and reasons,
//! so an editor can show why one candidate comes before another.

use std::ops::Range;

use typed_music_diagnostics::{Fix, Localized, Message, Points, Reason, Severity};
use typed_music_parser::ast::{Binding, BindingAnnotation, Theory};
use typed_music_semantics::types::Substitution;
use typed_music_semantics::{FileId, ResolvedTheory, SymbolId};

use crate::error::{EvalError, EvalErrorKind};
use crate::interp::{Flow, Frame, Interp, R};
use crate::music::{ChordEventData, ChordsValue, NoteEventData, NoteValue, Pitch, PhraseValue};
use crate::value::{Source, Value};

/// A theory, made.
struct Made<'ast> {
    value: Value<'ast>,
    name: String,
    span: Range<usize>,
    /// Stopped after failing.
    broken: bool,
}

/// The interface methods a theory is called through.
struct Methods {
    check: SymbolId,
    score: SymbolId,
    suggest: SymbolId,
}

/// What a warning costs a candidate.
pub const WARNING_POINTS: f64 = 0.5;

/// A candidate for a `?`, with how well it did and why.
struct Candidate {
    text: String,
    score: f64,
    reasons: Vec<Reason>,
}

impl<'a, 'ast> Interp<'a, 'ast> {
    /// Checks one constant against its theories; reports `?`s with candidates.
    pub(crate) fn check_music_constant(
        &mut self,
        constant: SymbolId,
        binding: &'ast Binding<'ast, 'ast>,
        theories: &[ResolvedTheory],
        candidates: usize,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, ()> {
        let file = self.a.table.symbol(constant).file;
        let span = self.a.table.symbol(constant).span.clone();
        let value = self.constant(constant, file, &span)?;
        let made = self.make_theories(file, binding, theories, errors)?;
        // `?`s written elsewhere (in an embedded phrase) are reported where they are written
        let own = match &binding.value {
            Ok(expression) => Source {
                file,
                span: expression.span(),
            },
            Err(()) => return Ok(()),
        };
        let mut found = Vec::new();
        let result = match value {
            Value::Chords(chords) => self.check_chords(&chords, made, candidates, &own, &mut found),
            Value::Phrase(phrase) => self.check_phrase(&phrase, made, candidates, &own, &mut found),
            _ => Ok(()),
        };
        // a repeated bar (`%`) repeats what is found in it
        for error in found {
            if !errors.contains(&error) {
                errors.push(error);
            }
        }
        result
    }

    fn make_theories(
        &mut self,
        file: FileId,
        binding: &'ast Binding<'ast, 'ast>,
        theories: &[ResolvedTheory],
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, Vec<Made<'ast>>> {
        let written: &[Theory] = match &binding.annotation {
            Some(BindingAnnotation::Theories(theories)) => theories,
            _ => &[],
        };
        let mut made = Vec::new();
        for theory in theories {
            let name = self.a.display(&theory.ty);
            let result = if theory.by_init {
                match self.a.table.member(theory.interface, "init") {
                    Some(init) => self
                        .invoke(
                            init,
                            Substitution::default().with_this(theory.ty.clone()),
                            None,
                            Vec::new(),
                            (file, theory.span.clone()),
                        )
                        .map(|(value, _)| value),
                    None => self.fail(EvalErrorKind::NotEvaluable, file, &theory.span),
                }
            } else {
                let mut frame = Frame::new(file);
                match written.iter().find(|written| written.span() == theory.span) {
                    Some(Theory::New(new)) => self.new_value(&mut frame, new),
                    Some(Theory::Expression(expression)) => match &expression.inner {
                        Ok(inner) => self.expression(&mut frame, inner),
                        Err(()) => self.fail(EvalErrorKind::NotEvaluable, file, &theory.span),
                    },
                    _ => self.fail(EvalErrorKind::NotEvaluable, file, &theory.span),
                }
            };
            match result {
                Ok(value) => made.push(Made {
                    value,
                    name,
                    span: theory.span.clone(),
                    broken: false,
                }),
                Err(Flow::Error(error)) if !error.kind.is_silent() => errors.push(*error),
                Err(other) => return Err(other),
            }
        }
        Ok(made)
    }

    fn methods(&self, interface: SymbolId) -> Option<Methods> {
        let table = &self.a.table;
        Some(Methods {
            check: table.member(interface, "check")?,
            score: table.member(interface, "score")?,
            suggest: table.member(interface, "suggest")?,
        })
    }

    /// Calls a theory method; a failure inside the theory is reported once, pointing at
    /// the theory, and the theory is not asked again.
    fn ask(
        &mut self,
        theory: &mut Made<'ast>,
        method: SymbolId,
        args: Vec<Value<'ast>>,
        file: FileId,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, Option<Value<'ast>>> {
        if theory.broken {
            return Ok(None);
        }
        let site = (file, theory.span.clone());
        let ty = self.runtime_type(&theory.value);
        let substitution = Substitution::default().with_this(ty);
        match self.invoke(method, substitution, Some(theory.value.clone()), args, site) {
            Ok((value, _)) => Ok(Some(value)),
            Err(Flow::Error(error)) if !error.kind.is_silent() => {
                theory.broken = true;
                let mut error = *error;
                error.labels.push((
                    file,
                    theory.span.clone(),
                    Message::key("evaluation.theory_failed").arg("theory", &theory.name),
                ));
                errors.push(error);
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    /// `[Violation]` as `(message, severity)` pairs.
    fn violations(&self, value: &Value<'ast>) -> Vec<(Localized, Severity)> {
        let warning = self.a.table.member(self.std.severity, "Warning");
        value
            .as_array()
            .unwrap_or(&[])
            .iter()
            .map(|violation| {
                let message = self
                    .field(violation, "message")
                    .and_then(|message| self.localized(message))
                    .unwrap_or_default();
                let severity = match self.field(violation, "severity") {
                    Some(Value::Enum(severity)) if Some(severity.variant) == warning => Severity::Warning,
                    _ => Severity::Error,
                };
                (message, severity)
            })
            .collect()
    }

    fn report_violations(
        &self,
        theory: &Made<'ast>,
        found: Vec<(Localized, Severity)>,
        at: &Option<Source>,
        file: FileId,
        errors: &mut Vec<EvalError>,
    ) {
        for (message, severity) in found {
            let (event_file, span) = match at {
                Some(source) => (source.file, source.span.clone()),
                None => (file, theory.span.clone()),
            };
            let mut error = EvalError::new(
                EvalErrorKind::TheoryViolation {
                    theory: theory.name.clone(),
                    message,
                    severity,
                },
                event_file,
                span,
            );
            error.labels.push((
                file,
                theory.span.clone(),
                Message::key("evaluation.checked_by").arg("theory", &theory.name),
            ));
            errors.push(error);
        }
    }

    // ---- progressions -----------------------------------------------------------

    fn chord_context(&mut self, chords: &ChordsValue<'ast>, events: &[Value<'ast>], index: usize) -> R<'ast, Value<'ast>> {
        self.make_struct(
            self.std.chord_context,
            vec![
                ("key", Value::optional(chords.key.map(Value::Key))),
                ("meter", Value::Meter(chords.meter.0, chords.meter.1)),
                ("history", Value::array(events[..index].to_vec())),
                ("upcoming", Value::array(events[index + 1..].to_vec())),
            ],
            None,
        )
    }

    fn check_chords(
        &mut self,
        chords: &ChordsValue<'ast>,
        mut theories: Vec<Made<'ast>>,
        candidates: usize,
        own: &Source,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, ()> {
        let file = chords.source.as_ref().map(|source| source.file).unwrap_or(FileId(0));
        let methods = self.methods(self.a.lang.chord_theory);
        let mut events = Vec::with_capacity(chords.events.len());
        for event in &chords.events {
            events.push(self.chord_event_value(event)?);
        }

        if let Some(methods) = &methods {
            for (index, event) in chords.events.iter().enumerate() {
                if event.unchecked || event.chord.is_none() {
                    continue;
                }
                let context = self.chord_context(chords, &events, index)?;
                for theory in &mut theories {
                    let args = vec![context.clone(), events[index].clone()];
                    if let Some(result) = self.ask(theory, methods.check, args, file, errors)? {
                        let found = self.violations(&result);
                        self.report_violations(theory, found, &event.source, file, errors);
                    }
                }
            }
        }

        let mut reported: Vec<&Source> = Vec::new();
        for (index, event) in chords.events.iter().enumerate() {
            let Some(placeholder) = &event.placeholder else { continue };
            if !within(placeholder, own) || reported.contains(&placeholder) {
                continue;
            }
            reported.push(placeholder);
            let ranked = match &methods {
                Some(methods) => self.chord_candidates(chords, &events, index, &mut theories, methods, errors)?,
                None => Vec::new(),
            };
            let ranked: Vec<Candidate> = ranked.into_iter().take(candidates).collect();
            errors.push(placeholder_error(
                EvalErrorKind::ChordPlaceholder {
                    candidates: ranked.iter().map(|candidate| candidate.text.clone()).collect(),
                },
                placeholder,
                &ranked,
            ));
        }
        Ok(())
    }

    fn chord_candidates(
        &mut self,
        chords: &ChordsValue<'ast>,
        events: &[Value<'ast>],
        index: usize,
        theories: &mut [Made<'ast>],
        methods: &Methods,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, Vec<Candidate>> {
        let file = chords.source.as_ref().map(|source| source.file).unwrap_or(FileId(0));
        let context = self.chord_context(chords, events, index)?;

        let mut proposed: Vec<Value<'ast>> = Vec::new();
        for theory in theories.iter_mut() {
            if let Some(suggested) = self.ask(theory, methods.suggest, vec![context.clone()], file, errors)? {
                proposed.extend(suggested.as_array().unwrap_or(&[]).iter().cloned());
            }
        }
        if proposed.is_empty() {
            proposed = self.default_chords(chords, file)?;
        }

        let mut seen: Vec<String> = Vec::new();
        let mut ranked = Vec::new();
        for chord in proposed {
            let text = self.chord_text(&chord);
            if text.is_empty() || seen.contains(&text) {
                continue;
            }
            seen.push(text.clone());

            let mut data = chords.events[index].clone();
            data.chord = Some(chord.clone());
            data.placeholder = None;
            let event = self.chord_event_value(&data)?;
            let mut trial = events.to_vec();
            trial[index] = event.clone();

            let Some((score, reasons)) = self.judge(theories, methods, file, &trial, index, errors, |interp, trial, at| {
                interp.chord_context(chords, trial, at)
            })?
            else {
                continue;
            };
            // the chord after the `?` must still be acceptable
            let next = index + 1;
            let next_ok = match chords.events.get(next) {
                Some(after) if !after.unchecked && after.chord.is_some() => self
                    .judge(theories, methods, file, &trial, next, errors, |interp, trial, at| {
                        interp.chord_context(chords, trial, at)
                    })?
                    .is_some(),
                _ => true,
            };
            if next_ok {
                ranked.push(Candidate { text, score, reasons });
            }
        }
        ranked.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        Ok(ranked)
    }

    /// Whether every theory accepts `events[at]` (no errors), and if so its points and
    /// the reasons for them: what each theory's `score` says, and a deduction for each
    /// warning.
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        theories: &mut [Made<'ast>],
        methods: &Methods,
        file: FileId,
        events: &[Value<'ast>],
        at: usize,
        errors: &mut Vec<EvalError>,
        context: impl Fn(&mut Self, &[Value<'ast>], usize) -> R<'ast, Value<'ast>>,
    ) -> R<'ast, Option<(f64, Vec<Reason>)>> {
        let context = context(self, events, at)?;
        let mut total = 0.0;
        let mut reasons = Vec::new();
        for theory in theories.iter_mut() {
            let args = vec![context.clone(), events[at].clone()];
            if let Some(result) = self.ask(theory, methods.check, args, file, errors)? {
                for (message, severity) in self.violations(&result) {
                    match severity {
                        Severity::Error => return Ok(None),
                        Severity::Warning => {
                            total -= WARNING_POINTS;
                            reasons.push(Reason {
                                points: Points::from_f64(-WARNING_POINTS),
                                theory: theory.name.clone(),
                                message: Message::text(&message),
                            });
                        }
                    }
                }
            }
            let args = vec![context.clone(), events[at].clone()];
            if let Some(given) = self.ask(theory, methods.score, args, file, errors)? {
                for reason in given.as_array().unwrap_or(&[]) {
                    let points = self.field(reason, "points").and_then(Value::as_real).unwrap_or(0.0);
                    if !points.is_finite() {
                        continue;
                    }
                    let message = self
                        .field(reason, "message")
                        .and_then(|message| self.localized(message))
                        .unwrap_or_default();
                    total += points;
                    reasons.push(Reason {
                        points: Points::from_f64(points),
                        theory: theory.name.clone(),
                        message: Message::text(&message),
                    });
                }
            }
        }
        // the biggest reasons first
        reasons.sort_by_key(|reason| std::cmp::Reverse(reason.points.0.abs()));
        Ok(Some((total, reasons)))
    }

    /// Chords to try when no theory suggests any: the triads and then the seventh chords
    /// of the key, or else the chords the progression already uses.
    fn default_chords(&mut self, chords: &ChordsValue<'ast>, file: FileId) -> R<'ast, Vec<Value<'ast>>> {
        let Some(key) = chords.key else {
            return Ok(chords.events.iter().filter_map(|event| event.chord.clone()).collect());
        };
        let span = chords.source.as_ref().map(|source| source.span.clone()).unwrap_or(0..0);
        let qualities = self.qualities_in(file, &span)?;
        let mut out = Vec::new();
        for size in [3usize, 4] {
            for degree in 1..=7i64 {
                let root = key.degree(degree);
                let tones: Vec<i64> = (0..size as i64)
                    .map(|step| (key.degree(degree + 2 * step).semitone() - root.semitone()).rem_euclid(12))
                    .collect();
                let found = qualities.iter().find(|(intervals, _, _)| {
                    intervals.len() == size && intervals.iter().map(|semitones| semitones.rem_euclid(12)).eq(tones.iter().copied())
                });
                if let Some((_, spelling, quality)) = found {
                    let symbol = format!("{}{}", root.name(), spelling);
                    out.push(self.make_struct(
                        self.std.chord,
                        vec![
                            ("root", Value::PitchClass(root)),
                            ("quality", quality.clone()),
                            ("tensions", Value::array(Vec::new())),
                            ("bass", Value::None),
                            ("symbol", Value::string(symbol)),
                        ],
                        None,
                    )?);
                }
            }
        }
        Ok(out)
    }

    /// The qualities a file sees, as (semitones above the root, first spelling, value).
    fn qualities_in(&mut self, file: FileId, span: &Range<usize>) -> R<'ast, Vec<(Vec<i64>, String, Value<'ast>)>> {
        let qualities = self.qualities(file, span)?;
        let mut out = Vec::new();
        for quality in qualities.iter() {
            let intervals: Vec<i64> = self
                .field(&quality.value, "intervals")
                .and_then(Value::as_array)
                .unwrap_or(&[])
                .iter()
                .filter_map(|interval| self.interval_parts(interval).map(|(_, semitones)| semitones))
                .collect();
            let spelling = quality.symbols.first().cloned().unwrap_or_default();
            out.push((intervals, spelling, quality.value.clone()));
        }
        Ok(out)
    }

    fn chord_text(&self, chord: &Value<'ast>) -> String {
        if let Some(symbol) = self.field(chord, "symbol").and_then(Value::as_str)
            && !symbol.is_empty()
        {
            return symbol.to_string();
        }
        let root = match self.field(chord, "root") {
            Some(Value::PitchClass(root)) => root.name(),
            _ => return String::new(),
        };
        let spelling = self
            .field(chord, "quality")
            .and_then(|quality| self.field(quality, "symbols"))
            .and_then(Value::as_array)
            .and_then(|symbols| symbols.first())
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let bass = match self.field(chord, "bass") {
            Some(Value::PitchClass(bass)) => format!("/{}", bass.name()),
            _ => String::new(),
        };
        format!("{root}{spelling}{bass}")
    }

    // ---- phrases --------------------------------------------------------------------

    fn phrase_context(&mut self, phrase: &PhraseValue<'ast>, events: &[Value<'ast>], index: usize, start: typed_music_semantics::Rational) -> R<'ast, Value<'ast>> {
        let chord = match &phrase.over {
            Some(over) => match chord_at(over, start) {
                Some(event) => self.chord_event_value(event)?,
                None => Value::None,
            },
            None => Value::None,
        };
        self.make_struct(
            self.std.phrase_context,
            vec![
                ("key", Value::optional(phrase.key.map(Value::Key))),
                ("meter", Value::Meter(phrase.meter.0, phrase.meter.1)),
                ("chord", chord),
                ("history", Value::array(events[..index].to_vec())),
                ("upcoming", Value::array(events[index + 1..].to_vec())),
            ],
            None,
        )
    }

    fn check_phrase(
        &mut self,
        phrase: &PhraseValue<'ast>,
        mut theories: Vec<Made<'ast>>,
        candidates: usize,
        own: &Source,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, ()> {
        let file = phrase.source.as_ref().map(|source| source.file).unwrap_or(FileId(0));
        let methods = self.methods(self.a.lang.phrase_theory);
        let mut events = Vec::with_capacity(phrase.events.len());
        for event in &phrase.events {
            events.push(self.note_event_value(event)?);
        }

        if let Some(methods) = &methods {
            for (index, event) in phrase.events.iter().enumerate() {
                if event.unchecked || event.placeholder {
                    continue;
                }
                let context = self.phrase_context(phrase, &events, index, event.start)?;
                for theory in &mut theories {
                    let args = vec![context.clone(), events[index].clone()];
                    if let Some(result) = self.ask(theory, methods.check, args, file, errors)? {
                        let found = self.violations(&result);
                        self.report_violations(theory, found, &event.source, file, errors);
                    }
                }
            }
        }

        let mut reported: Vec<&Source> = Vec::new();
        for (index, event) in phrase.events.iter().enumerate() {
            let Some(placeholder) = &event.placeholder_source else { continue };
            if !within(placeholder, own) || reported.contains(&placeholder) {
                continue;
            }
            reported.push(placeholder);
            let ranked = match &methods {
                Some(methods) => self.note_candidates(phrase, &events, index, &mut theories, methods, errors)?,
                None => Vec::new(),
            };
            let ranked: Vec<Candidate> = ranked.into_iter().take(candidates).collect();
            errors.push(placeholder_error(
                EvalErrorKind::NotePlaceholder {
                    candidates: ranked.iter().map(|candidate| candidate.text.clone()).collect(),
                },
                placeholder,
                &ranked,
            ));
        }
        Ok(())
    }

    fn note_candidates(
        &mut self,
        phrase: &PhraseValue<'ast>,
        events: &[Value<'ast>],
        index: usize,
        theories: &mut [Made<'ast>],
        methods: &Methods,
        errors: &mut Vec<EvalError>,
    ) -> R<'ast, Vec<Candidate>> {
        let file = phrase.source.as_ref().map(|source| source.file).unwrap_or(FileId(0));
        let event = &phrase.events[index];
        let context = self.phrase_context(phrase, events, index, event.start)?;

        let mut proposed: Vec<NoteValue> = Vec::new();
        for theory in theories.iter_mut() {
            if let Some(suggested) = self.ask(theory, methods.suggest, vec![context.clone()], file, errors)? {
                proposed.extend(suggested.as_array().unwrap_or(&[]).iter().filter_map(|note| match note {
                    Value::Note(note) => Some(*note),
                    _ => None,
                }));
            }
        }
        if proposed.is_empty() {
            proposed = self.default_notes(phrase, index);
        }

        let mut seen: Vec<i64> = Vec::new();
        let mut ranked = Vec::new();
        for note in proposed {
            if seen.contains(&note.midi()) {
                continue;
            }
            seen.push(note.midi());
            let data = NoteEventData {
                notes: vec![note],
                placeholder: false,
                placeholder_source: None,
                ..event.clone()
            };
            let mut trial = events.to_vec();
            trial[index] = self.note_event_value(&data)?;
            let start = event.start;
            let Some((score, reasons)) = self.judge(theories, methods, file, &trial, index, errors, |interp, trial, at| {
                interp.phrase_context(phrase, trial, at, start)
            })?
            else {
                continue;
            };
            let next = index + 1;
            let next_ok = match phrase.events.get(next) {
                Some(after) if !after.unchecked && !after.placeholder => {
                    let start = after.start;
                    self.judge(theories, methods, file, &trial, next, errors, |interp, trial, at| {
                        interp.phrase_context(phrase, trial, at, start)
                    })?
                    .is_some()
                }
                _ => true,
            };
            if next_ok {
                ranked.push(Candidate {
                    text: note.name(),
                    score,
                    reasons,
                });
            }
        }
        ranked.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        Ok(ranked)
    }

    /// Notes to try when no theory suggests any: the tones of the chord sounding there,
    /// or else of the key's scale, each in the octave nearest the note before. Nearest
    /// first.
    fn default_notes(&self, phrase: &PhraseValue<'ast>, index: usize) -> Vec<NoteValue> {
        let event = &phrase.events[index];
        let reference = phrase.events[..index]
            .iter()
            .rev()
            .find_map(|event| event.notes.first().copied())
            .or_else(|| phrase.events[index + 1..].iter().find_map(|event| event.notes.first().copied()))
            .map(NoteValue::midi)
            .unwrap_or(67);

        let mut pitches: Vec<Pitch> = phrase
            .over
            .as_ref()
            .and_then(|over| chord_at(over, event.start))
            .and_then(|event| event.chord.as_ref())
            .map(|chord| self.chord_tones(chord))
            .unwrap_or_default();
        if pitches.is_empty()
            && let Some(key) = phrase.key
        {
            pitches = (1..=7).map(|degree| key.degree(degree)).collect();
        }

        let mut notes: Vec<NoteValue> = Vec::new();
        for pitch in pitches {
            // the octave that puts it nearest the reference, and the ones around it
            for shift in [-12, 0, 12] {
                let base = pitch.at(4).midi();
                let octave = 4 + ((reference + shift - base) as f64 / 12.0).round() as i64;
                if (0..=8).contains(&octave) {
                    let note = pitch.at(octave);
                    if (note.midi() - reference).abs() <= 12 {
                        notes.push(note);
                    }
                }
            }
        }
        notes.sort_by_key(|note| ((note.midi() - reference).abs(), note.midi()));
        notes.dedup_by_key(|note| note.midi());
        notes
    }
}

fn within(inner: &Source, outer: &Source) -> bool {
    inner.file == outer.file && outer.span.start <= inner.span.start && inner.span.end <= outer.span.end
}

/// The chord sounding at a position of a progression.
fn chord_at<'v, 'ast>(chords: &'v ChordsValue<'ast>, position: typed_music_semantics::Rational) -> Option<&'v ChordEventData<'ast>> {
    chords
        .events
        .iter()
        .find(|event| event.start <= position && position < event.start + event.length)
}

fn placeholder_error(kind: EvalErrorKind, placeholder: &Source, ranked: &[Candidate]) -> EvalError {
    let mut error = EvalError::new(kind, placeholder.file, placeholder.span.clone());
    // points mean something only when some theory gave reasons for them
    let scored = ranked.iter().any(|candidate| !candidate.reasons.is_empty());
    for candidate in ranked {
        let score = Points::from_f64(candidate.score);
        let fix = if scored {
            Fix::replace(
                Message::key("evaluation.fix_replace_placeholder_scored")
                    .arg("text", &candidate.text)
                    .arg("points", score),
                placeholder.file.0,
                placeholder.span.clone(),
                candidate.text.clone(),
            )
            .scored(score, candidate.reasons.clone())
        } else {
            Fix::replace(
                Message::key("evaluation.fix_replace_placeholder").arg("text", &candidate.text),
                placeholder.file.0,
                placeholder.span.clone(),
                candidate.text.clone(),
            )
        };
        error.fixes.push(fix);
    }
    error
}
