// The Mac part's rules as plain data: which data folders a run removes, and
// the command line.
import assert from 'node:assert/strict';
import test from 'node:test';
import { planDataCleanup, pngSize, qaDataFolders } from './lib/mac.mjs';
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
    assert.match(folder, /app\.zephium\.protection-qa|zephium-desktop/);
    assert.doesNotMatch(folder, /io\.hylla\.ro|\/ro(\.app)?$/);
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
