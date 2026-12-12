import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, chmodSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { buildCandidates, findServer } from '../src/server';
import { Anchor, Clock, TimelineEvent, barAndBeat, clockText, shift, sounding } from '../src/timeline';

const event = (span: number, start: number, end: number, track = 0): TimelineEvent => ({ track, span, start, end });

test('what sounds at a time', () => {
  const events = [event(0, 0, 1), event(1, 0, 4), event(2, 1, 2), event(3, 2, 3)];
  assert.deepEqual(sounding(events, 0.5).map((e) => e.span), [0, 1]);
  assert.deepEqual(sounding(events, 1).map((e) => e.span), [1, 2]);
  assert.deepEqual(sounding(events, 3.5).map((e) => e.span), [1]);
  assert.deepEqual(sounding(events, 9), []);
});

test('the clock runs on between reports, but not far', () => {
  const clock = new Clock(0.5);
  clock.update(10, 1000);
  assert.equal(clock.seconds(1000), 10);
  assert.equal(clock.seconds(1200), 10.2);
  assert.equal(clock.seconds(5000), 10.5);
  // a report from before is no reason to go back in time... but it is the truth
  clock.update(10.1, 1300);
  assert.equal(clock.seconds(1300), 10.1);
});

test('bars and beats', () => {
  // 120 bpm in 4/4: a beat is half a second, a bar two
  assert.deepEqual(barAndBeat(0, 120, [4, 4]), { bar: 1, beat: 1 });
  assert.deepEqual(barAndBeat(0.5, 120, [4, 4]), { bar: 1, beat: 2 });
  assert.deepEqual(barAndBeat(2.25, 120, [4, 4]), { bar: 2, beat: 1 });
  // 6/8: an eighth is a quarter of a second
  assert.deepEqual(barAndBeat(1.6, 120, [6, 8]), { bar: 2, beat: 1 });
  assert.equal(clockText(0), '0:00');
  assert.equal(clockText(65.9), '1:05');
});

test('anchors follow edits', () => {
  const at = (start: number, end: number): Anchor => ({ start, end, live: true });
  // typing before moves it
  let anchor = at(10, 14);
  shift(anchor, { offset: 2, length: 0, inserted: 3 });
  assert.deepEqual(anchor, at(13, 17));
  // right at its start too
  shift(anchor, { offset: 13, length: 0, inserted: 1 });
  assert.deepEqual(anchor, at(14, 18));
  // after it changes nothing, also right at its end
  shift(anchor, { offset: 18, length: 5, inserted: 0 });
  assert.deepEqual(anchor, at(14, 18));
  // inside stretches it: C4 -> C4:8
  shift(anchor, { offset: 16, length: 0, inserted: 2 });
  assert.deepEqual(anchor, at(14, 20));
  // across an edge kills it
  anchor = at(10, 14);
  shift(anchor, { offset: 8, length: 4, inserted: 0 });
  assert.equal(anchor.live, false);
  // deleting before moves it back
  anchor = at(10, 14);
  shift(anchor, { offset: 0, length: 10, inserted: 0 });
  assert.deepEqual(anchor, at(0, 4));
});

test('the server binary: setting, debug, release, PATH', () => {
  const root = mkdtempSync(join(tmpdir(), 'typed-music-'));
  const make = (path: string) => {
    mkdirSync(join(path, '..'), { recursive: true });
    writeFileSync(path, '#!/bin/sh\n');
    chmodSync(path, 0o755);
  };
  const [debug, release] = buildCandidates([root]);
  // nothing built: whatever PATH has
  assert.equal(findServer('', [root], '/home/x'), findServer('', [], '/home/x'));
  make(release);
  assert.equal(findServer('', [root], '/home/x'), release);
  make(debug);
  assert.equal(findServer('', [root, ''], '/home/x'), debug);
  const own = join(root, 'bin', 'tm');
  make(own);
  assert.equal(findServer(own, [root], '/home/x'), own);
  assert.equal(findServer('~/bin/tm', [root], root), own);
  assert.equal(findServer(join(root, 'missing'), [root], '/home/x'), undefined);
});
