// The Mac part's rules as plain data: which data folders a run removes, the
// command line, and how a step's setting is turned back off.
import assert from 'node:assert/strict';
import test from 'node:test';
import { RestoreFailed, planDataCleanup, pngSize, qaDataFolders, runSteps, withSetting } from './lib/mac.mjs';
import { macChecks } from './lib/report.mjs';
import { checkOutDir, parseArgs } from './run.mjs';

const home = '/Users/someone';
const [support, logs, webkit] = qaDataFolders(home);

test('folders the run made are removed; folders that were there stay, except this run\'s session', () => {
  assert.deepEqual(planDataCleanup({ home, before: [], after: [support, logs, webkit], label: 'privacy-report-1' }), { remove: [support, logs, webkit], kept: [] });
  assert.deepEqual(planDataCleanup({ home, before: [support, webkit], after: [support, logs, webkit], label: 'privacy-report-1' }), {
    remove: [logs, `${support}/qa-sessions/session-privacy-report-1`],
    kept: [support, webkit],
  });
  assert.deepEqual(planDataCleanup({ home, before: [], after: [], label: 'x' }), { remove: [], kept: [] });
  assert.throws(() => planDataCleanup({ home, before: [], after: [], label: '../ro' }));
});

test('no folder of the installed ro app is ever a candidate', () => {
  for (const folder of qaDataFolders(home)) {
    assert.match(folder, /io\.hylla\.ro\.protection-qa|ro-desktop/);
    assert.doesNotMatch(folder, /\/io\.hylla\.ro(\.savedState)?$|\/ro(\.app)?$/);
  }
});

test('the command line', () => {
  assert.deepEqual(parseArgs([]), { simulators: true, out: null, writeDocs: false, yes: false, build: true, from: null, docsOnly: false, help: false });
  assert.equal(parseArgs(['--no-simulators']).simulators, false);
  assert.equal(parseArgs(['--mac-only', '--out', 'x', '--write-docs', '--yes']).out, 'x');
  assert.throws(() => parseArgs(['--out']), /--out needs a folder/);
  assert.throws(() => parseArgs(['--sim']), /unknown option --sim/);
  assert.throws(() => parseArgs(['--from', 'a', '--docs-only']), /not both/);
});

test('results are never written into docs/', () => {
  assert.throws(() => checkOutDir('/repo', 'docs'), /inside docs/);
  assert.throws(() => checkOutDir('/repo', 'docs/run'), /inside docs/);
  assert.equal(checkOutDir('/repo', 'target/privacy-report/x'), '/repo/target/privacy-report/x');
  assert.equal(checkOutDir('/repo', 'docs-old'), '/repo/docs-old');
});

test('a capture\'s size is read from its PNG header, and anything else is no size', () => {
  const header = Buffer.from('89504e470d0a1a0a0000000d49484452000005b8000004600806000000', 'hex');
  assert.deepEqual(pngSize(header), [1464, 1120]);
  assert.equal(pngSize(Buffer.from('not a png at all, really not')), null);
  assert.equal(pngSize(Buffer.alloc(3)), null);
});

// The restore rules of the steps that turn a setting on, with a fake bench:
// each setting goes back to its default, the reply is checked, the app is
// asked until it shows the default, and a restore that cannot be confirmed
// stops the rest.
class FakeBench {
  constructor({ refuse = new Set() } = {}) {
    this.sent = [];
    this.refuse = refuse;
  }
  async send(command) {
    this.sent.push(command);
    if (command.op === 'setting' && this.refuse.has(command.value)) return { ok: false, error: 'refused' };
    return { ok: true };
  }
  settings() {
    return this.sent.filter((c) => c.op === 'setting').map((c) => `${c.key}=${c.value}`);
  }
}
const noWait = async () => {};

test('a setting is turned back off and confirmed off, and the step\'s result comes back', async () => {
  const app = new FakeBench();
  const asked = [];
  const result = await withSetting(app, { key: 'privacy.strict', value: 'true', restore: 'false', applied: async (n) => (asked.push(n), n === 3), wait: noWait }, async (accepted) => ({ accepted }));
  assert.deepEqual(result, { accepted: true });
  assert.deepEqual(app.settings(), ['privacy.strict=true', 'privacy.strict=false']);
  assert.deepEqual(asked, [1, 2, 3]);
});

test('a step that throws still turns its setting off, and its own error comes back', async () => {
  const app = new FakeBench();
  await assert.rejects(
    withSetting(app, { key: 'privacy.round-page-size', value: 'true', restore: 'false', applied: async () => true, wait: noWait }, async () => {
      throw new Error('the page did not open');
    }),
    /the page did not open/,
  );
  assert.deepEqual(app.settings(), ['privacy.round-page-size=true', 'privacy.round-page-size=false']);
});

test('a refused restore, or one the app never shows, fails loudly', async () => {
  const refused = new FakeBench({ refuse: new Set(['false']) });
  await assert.rejects(
    withSetting(refused, { key: 'privacy.block-cookie-banners', value: 'true', restore: 'false', applied: async () => true, wait: noWait }, async () => 1),
    (error) => error instanceof RestoreFailed && error.key === 'privacy.block-cookie-banners' && /did not accept/.test(error.message),
  );
  const stuck = new FakeBench();
  let asked = 0;
  const waits = [];
  await assert.rejects(
    withSetting(stuck, { key: 'privacy.strict', value: 'true', restore: 'false', applied: async () => (asked += 1, false), tries: 4, intervalMs: 250, wait: async (ms) => waits.push(ms) }, async () => 1),
    (error) => error instanceof RestoreFailed && /still showed it on after 4 checks/.test(error.message),
  );
  assert.equal(asked, 4);
  // Bounded: a pause between checks only, none after the last.
  assert.deepEqual(waits, [250, 250, 250]);
  // A check that throws is no confirmation either, and the step's own error is kept in the log.
  const lines = [];
  await assert.rejects(
    withSetting(new FakeBench(), { key: 'privacy.strict', value: 'true', restore: 'false', applied: async () => { throw new Error('no tab'); }, wait: noWait, log: (l) => lines.push(l) }, async () => {
      throw new Error('first');
    }),
    (error) => error instanceof RestoreFailed && /no tab/.test(error.message),
  );
  assert.ok(lines.some((l) => l.includes('first')));
});

test('a failed step is kept and the next one runs; an unconfirmed restore stops the rest', async () => {
  const ran = [];
  const out = await runSteps([
    { name: 'a', run: async () => (ran.push('a'), 1) },
    { name: 'b', run: async () => { ran.push('b'); throw new Error('b broke'); } },
    { name: 'c', run: async () => { ran.push('c'); throw new RestoreFailed('privacy.strict', 'refused'); } },
    { name: 'd', run: async () => ran.push('d') },
  ]);
  assert.deepEqual(ran, ['a', 'b', 'c']);
  assert.deepEqual(out.failed, [{ step: 'b', error: 'b broke' }]);
  assert.equal(out.restoreFailed.step, 'c');
  assert.equal(out.restoreFailed.key, 'privacy.strict');
  assert.deepEqual(out.results, { a: 1 });
});

test('a failed step and an unconfirmed restore are failing rows of the report', () => {
  const rows = macChecks({ cyt: {}, probes: {}, failedSteps: [{ step: 'cookieList', error: 'no tab' }], restoreFailed: { step: 'referrer', key: 'privacy.strict', error: 'the setting privacy.strict could not be confirmed back to its default: refused' } });
  const mine = rows.filter((r) => r.id.startsWith('mac-'));
  assert.deepEqual(mine.map((r) => [r.id, r.pass]), [['mac-settings-restored', false], ['mac-step-cookieList', false]]);
  assert.deepEqual(macChecks({ cyt: {}, probes: {}, failedSteps: [], restoreFailed: null }).filter((r) => r.id.startsWith('mac-')), []);
});
