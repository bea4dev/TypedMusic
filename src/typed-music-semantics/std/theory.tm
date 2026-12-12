// std/theory: ready-made theories.

/// Flags chords whose root is not in the key. Only a warning: secondary dominants and
/// borrowed chords are common on purpose.
/// ---ja
/// ルートがキーにないコードを知らせます。セカンダリードミナントや借用和音は
/// 意図して使われることが多いので、警告にとどめます。
export const type InKey: ChordTheory {
    const static function init() -> This { new InKey {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        var violations: [Violation] = []
        if ctx.key.is_some() && step.chord.is_some() {
            let root = step.chord.unwrap().root
            if !ctx.key.unwrap().contains(root) {
                violations.push(new Violation {
                    message: new Text {
                        en: "the root is not in the key",
                        translations: ["ja": "ルートがキーに含まれていません"],
                    },
                    severity: Severity.Warning,
                })
            }
        }
        violations
    }
}

/// Flags melodic leaps wider than `semitones`.
/// ---ja
/// `semitones` より広い旋律の跳躍を知らせます。
export const type MaxLeap: PhraseTheory {
    semitones: int = 12

    const static function init() -> This { new MaxLeap {} }

    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation] {
        let previous = ctx.history.filter(|event| !event.notes.is_empty()).last()
        let current = step.notes.first()
        if previous.is_none() || current.is_none() {
            return []
        }
        let from = previous.unwrap().notes.first().unwrap().midi()
        let to = current.unwrap().midi()
        let leap = (to - from).abs()
        if leap > this.semitones {
            return [new Violation {
                message: new Text {
                    en: "the leap of {leap} semitones is wider than {limit}",
                    translations: ["ja": "{leap} 半音の跳躍は {limit} 半音より広すぎます"],
                }.arg("leap", leap).arg("limit", this.semitones),
            }]
        }
        []
    }
}
