// std/interval: the named intervals, `P1` to `M13`.
//
// Upper case is major / perfect / augmented, lower case minor / diminished:
// `M3` is a major third, `m3` a minor third.

export const P1 = new Interval { degree: 1, semitones: 0 }
export const m2 = new Interval { degree: 2, semitones: 1 }
export const M2 = new Interval { degree: 2, semitones: 2 }
export const A2 = new Interval { degree: 2, semitones: 3 }
export const m3 = new Interval { degree: 3, semitones: 3 }
export const M3 = new Interval { degree: 3, semitones: 4 }
export const P4 = new Interval { degree: 4, semitones: 5 }
export const A4 = new Interval { degree: 4, semitones: 6 }
export const d5 = new Interval { degree: 5, semitones: 6 }
export const P5 = new Interval { degree: 5, semitones: 7 }
export const A5 = new Interval { degree: 5, semitones: 8 }
export const m6 = new Interval { degree: 6, semitones: 8 }
export const M6 = new Interval { degree: 6, semitones: 9 }
export const d7 = new Interval { degree: 7, semitones: 9 }
export const m7 = new Interval { degree: 7, semitones: 10 }
export const M7 = new Interval { degree: 7, semitones: 11 }
export const P8 = new Interval { degree: 8, semitones: 12 }
export const m9 = new Interval { degree: 9, semitones: 13 }
export const M9 = new Interval { degree: 9, semitones: 14 }
export const A9 = new Interval { degree: 9, semitones: 15 }
export const P11 = new Interval { degree: 11, semitones: 17 }
export const A11 = new Interval { degree: 11, semitones: 18 }
export const m13 = new Interval { degree: 13, semitones: 20 }
export const M13 = new Interval { degree: 13, semitones: 21 }
