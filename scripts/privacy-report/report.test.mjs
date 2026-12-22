// The report's data: schema checks, the public view, merging, summary and diff.
import assert from 'node:assert/strict';
import test from 'node:test';
import { allChecks, diffPublished, mergePublished, publicSection, summarize, trackerOutcome, validate, HIDDEN } from './lib/report.mjs';
import { cyt, device, results } from './fixtures.mjs';

test('a complete run matches the schema; broken ones say what is wrong', () => {
  assert.deepEqual(validate(results()), []);
  assert.deepEqual(validate({ ...results(), schema: 'other' }), ['schema: expected ro-privacy-report/1']);
  const noRows = results();
  noRows.mac.cyt.normal.rows[0].bits = 'many';
  assert.deepEqual(validate(noRows), ['mac.cyt.normal.rows[0]: needs name, value, bits and oneIn']);
  const noDevice = results();
  delete noDevice.devices.ipad;
  assert.deepEqual(validate(noDevice), ['devices.ipad: missing (use null)']);
  const badResult = results();
  badResult.devices.iphone.launches.second.trackers['facebook-pixel-script'].result = 'maybe';
  assert.deepEqual(validate(badResult), ['devices.iphone.launches.second.trackers.facebook-pixel-script.result: unknown']);
});

test('the public view hides the time zone, simulator ids and local files', () => {
  const mac = publicSection(results().mac);
  const zone = mac.cyt.normal.rows.find((r) => r.name === 'TIME ZONE');
  assert.equal(zone.value, HIDDEN);
  assert.equal(mac.files, undefined);
  const phone = publicSection(device('iphone'));
  assert.equal(phone.udid, undefined);
  assert.equal(phone.cyt.screenshots, undefined);
  assert.deepEqual(validate(mergePublished(null, results(), '2026-12-21').data, 'published'), []);
});

test('an incomplete section keeps what was published before', () => {
  const old = mergePublished(null, results(), '2026-12-01').data;
  const broken = results({ date: '2026-12-21' });
  broken.mac.cyt.normal = { ...cyt(), done: false };
  broken.devices.ipad = null;
  const { data, notes } = mergePublished(old, broken, '2026-12-21');
  assert.deepEqual(data.mac, old.mac);
  assert.deepEqual(data.devices.ipad, old.devices.ipad);
  assert.deepEqual(notes, ['Mac: kept the data from 2026-12-21 (this run was incomplete)', 'iPhone: new data from 2026-12-21', 'iPad: kept the data from 2026-12-21']);
});

test('tracker outcomes', () => {
  const set = (tracker, control) => ({ a: { kind: 'tracker', result: tracker }, b: { kind: 'tracker', result: tracker }, c: { kind: 'control', result: control } });
  assert.equal(trackerOutcome(set('error', 'load')), 'blocked');
  assert.equal(trackerOutcome(set('load', 'load')), 'not blocked');
  assert.equal(trackerOutcome({ ...set('error', 'load'), b: { kind: 'tracker', result: 'load' } }), 'partly blocked');
  assert.equal(trackerOutcome(set('error', 'error')), 'network failed');
  assert.equal(trackerOutcome(null), 'not measured');
});

test('the checks name first and second launches as separate rows', () => {
  const run = results({ devices: { iphone: device('iphone', { first: 'load' }), ipad: null } });
  const rows = allChecks(run).filter((c) => c.id.startsWith('iphone-trackers'));
  assert.deepEqual(rows.map((c) => [c.id, c.pass]), [['iphone-trackers-first', false], ['iphone-trackers-second', true]]);
  assert.equal(allChecks(run).find((c) => c.id === 'iphone-cyt').observed, 'see screenshot');
});

test('the summary says what passed and what failed in plain words', () => {
  const run = results({ devices: { iphone: device('iphone', { first: 'load' }), ipad: null } });
  const lines = summarize(run);
  assert.equal(lines[0], 'Measured on 21 December 2026, ro 0.0.1 at abc.');
  assert.ok(lines.includes('iPhone (iPhone 18 Pro, iOS 27.3): trackers on first launch not blocked; on second launch blocked.'));
  assert.ok(lines.includes('iPad: not measured.'));
  assert.ok(lines.some((l) => l.startsWith('  FAILED  iPhone: known trackers blocked, controls loaded (first launch after install)')));
  assert.ok(lines.some((l) => l.startsWith('  NOT READ  iPhone: EFF verdicts (screenshot-only)')));
});

test('the diff lists only what changed', () => {
  const old = mergePublished(null, results(), '2026-12-01').data;
  assert.deepEqual(diffPublished(old, results()), ['Mac: same as published on 2026-12-21.', 'iPhone: same as published on 2026-12-21.', 'iPad: same as published on 2026-12-21.']);
  const next = results();
  next.mac.cyt.normal.rows.find((r) => r.name === 'SCREEN SIZE AND COLOR DEPTH').bits = 16.9;
  next.mac.cyt.normal.verdicts.ads = 'No';
  next.devices.ipad.launches.first.trackers['facebook-pixel-script'].result = 'load';
  assert.deepEqual(diffPublished(old, next), [
    'Mac (published 2026-12-21, now 2026-12-21):',
    '  EFF ads (ordinary window): Yes -> No',
    '  screen size and color depth (ordinary window) bits: 17.27 -> 16.9',
    'iPhone: same as published on 2026-12-21.',
    'iPad (published 2026-12-21, now 2026-12-21):',
    '  trackers, first launch: blocked -> partly blocked',
  ]);
  assert.deepEqual(diffPublished(null, next), ['Nothing is published yet, so there is nothing to compare.']);
});
