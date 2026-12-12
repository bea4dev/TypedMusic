# Packages

A project is a directory with a `typed-music.toml`. Its files import the modules of the
packages it depends on as `@name/module`:

```toml
[package]
name = "my-song"
typed-music = "0.2"      # the language this is written for (the toolchain and std/core)

[dependencies]
std = "0.3.0"            # the rest of std: interval, chord, harmony, theory, texture,
                         # progressions, futurebass
jazz = { git = "https://github.com/someone/tm-jazz", version = "1.2" }
blues = { git = "https://github.com/someone/mono", version = "0.3", path = "blues" }
```

```
import { TWO_FIVE } from "@jazz/progressions"
```

```sh
typed-music init                         # write typed-music.toml (pins this toolchain's std),
                                         # AGENTS.md and CLAUDE.md (a guide for AI agents)
typed-music init --agents                # write AGENTS.md again for this toolchain and std
typed-music add https://github.com/someone/tm-jazz --name jazz   # newest version
typed-music fetch                        # fetch what the manifest asks for; write the lock
typed-music update [jazz]                # move to the newest compatible versions
```

- **Versions are git tags.** `v1.2.3`, or `<path>/v1.2.3` for a package in a directory
  of a repository (`tag-prefix` sets another prefix). There is no registry: anything
  `git` can reach works, with your own credentials.
- **Requirements are Cargo's.** `"1.2"` is `^1.2`: 1.2.0 or later, before 2.0.0. `~`,
  `=`, `>=` and `<` work too. 0.x versions are compatible only within a minor version.
- **The least version wins (minimal version selection).** Each requirement asks for
  the least tagged version it allows; of everything asked for, the greatest is taken.
  A new release is never taken by itself, so a song does not change its sound until
  you run `typed-music update`.
- **Incompatible versions are different packages.** `1.x` and `2.x` of one package can
  both be in a project, under different names. A version that breaks a requirement on
  it is an error.
- **The lock checks what was fetched.** `typed-music.lock` records each package's
  commit and the git tree of its files. A tag that moved is refused.
- **std can be pinned.** `std = "0.3.0"` uses the std compiled into the toolchain when
  the versions match. Any other version is fetched from the TypedMusic repository's
  `std-v<version>` tags (`TYPED_MUSIC_STD_GIT` or `std = { git = ... }` points elsewhere).
  `std/core` always comes with the toolchain, and `typed-music = "..."` pins that.
- **Checking never goes to the network.** `check`, `run` and the editors read the
  manifest, the lock and the cache only. They say when something needs fetching.
  Packages are cached in `~/.cache/typed-music` (or `$TYPED_MUSIC_CACHE`).

## Writing a package

Only what a module marks `export` can be imported from it; the rest is its own. A type
that an exported declaration's signature names must be exported too.

```
/// Shell voicing
/// ---ja
/// シェル・ヴォイシング
export const chords SHELL = chords in C major { | Dm7 | G7 | CM7 | }

const chords SKETCH = chords in C major { | C | }   // stays in this file
```

**Progressions are offered as completions.** Every exported `const chords` with a key,
in any module of a package a project depends on, is a pattern the editors complete
with: when the chords written before the cursor are found in it, the rest is offered,
spelled in the key being written in (a pattern in a major key is read in the relative
major of a minor one, and the other way round). The first paragraph of the doc comment
is what the completion list calls it, and the rest is its description. Write the doc in
as many languages as you like: `---ja` (or any language code) starts a section, and
what comes before the first marker is English. std's own patterns are in
`std/progressions`.

**Theories speak every language you give them.** A `Violation`'s or a `Reason`'s
message is a `Text`: a plain string is English, and
`new Text { en: "...", translations: ["ja": "..."] }` adds translations. `{name}` holes
are filled with `.arg("name", value)` in every language at once. Which language is shown
is up to the editor or the command line (`--lang`).

**`score` gives reasons.** `score(ctx, step) -> [Reason]`: each `Reason` is some points
(more is better) and why. The candidates for a `?` are ranked by their points in all,
and the editors show each candidate with its reasons.

For package authors: a change that makes an existing constant or function *sound*
different (a voicing, the intervals of a chord quality) breaks the people who use it,
even when every type stays the same. Release it as a new major version.
