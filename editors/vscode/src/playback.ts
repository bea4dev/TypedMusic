// Lights up what is sounding: the notes of each track in its own colour, and the chord
// symbols the accompaniment is playing. The server sends the whole timeline when a score
// starts and its position a few times a second; between those the clock runs on here,
// so the highlights move at the editor's frame rate.

import * as vscode from 'vscode';
import {
  Anchor,
  Clock,
  PositionParams,
  Started,
  StoppedParams,
  TimelineEvent,
  barAndBeat,
  clockText,
  shift,
  sounding,
} from './timeline';

/** Colours for tracks: the fifth track takes the first one again. */
const TRACK_COLOURS = 4;
const FRAME_MS = 33;

export class Playback implements vscode.Disposable {
  private started: Started | undefined;
  private readonly clock = new Clock();
  /** The file of each span, as `Uri.toString()` gives it. */
  private uris: string[] = [];
  /** Where each span is now, once its document is open. */
  private anchors = new Map<number, Anchor>();
  private timer: NodeJS.Timeout | undefined;
  /** What each editor shows, so unchanged frames cost nothing. */
  private shown = new Map<vscode.TextEditor, string>();
  private followed: number | undefined;
  private readonly noteTypes: vscode.TextEditorDecorationType[];
  private readonly chordType: vscode.TextEditorDecorationType;
  private readonly status: vscode.StatusBarItem;
  private readonly disposables: vscode.Disposable[] = [];

  constructor() {
    this.noteTypes = Array.from({ length: TRACK_COLOURS }, (_, index) =>
      vscode.window.createTextEditorDecorationType({
        backgroundColor: new vscode.ThemeColor(`typedMusic.playback.track${index + 1}`),
        border: '1px solid',
        borderColor: new vscode.ThemeColor(`typedMusic.playback.track${index + 1}Border`),
        borderRadius: '3px',
        overviewRulerColor: new vscode.ThemeColor(`typedMusic.playback.track${index + 1}Border`),
        overviewRulerLane: vscode.OverviewRulerLane.Center,
        rangeBehavior: vscode.DecorationRangeBehavior.ClosedClosed,
      }),
    );
    this.chordType = vscode.window.createTextEditorDecorationType({
      backgroundColor: new vscode.ThemeColor('typedMusic.playback.chord'),
      border: '1px solid',
      borderColor: new vscode.ThemeColor('typedMusic.playback.chordBorder'),
      borderRadius: '3px',
      fontWeight: 'bold',
      overviewRulerColor: new vscode.ThemeColor('typedMusic.playback.chordBorder'),
      overviewRulerLane: vscode.OverviewRulerLane.Right,
      rangeBehavior: vscode.DecorationRangeBehavior.ClosedClosed,
    });
    this.status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 50);
    this.status.command = 'typedMusic.stop';
    this.status.tooltip = 'TypedMusic: playing (click to stop)';

    this.disposables.push(
      vscode.workspace.onDidChangeTextDocument((event) => this.edited(event)),
      vscode.workspace.onDidOpenTextDocument((document) => this.opened(document)),
      vscode.window.onDidChangeVisibleTextEditors(() => this.shown.clear()),
    );
  }

  /** Whether a score is playing. */
  get playing(): boolean {
    return this.started !== undefined;
  }

  /** The timeline playing, for tests. */
  get timeline(): Started | undefined {
    return this.started;
  }

  /** Where each span of the timeline is now, for tests. */
  rangeOf(span: number): vscode.Range | undefined {
    const anchor = this.anchors.get(span);
    const document = this.documentOf(span);
    if (!anchor?.live || !document) {
      return undefined;
    }
    return new vscode.Range(document.positionAt(anchor.start), document.positionAt(anchor.end));
  }

  begin(started: Started): void {
    this.end();
    this.started = started;
    this.uris = started.files.map((file) => vscode.Uri.parse(file.uri).toString());
    this.anchors.clear();
    for (const document of vscode.workspace.textDocuments) {
      this.opened(document);
    }
    this.clock.update(0, performance.now());
    this.timer = setInterval(() => this.frame(), FRAME_MS);
    void vscode.commands.executeCommand('setContext', 'typedMusic.playing', true);
    this.frame();
    this.status.show();
  }

  moved(params: PositionParams): void {
    if (this.started?.id === params.id) {
      this.clock.update(params.seconds, performance.now());
    }
  }

  stopped(params: StoppedParams): void {
    if (this.started?.id === params.id) {
      this.end();
    }
  }

  /** Clears everything; also when the server goes away. */
  end(): void {
    if (this.timer !== undefined) {
      clearInterval(this.timer);
      this.timer = undefined;
    }
    if (this.started === undefined) {
      return;
    }
    this.started = undefined;
    this.anchors.clear();
    this.followed = undefined;
    for (const editor of vscode.window.visibleTextEditors) {
      this.clear(editor);
    }
    this.shown.clear();
    this.status.hide();
    void vscode.commands.executeCommand('setContext', 'typedMusic.playing', false);
  }

  dispose(): void {
    this.end();
    for (const type of [...this.noteTypes, this.chordType]) {
      type.dispose();
    }
    this.status.dispose();
    for (const disposable of this.disposables) {
      disposable.dispose();
    }
  }

  private documentOf(span: number): vscode.TextDocument | undefined {
    const file = this.started?.spans[span]?.file;
    if (file === undefined) {
      return undefined;
    }
    const uri = this.uris[file];
    return vscode.workspace.textDocuments.find((document) => document.uri.toString() === uri);
  }

  /** Anchors the spans of a document that has just opened (or was open at the start). */
  private opened(document: vscode.TextDocument): void {
    const started = this.started;
    if (!started) {
      return;
    }
    const uri = document.uri.toString();
    started.spans.forEach((span, index) => {
      if (this.uris[span.file] !== uri || this.anchors.has(index)) {
        return;
      }
      const start = document.offsetAt(new vscode.Position(span.range.start.line, span.range.start.character));
      const end = document.offsetAt(new vscode.Position(span.range.end.line, span.range.end.character));
      this.anchors.set(index, { start, end, live: true });
    });
  }

  private edited(event: vscode.TextDocumentChangeEvent): void {
    const started = this.started;
    if (!started || event.contentChanges.length === 0) {
      return;
    }
    const uri = event.document.uri.toString();
    for (const [index, anchor] of this.anchors) {
      if (this.uris[started.spans[index].file] !== uri) {
        continue;
      }
      for (const change of event.contentChanges) {
        shift(anchor, { offset: change.rangeOffset, length: change.rangeLength, inserted: change.text.length });
      }
    }
    this.shown.clear();
  }

  private frame(): void {
    const started = this.started;
    if (!started) {
      return;
    }
    const time = Math.min(this.clock.seconds(performance.now()), started.duration);
    const now = sounding(started.events, time);
    const config = vscode.workspace.getConfiguration('typedMusic.playback');
    if (config.get<boolean>('highlight', true)) {
      for (const editor of vscode.window.visibleTextEditors) {
        this.draw(editor, now, config.get<boolean>('follow', false) && editor === vscode.window.activeTextEditor);
      }
    }
    const { bar, beat } = barAndBeat(time, started.tempo, started.meter);
    this.status.text = `$(debug-stop) ♪ ${bar}:${beat}  ${clockText(time)} / ${clockText(started.duration)}`;
  }

  private draw(editor: vscode.TextEditor, now: readonly TimelineEvent[], follow: boolean): void {
    const started = this.started!;
    const uri = editor.document.uri.toString();
    const notes: number[][] = Array.from({ length: TRACK_COLOURS }, () => []);
    const chords: number[] = [];
    let lead: TimelineEvent | undefined;
    for (const event of now) {
      const span = started.spans[event.span];
      if (this.uris[span.file] !== uri || !this.anchors.get(event.span)?.live) {
        continue;
      }
      if (span.kind === 'chord') {
        if (!chords.includes(event.span)) {
          chords.push(event.span);
        }
        continue;
      }
      const own = notes[event.track % TRACK_COLOURS];
      if (!own.includes(event.span)) {
        own.push(event.span);
      }
      if (!lead || event.track < lead.track) {
        lead = event;
      }
    }

    const key = JSON.stringify([notes, chords]);
    if (this.shown.get(editor) !== key) {
      this.shown.set(editor, key);
      const ranges = (spans: number[]) =>
        spans.map((span) => {
          const anchor = this.anchors.get(span)!;
          return new vscode.Range(editor.document.positionAt(anchor.start), editor.document.positionAt(anchor.end));
        });
      notes.forEach((spans, index) => editor.setDecorations(this.noteTypes[index], ranges(spans)));
      editor.setDecorations(this.chordType, ranges(chords));
    }

    if (follow && lead && lead.span !== this.followed) {
      const anchor = this.anchors.get(lead.span)!;
      const range = new vscode.Range(editor.document.positionAt(anchor.start), editor.document.positionAt(anchor.end));
      if (!editor.visibleRanges.some((visible) => visible.contains(range))) {
        editor.revealRange(range, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
      }
      this.followed = lead.span;
    }
  }

  private clear(editor: vscode.TextEditor): void {
    for (const type of [...this.noteTypes, this.chordType]) {
      editor.setDecorations(type, []);
    }
  }
}
