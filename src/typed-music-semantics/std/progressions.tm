// std/progressions: well-known chord progressions.
//
// Inside a progression the editor offers these (and the exported progressions of every
// package the project depends on) as completions: it finds the chords written before the
// cursor in one of them and offers the rest, spelled in the key being written in. Each is
// written in C major or A minor; the completion carries it over to any key, and between
// major and the relative minor.
//
// To publish progressions of your own, write them the same way in a package: an exported
// `const chords` in a key, with a doc comment whose first line is its name.

/// Royal road (IV–V–iii–vi)
///
/// The standard chorus of J-pop: it starts away from the tonic and lands on the minor
/// sixth, so it sounds hopeful and wistful at once.
/// ---ja
/// 王道進行 (IV–V–iii–vi)
///
/// J-POP のサビの定番。トニックを避けて始まり vi に着地するので、明るさと切なさが同居します。
export const chords ROYAL_ROAD = chords in C major, 4/4 {
    | FM7 | G7 | Em7 | Am7 |
}

/// Canon (I–V–vi–iii–IV–I–IV–V)
///
/// After Pachelbel's Canon: the bass walks down step by step, two chords a bar.
/// ---ja
/// カノン進行 (I–V–vi–iii–IV–I–IV–V)
///
/// パッヘルベルのカノンから。ベースが一歩ずつ下がっていく、1 小節に 2 コードの進行です。
export const chords CANON = chords in C major, 4/4 {
    | C G | Am Em | F C | F G |
}

/// Just the two of us (IVM7–III7–vi7–v7–I7)
///
/// The secondary dominant III7 pulls into vi, and v7–I7 leads back to IV.
/// ---ja
/// 丸サ進行 (IVM7–III7–vi7–v7–I7)
///
/// 「Just the Two of Us」進行。III7 が vi へ強く進み、v7–I7 が IV へ戻っていきます。
export const chords JUST_THE_TWO_OF_US = chords in C major, 4/4 {
    | FM7 | E7 | Am7 | Gm7 C7 |
}

/// Komuro (vi–IV–V–I)
///
/// Starts on the minor sixth and climbs to the tonic: dramatic and driving.
/// ---ja
/// 小室進行 (vi–IV–V–I)
///
/// vi から始まりトニックへ駆け上がる、ドラマチックで疾走感のある進行です。
export const chords KOMURO = chords in C major, 4/4 {
    | Am | F | G | C |
}

/// Axis (I–V–vi–IV)
///
/// The four chords of countless pop songs.
/// ---ja
/// アクシス進行 (I–V–vi–IV)
///
/// 数えきれないポップスで使われている 4 つのコードです。
export const chords AXIS = chords in C major, 4/4 {
    | C | G | Am | F |
}

/// Fifties (I–vi–IV–V)
///
/// The doo-wop progression of the 1950s ballads.
/// ---ja
/// 50 年代進行 (I–vi–IV–V)
///
/// 1950 年代のドゥーワップやバラードの進行です。
export const chords FIFTIES = chords in C major, 4/4 {
    | C | Am | F | G |
}

/// Two-five-one (ii7–V7–IM7)
///
/// The cadence at the heart of jazz harmony.
/// ---ja
/// ツーファイブワン (ii7–V7–IM7)
///
/// ジャズの和声の中心にある終止形です。
export const chords TWO_FIVE_ONE = chords in C major, 4/4 {
    | Dm7 | G7 | CM7 |
}

/// Turnaround (IM7–vi7–ii7–V7)
///
/// Two bars that bring the tune back to the top.
/// ---ja
/// ターンアラウンド (IM7–vi7–ii7–V7)
///
/// 曲の頭へ戻るための 2 小節です。
export const chords TURNAROUND = chords in C major, 4/4 {
    | CM7 Am7 | Dm7 G7 |
}

/// Minor two-five-one (iiø7–V7–i)
///
/// The two-five-one of a minor key.
/// ---ja
/// マイナー・ツーファイブワン (iiø7–V7–i)
///
/// 短調のツーファイブワンです。
export const chords MINOR_TWO_FIVE_ONE = chords in A minor, 4/4 {
    | Bm7b5 | E7 | Am |
}

/// Andalusian cadence (i–VII–VI–V)
///
/// Steps down from the minor tonic to the major dominant: flamenco, and many a ballad.
/// ---ja
/// アンダルシア終止 (i–VII–VI–V)
///
/// 短調のトニックから長調のドミナントへ下っていく、フラメンコでおなじみの進行です。
export const chords ANDALUSIAN = chords in A minor, 4/4 {
    | Am | G | F | E |
}

/// Twelve-bar blues
///
/// I7 for four bars, IV7 for two, I7 for two, then V7–IV7–I7–V7.
/// ---ja
/// 12 小節のブルース
///
/// I7 を 4 小節、IV7 を 2 小節、I7 を 2 小節、そして V7–IV7–I7–V7。
export const chords TWELVE_BAR_BLUES = chords in C major, 4/4 {
    | C7 | C7 | C7 | C7 |
    | F7 | F7 | C7 | C7 |
    | G7 | F7 | C7 | G7 |
}

/// Hexatonic lift (IIm7–#IVmM9–VIm11)
///
/// The bass climbs the thirds of II while the voices above make a cliché on IV (5 to #5):
/// together they sound a minor-major ninth on #IV, far from the key yet a semitone from
/// everything around it.
/// ---ja
/// ヘキサトニック・リフト (IIm7–#IVmM9–VIm11)
///
/// ベースが II の 3 度を上り、上声は IV の上でクリシェ（5 → #5）を作ります。重なると #IV の
/// マイナーメジャーナインスになり、キーからは遠いのに、前後のどの音からも半音しか離れていません。
export const chords HEXATONIC_LIFT = chords in C major, 4/4 {
    | Dm7 F#mM9 | Am11 |
}

/// Altered turn (VII7#9–IIIm7)
///
/// The dominant of the third degree, sharpened with #9 (and #5), lands on iii instead of
/// the tonic.
/// ---ja
/// オルタード・ターン (VII7#9–IIIm7)
///
/// III へのドミナントに #9（と #5）を足し、主和音ではなく iii に着地させます。
export const chords ALTERED_TURN = chords in C major, 4/4 {
    | B7#9 | Em7 |
}
