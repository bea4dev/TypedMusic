// std/chord: the common chord qualities.
//
// A chord symbol body (`m7` in `Dm7`) is matched against the `symbols` of the
// `ChordQuality` constants in scope; these are always in scope.

import * from "std/interval"

export const Major = new ChordQuality { symbols: ["", "M", "maj"], intervals: [P1, M3, P5] }
export const Minor = new ChordQuality { symbols: ["m", "min", "-"], intervals: [P1, m3, P5] }
export const Diminished = new ChordQuality { symbols: ["dim", "o"], intervals: [P1, m3, d5] }
export const Augmented = new ChordQuality { symbols: ["aug", "+"], intervals: [P1, M3, A5] }
export const Suspended2 = new ChordQuality { symbols: ["sus2"], intervals: [P1, M2, P5] }
export const Suspended4 = new ChordQuality { symbols: ["sus4", "sus"], intervals: [P1, P4, P5] }
export const Sixth = new ChordQuality { symbols: ["6"], intervals: [P1, M3, P5, M6] }
export const MinorSixth = new ChordQuality { symbols: ["m6"], intervals: [P1, m3, P5, M6] }
export const SixNine = new ChordQuality { symbols: ["6/9", "69"], intervals: [P1, M3, P5, M6, M9] }
export const Dominant7 = new ChordQuality { symbols: ["7"], intervals: [P1, M3, P5, m7] }
export const Major7 = new ChordQuality { symbols: ["M7", "maj7"], intervals: [P1, M3, P5, M7] }
export const Minor7 = new ChordQuality { symbols: ["m7", "min7", "-7"], intervals: [P1, m3, P5, m7] }
export const MinorMajor7 = new ChordQuality { symbols: ["mM7", "mmaj7"], intervals: [P1, m3, P5, M7] }
export const HalfDiminished7 = new ChordQuality { symbols: ["m7b5", "ø"], intervals: [P1, m3, d5, m7] }
export const Diminished7 = new ChordQuality { symbols: ["dim7", "o7"], intervals: [P1, m3, d5, d7] }
export const Augmented7 = new ChordQuality { symbols: ["aug7", "+7"], intervals: [P1, M3, A5, m7] }
export const Dominant7Sus4 = new ChordQuality { symbols: ["7sus4"], intervals: [P1, P4, P5, m7] }
export const Dominant9 = new ChordQuality { symbols: ["9"], intervals: [P1, M3, P5, m7, M9] }
export const Major9 = new ChordQuality { symbols: ["M9", "maj9"], intervals: [P1, M3, P5, M7, M9] }
export const Minor9 = new ChordQuality { symbols: ["m9", "min9"], intervals: [P1, m3, P5, m7, M9] }
export const MinorMajor9 = new ChordQuality { symbols: ["mM9", "mmaj9"], intervals: [P1, m3, P5, M7, M9] }
export const Dominant11 = new ChordQuality { symbols: ["11"], intervals: [P1, M3, P5, m7, M9, P11] }
export const Minor11 = new ChordQuality { symbols: ["m11"], intervals: [P1, m3, P5, m7, M9, P11] }
export const Dominant13 = new ChordQuality { symbols: ["13"], intervals: [P1, M3, P5, m7, M9, M13] }
export const Add9 = new ChordQuality { symbols: ["add9"], intervals: [P1, M3, P5, M9] }
export const Power = new ChordQuality { symbols: ["5"], intervals: [P1, P5] }

// ---- suspended, altered and extended -------------------------------------------
//
// The colours of modern pop and future bass: suspensions with sevenths, the altered
// dominants (b9, #9, #5, b13) and the Lydian thirteenth.

/// Augmented major seventh (`M7#5`): a major seventh chord whose fifth is raised. Floats
/// like `aug` but keeps the shimmer of the major seventh.
/// ---ja
/// オーギュメント・メジャーセブンス (`M7#5`)。メジャーセブンスの 5 度を半音上げた和音。
/// aug の浮遊感に、M7 のきらめきが残ります。
export const AugmentedMajor7 = new ChordQuality { symbols: ["M7#5", "maj7#5", "+M7"], intervals: [P1, M3, A5, M7] }

/// Minor add nine (`madd9`): a minor triad with the ninth and no seventh.
/// ---ja
/// マイナー・アドナインス (`madd9`)。7 度を入れずに 9 度を足したマイナートライアド。
export const MinorAdd9 = new ChordQuality { symbols: ["madd9"], intervals: [P1, m3, P5, M9] }

/// Major seventh, suspended second (`M7sus2`): the third gives way to the ninth. Open and
/// bright, neither major nor minor.
/// ---ja
/// メジャーセブンス・サスツー (`M7sus2`)。3 度の代わりに 2 度。開いて明るく、長調とも短調とも
/// 決まらない響きです。
export const Major7Sus2 = new ChordQuality { symbols: ["M7sus2", "maj7sus2"], intervals: [P1, M2, P5, M7] }

/// Dominant seventh, suspended second (`7sus2`).
/// ---ja
/// セブンス・サスツー (`7sus2`)。
export const Dominant7Sus2 = new ChordQuality { symbols: ["7sus2"], intervals: [P1, M2, P5, m7] }

/// Ninth, suspended fourth (`9sus4`): a dominant that hovers instead of pulling.
/// ---ja
/// ナインス・サスフォー (`9sus4`)。引っ張らずに漂うドミナント。
export const Dominant9Sus4 = new ChordQuality { symbols: ["9sus4"], intervals: [P1, P4, P5, m7, M9] }

/// Thirteenth, suspended fourth (`13sus4`).
/// ---ja
/// サーティーンス・サスフォー (`13sus4`)。
export const Dominant13Sus4 = new ChordQuality { symbols: ["13sus4"], intervals: [P1, P4, P5, m7, M9, M13] }

/// Seventh, sharp nine (`7#9`): an altered dominant, major and minor third at once.
/// ---ja
/// セブンス・シャープナインス (`7#9`)。長 3 度と短 3 度を同時に鳴らすオルタード・ドミナント。
export const Dominant7Sharp9 = new ChordQuality { symbols: ["7#9"], intervals: [P1, M3, P5, m7, A9] }

/// Seventh, sharp nine, sharp five (`7#9#5`).
/// ---ja
/// セブンス・シャープナインス・シャープファイブ (`7#9#5`)。
export const Dominant7Sharp9Sharp5 = new ChordQuality { symbols: ["7#9#5"], intervals: [P1, M3, A5, m7, A9] }

/// Seventh, flat thirteen (`7b13`).
/// ---ja
/// セブンス・フラットサーティーンス (`7b13`)。
export const Dominant7Flat13 = new ChordQuality { symbols: ["7b13"], intervals: [P1, M3, P5, m7, m13] }

/// Seventh, flat nine (`7b9`).
/// ---ja
/// セブンス・フラットナインス (`7b9`)。
export const Dominant7Flat9 = new ChordQuality { symbols: ["7b9"], intervals: [P1, M3, P5, m7, m9] }

/// Major thirteenth, sharp eleven (`M13#11`): the Lydian chord.
/// ---ja
/// メジャーサーティーンス・シャープイレブンス (`M13#11`)。リディアンの和音。
export const Major13Sharp11 = new ChordQuality { symbols: ["M13#11"], intervals: [P1, M3, P5, M7, M9, A11, M13] }
