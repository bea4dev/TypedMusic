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
