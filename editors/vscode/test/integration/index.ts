// Runs inside VS Code (see test/integration/run.mjs): opens a song, runs it, and checks
// that the playback highlights point at the right text and follow edits.

import assert from 'node:assert/strict';
import * as vscode from 'vscode';
import type { Api } from '../../src/extension';

const SONG = `import { MaxLeap } from "std/theory"

const chords CHANGES = chords in F major, 4/4 {
    | Gm7 | C7 | Fmaj7 | Fmaj7 |
}

const phrase TUNE: MaxLeap = phrase over CHANGES {
    | D5:4 F5 A5 G5 | E5:2 C5 | A4:1 | r:1 |
}

function comp(changes: Chords) -> Phrase {
    var events: [NoteEvent] = []
    for step in changes.events() {
        let tones = step.chord.unwrap().tones()
        events.push(new NoteEvent {
            notes: [tones[0].at(3), tones[1].at(4)],
            placeholder: false,
            start: step.start,
            length: 1 / 4,
            measure: step.measure,
            velocity: 70,
            articulations: [],
            tied: false,
            unchecked: false,
        })
    }
    Phrase.from_events(events, changes.meter(), changes.key())
}

function main() {
    play(new Song {
        tempo: 30,
        tracks: [
            new Track { instrument: Instrument.sine(), phrase: TUNE, name: "lead" },
            new Track { instrument: Instrument.sine(), phrase: comp(CHANGES), name: "piano" },
        ],
    })
}
`;

async function until<T>(what: string, check: () => T | undefined | false, ms = 20000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const value = check();
    if (value) {
      return value;
    }
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

export async function run(): Promise<void> {
  const folder = vscode.workspace.workspaceFolders![0].uri;
  const uri = vscode.Uri.joinPath(folder, 'song.tm');
  await vscode.workspace.fs.writeFile(uri, Buffer.from(SONG));
  const document = await vscode.workspace.openTextDocument(uri);
  await vscode.window.showTextDocument(document);
  assert.equal(document.languageId, 'typedmusic');

  const extension = vscode.extensions.getExtension<Api>('typed-music.typed-music')!;
  const api = await extension.activate();
  await until('the server', () => api.client()?.isRunning());

  // the ▶ lenses, once the server answers; and no diagnostics
  let titles: string[] = [];
  for (let attempt = 0; attempt < 100 && !titles.includes('▶ Run'); attempt++) {
    const lenses = await vscode.commands.executeCommand<vscode.CodeLens[]>('vscode.executeCodeLensProvider', uri);
    titles = (lenses ?? []).map((lens) => lens.command?.title ?? '');
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.deepEqual(titles.filter((title) => title.startsWith('▶')).sort(), ['▶ Play', '▶ Play', '▶ Run']);
  assert.deepEqual(vscode.languages.getDiagnostics(uri).map((d) => d.message), []);

  await vscode.commands.executeCommand('typedMusic.run');
  const started = await until('the playback', () => api.playback.timeline);
  assert.deepEqual(started.tracks, ['lead', 'piano']);
  const texts = (kind: 'note' | 'chord', track: number) =>
    started.events
      .filter((event) => event.track === track && started.spans[event.span].kind === kind)
      .map((event) => document.getText(api.playback.rangeOf(event.span)));
  assert.deepEqual(texts('note', 0), ['D5:4', 'F5', 'A5', 'G5', 'E5:2', 'C5', 'A4:1']);
  assert.deepEqual(texts('chord', 1), ['Gm7', 'C7', 'Fmaj7', 'Fmaj7']);
  assert.ok(api.playback.playing);

  // a line typed above moves every highlight with the text
  const editor = vscode.window.activeTextEditor!;
  await editor.edit((edit) => edit.insert(new vscode.Position(0, 0), '// a new first line\n'));
  assert.deepEqual(texts('chord', 1), ['Gm7', 'C7', 'Fmaj7', 'Fmaj7']);
  const first = started.events.find((event) => event.track === 0)!;
  assert.equal(api.playback.rangeOf(first.span)!.start.line, 8);

  await vscode.commands.executeCommand('typedMusic.stop');
  await until('the stop', () => !api.playback.playing || undefined);

  // formatting comes from the server
  const messy = document.getText().indexOf('tempo: 30');
  await editor.edit((edit) =>
    edit.replace(new vscode.Range(document.positionAt(messy), document.positionAt(messy + 'tempo: 30'.length)), 'tempo:30'),
  );
  const edits = await vscode.commands.executeCommand<vscode.TextEdit[]>(
    'vscode.executeFormatDocumentProvider',
    uri,
    { tabSize: 4, insertSpaces: true },
  );
  const fixed = new vscode.WorkspaceEdit();
  fixed.set(uri, edits ?? []);
  await vscode.workspace.applyEdit(fixed);
  assert.ok(document.getText().includes('tempo: 30,'), 'formatted');

  console.log('integration: all checks passed');
}
