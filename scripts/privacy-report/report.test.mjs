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

test('the user agent names Safari\'s major.minor only, and is compared with Safari\'s own', () => {
  const ids = (run, kind = 'iphone') => Object.fromEntries(allChecks(run).filter((c) => c.id.startsWith(`${kind}-ua`)).map((c) => [c.id, [c.observed, c.pass]]));
  assert.deepEqual(ids(results()), {
    'iphone-ua-version': ['Version/27.3', true],
    'iphone-ua': ['Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Mobile/15E148 Safari/604.1', true],
    'iphone-ua-safari': ['yes', true],
  });
  const patch = results();
  const ua = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3.1 Mobile/15E148 Safari/604.1';
  patch.devices.iphone.launches.second.userAgent = { header: ua, navigator: ua };
  const seen = ids(patch);
  assert.deepEqual(seen['iphone-ua-version'], ['Version/27.3.1', false]);
  assert.equal(seen['iphone-ua'][1], false);
  assert.equal(seen['iphone-ua-safari'][1], false);
  const runtime = results({ devices: { iphone: { ...device('iphone'), runtime: 'iOS 27.2.1' }, ipad: null } });
  assert.equal(allChecks(runtime).find((c) => c.id === 'iphone-ua-version').expected, 'Version/27.2');
  const unread = results({ devices: { iphone: device('iphone', { safari: null }), ipad: null } });
  assert.deepEqual(ids(unread)['iphone-ua-safari'], ['could not read Safari', null]);
});

test('the summary says what passed and what failed in plain words', () => {
  const run = results({ devices: { iphone: device('iphone', { first: 'load' }), ipad: null } });
  const lines = summarize(run);
  assert.equal(lines[0], 'Measured on 21 December 2026, ro 0.0.1 at abc.');
  assert.ok(lines.includes('iPhone (iPhone 18 Pro, iOS 27.3): trackers on the first page of a fresh install not blocked (first page 5.1 s after launch); on the second launch blocked (first page 1.3 s after launch).'));
  assert.ok(lines.includes('iPhone, Safari\'s user agent: Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Mobile/15E148 Safari/604.1'));
  assert.ok(lines.includes('iPad: not measured.'));
  assert.ok(lines.includes('  FAILED  iPhone: first page of a fresh install: trackers blocked: expected yes, got no (not blocked); first page 5.1 s after launch'));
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

test('the referrer rows: a strict room sends none, an ordinary one the site only, the new page\'s own load recorded', () => {
  const run = results();
  run.mac.probes.referrer = {
    ordinary: { label: 'ordinary room, link to another site sends the site only', expected: 'http://127.0.0.1:1/', observed: 'http://127.0.0.1:1/', pass: true },
    strict: { label: 'strict room, link to another site sends no Referer', expected: 'none', observed: 'http://127.0.0.1:1/', pass: false },
    strictSubresource: { label: "strict room, the new page's own picture (recorded, not judged)", expected: 'recorded only', observed: 'none', pass: null },
  };
  const rows = allChecks(run).filter((c) => c.id.startsWith('referrer-'));
  assert.deepEqual(rows.map((c) => [c.id, c.pass]), [['referrer-ordinary', true], ['referrer-strict', false], ['referrer-strictSubresource', null]]);
  assert.equal(rows[1].label, 'Referrer: strict room, link to another site sends no Referer');
  assert.deepEqual(validate(run), []);
});
