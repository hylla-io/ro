// The report's data: schema checks, the public view, merging, summary and diff.
import assert from 'node:assert/strict';
import test from 'node:test';
import { allChecks, cookieListObserved, cookieListPass, cytScreenSize, diffPublished, isCommonSize, mergePublished, pageSizeChecks, publicSection, sizeChecks, summarize, trackerOutcome, validate, HIDDEN } from './lib/report.mjs';
import { COOKIE_PROBE, probeHosts, probePage } from './lib/probes.mjs';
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

test('a common size is one the rounding gives', () => {
  // [name, size, options, common]
  const cases = [
    ['a wide page in steps of 200 and 100', [1000, 900], {}, true],
    ['wide but off the step', [1100, 900], {}, false],
    ['middle width in steps of 100', [600, 700], {}, true],
    ['narrow in steps of 50', [350, 700], {}, true],
    ['height off the step', [1000, 950], {}, false],
    ['a short page in steps of 50', [600, 250], {}, true],
    ['an iPhone keeps the window width', [402, 600], { keptWidth: 402 }, true],
    ['an odd width that is not the window', [402, 600], { keptWidth: 393 }, false],
    ['not read', null, {}, false],
    ['not whole pixels', [1000.5, 900], {}, false],
  ];
  for (const [name, size, options, common] of cases) assert.equal(isCommonSize(size, options), common, name);
});

test('the page size rows judge rounding on and record the rest', () => {
  const size = (inner, outer = inner) => ({ inner, screen: [402, 874], avail: [402, 874], outer, visual: inner, devicePixelRatio: 3 });
  const rows = (kind, sizes) => Object.fromEntries(sizeChecks(kind, sizes).map((c) => [c.id, c.pass]));
  assert.deepEqual(rows('iphone', { off: size([402, 694]), on: size([402, 600]) }), { 'iphone-size-off': true, 'iphone-size-on': true, 'iphone-size-outer': true });
  assert.deepEqual(rows('ipad', { off: size([1056, 975]), on: size([1056, 975], [1366, 1024]) }), { 'ipad-size-off': true, 'ipad-size-on': false, 'ipad-size-outer': null });
  assert.deepEqual(rows('ipad', { off: null, on: null }), { 'ipad-size-off': null, 'ipad-size-on': null });
  assert.deepEqual(sizeChecks('ipad', undefined), []);
  const run = results();
  run.devices.ipad.sizes = { off: size([1056, 975]), on: size([1000, 900]) };
  assert.ok(allChecks(run).some((c) => c.id === 'ipad-size-on' && c.pass === true));
  assert.deepEqual(validate(run), []);
  run.devices.ipad.sizes = { on: null };
  assert.deepEqual(validate(run), ['devices.ipad.sizes: needs off and on (each may be null)']);
});

test('a common page size follows the rounding steps', () => {
  for (const [size, want] of [
    [[1400, 1000], true],
    [[1000, 900], true],
    [[1200, 300], true],
    [[900, 800], true],
    [[700, 1000], true],
    [[450, 800], true],
    [[300, 250], true],
    [[1464, 1068], false],
    [[1100, 1000], false],
    [[950, 800], false],
    [[1400, 950], false],
    [[475, 800], false],
    [[0, 0], false],
    [[1400.5, 1000], false],
    [null, false],
  ]) {
    assert.equal(isCommonSize(size), want, JSON.stringify(size));
  }
  assert.deepEqual(cytScreenSize('1400x1000x24'), [1400, 1000]);
  assert.equal(cytScreenSize('N/A'), null);
});

function measuredSize({ outer = [0, 0], window = [1728, 1084], onInner = [1400, 1000], screen = (inner) => [1728, 1117] } = {}) {
  const read = (inner, dpr = 2) => ({ inner, outer: typeof outer === 'function' ? outer(inner) : outer, screen: screen(inner), avail: [1728, 1084], dpr, visual: [...inner, 1], media: true });
  return { off: read([1464, 1068]), on: read(onInner), window, settledAfterMs: 1500 };
}

test('rounding on: the page is at a common size and no value gives the unrounded area or the window away', () => {
  const rows = (size, ...cyts) => Object.fromEntries(pageSizeChecks(size, ...cyts).map((c) => [c.id, [c.pass, c.observed]]));
  // As measured on a Mac: screen is the display, availWidth the display less the menu bar, outerWidth 0.
  const mac = rows(measuredSize());
  assert.deepEqual(Object.keys(mac), ['size-off', 'size-on-common', 'size-on-visual', 'size-on-media', 'size-on-screen', 'size-on-avail', 'size-on-outer', 'size-on-dpr']);
  assert.equal(mac['size-off'][0], null);
  for (const id of Object.keys(mac).filter((id) => id !== 'size-off')) assert.equal(mac[id][0], true, id);
  assert.equal(mac['size-on-screen'][1], "1728 × 1117: not changed by rounding (the display's)");
  assert.equal(mac['size-on-outer'][1], '0 × 0: no size at all');
  // A screen that reports the page area is the rounded size: fine.
  assert.deepEqual(rows(measuredSize({ screen: (inner) => inner }))['size-on-screen'], [true, '1400 × 1000: the page size']);
  // outerWidth as the window's size, or following the page area, gives it away.
  assert.deepEqual(rows(measuredSize({ outer: [1700, 1050], window: [1700, 1050] }))['size-on-outer'], [false, "1700 × 1050: the window's own size"]);
  assert.deepEqual(rows(measuredSize({ outer: (inner) => [inner[0] + 64, inner[1] + 52] }))['size-on-outer'], [false, '1464 × 1052: changes with the page area']);
  assert.equal(rows(measuredSize({ onInner: [1464, 1068] }))['size-on-common'][0], false);
  const notRead = pageSizeChecks({ off: null, on: null, window: null });
  assert.ok(notRead.filter((c) => c.id !== 'size-off').every((c) => c.pass === false));
  assert.deepEqual(pageSizeChecks(null), []);

  const rounded = cyt();
  rounded.rows.find((r) => r.name === 'SCREEN SIZE AND COLOR DEPTH').value = '1400x1000x24';
  const eff = rows(measuredSize(), rounded, cyt());
  assert.deepEqual(eff['cyt-rounded-screen'], [true, '1400x1000x24, 17.27 bits (rounding off: 1464x1068x24, 17.27 bits)']);
  assert.equal(rows(measuredSize(), cyt(), cyt())['cyt-rounded-screen'][0], false);
});

test('a run with the rounded page size keeps its rows, checks its EFF run and hides its time zone', () => {
  const run = results();
  run.mac.probes.pageSize = measuredSize();
  run.mac.cyt.rounded = cyt();
  assert.deepEqual(validate(run), []);
  assert.ok(allChecks(run).some((c) => c.id === 'size-on-common' && c.pass === true));
  const zone = publicSection(run.mac).cyt.rounded.rows.find((r) => r.name === 'TIME ZONE');
  assert.equal(zone.value, HIDDEN);
  run.mac.cyt.rounded.rows[0].bits = 'many';
  assert.deepEqual(validate(run), ['mac.cyt.rounded.rows[0]: needs name, value, bits and oneIn']);
});

test('the cookie list passes only when the consent script loads with it off and is blocked with it on', () => {
  for (const [seen, observed, pass] of [
    [{ off: 'load', on: 'error', settledAfterMs: 2100 }, 'off: load, on: error after 2.1 s', true],
    [{ off: 'load', on: 'load', settledAfterMs: null }, 'off: load, on: load', false],
    // Blocked with it off too: a base list blocks it, so it proves nothing.
    [{ off: 'error', on: 'error', settledAfterMs: 1000 }, 'off: error, on: error after 1.0 s', false],
    [{ off: null, on: 'error', settledAfterMs: 1000 }, 'off: no report, on: error after 1.0 s', false],
    [null, 'not measured', null],
  ]) {
    assert.equal(cookieListObserved(seen), observed);
    assert.equal(cookieListPass(seen), pass);
  }
  const run = results();
  run.mac.probes.cookieList = { off: 'load', on: 'error', settledAfterMs: 3000 };
  const row = allChecks(run).find((c) => c.id === 'cookie-list');
  assert.deepEqual([row.label, row.expected, row.pass], ['Cookie list on: a listed consent script is blocked; off: it loads', 'off: load, on: error', true]);
  assert.equal(allChecks(results()).find((c) => c.id === 'cookie-list'), undefined);
});

test('the cookie page loads only the listed consent script, and the tracker page never does', () => {
  const page = probePage('t', { cookie: true });
  assert.ok(page.includes(COOKIE_PROBE.url));
  assert.ok(!page.includes('google-analytics'));
  assert.ok(!probePage('t').includes(COOKIE_PROBE.url));
  assert.ok(!probeHosts().includes(new URL(COOKIE_PROBE.url).host));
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
