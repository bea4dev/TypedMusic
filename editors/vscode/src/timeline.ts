// The playback timeline the server sends, and the editor-independent arithmetic on it:
// what sounds at a time, where the bar and the beat are, and how a range follows edits.
// Nothing here touches VS Code, so it is tested with plain Node.

export interface Position {
  line: number;
  character: number;
}

export interface Range {
  start: Position;
  end: Position;
}

export type SpanKind = 'note' | 'chord';

/** `typedMusic/playbackStarted` */
export interface Started {
  id: number;
  /** In seconds. */
  duration: number;
  /** Quarter notes per minute. */
  tempo: number;
  meter: [number, number];
  tracks: string[];
  files: { uri: string; version: number | null }[];
  spans: { file: number; range: Range; kind: SpanKind }[];
  /** Sorted by start. */
  events: TimelineEvent[];
}

export interface TimelineEvent {
  track: number;
  span: number;
  /** In seconds. */
  start: number;
  end: number;
}

/** `typedMusic/playbackPosition` */
export interface PositionParams {
  id: number;
  seconds: number;
}

/** `typedMusic/playbackStopped` */
export interface StoppedParams {
  id: number;
}

/**
 * The playback position between the server's reports: the last one, moved on by the
 * time since. It never runs more than `slack` seconds past a report, so it stops with
 * the music if the reports stop.
 */
export class Clock {
  private position = 0;
  private at = 0;

  constructor(private readonly slack = 0.5) {}

  update(seconds: number, now: number): void {
    this.position = seconds;
    this.at = now;
  }

  /** `now` and the time of `update` in milliseconds. */
  seconds(now: number): number {
    const moved = Math.max(0, (now - this.at) / 1000);
    return this.position + Math.min(moved, this.slack);
  }
}

/** The events sounding at `time`, in timeline order. `events` is sorted by start. */
export function sounding(events: readonly TimelineEvent[], time: number): TimelineEvent[] {
  const out: TimelineEvent[] = [];
  for (const event of events) {
    if (event.start > time) {
      break;
    }
    if (time < event.end) {
      out.push(event);
    }
  }
  return out;
}

/** Bar and beat (both from 1) at `time`: a beat is the meter's denominator. */
export function barAndBeat(time: number, tempo: number, meter: [number, number]): { bar: number; beat: number } {
  const whole = 240 / Math.max(tempo, 1);
  const beat = whole / Math.max(meter[1], 1);
  const bar = beat * Math.max(meter[0], 1);
  const t = Math.max(0, time);
  return {
    bar: Math.floor(t / bar) + 1,
    beat: Math.floor((t % bar) / beat + 1e-9) + 1,
  };
}

/** `m:ss` */
export function clockText(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const minutes = Math.floor(total / 60);
  const rest = total % 60;
  return `${minutes}:${rest.toString().padStart(2, '0')}`;
}

/** A range of a document by offsets, kept up to date as the document is edited. */
export interface Anchor {
  start: number;
  end: number;
  /** False once an edit has torn into it: what it pointed at is gone. */
  live: boolean;
}

/** An edit: `length` characters at `offset` replaced by `inserted` ones. */
export interface Change {
  offset: number;
  length: number;
  inserted: number;
}

/**
 * Moves an anchor over an edit. An edit before it moves it; one inside it (typing in a
 * note) stretches it; one across its edges kills it.
 */
export function shift(anchor: Anchor, change: Change): void {
  if (!anchor.live) {
    return;
  }
  const end = change.offset + change.length;
  const delta = change.inserted - change.length;
  if (end <= anchor.start) {
    anchor.start += delta;
    anchor.end += delta;
  } else if (change.offset >= anchor.end) {
    // after it
  } else if (change.offset >= anchor.start && end <= anchor.end) {
    anchor.end += delta;
  } else {
    anchor.live = false;
  }
}
