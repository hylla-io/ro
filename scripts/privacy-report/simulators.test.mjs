// The simulator rules as plain data: a run deletes exactly the simulators it
// made, whatever step fails, and never names any other simulator.
import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { PREFIX, ROUNDED_SETTINGS, cleanupSimulators, measureSizes, pickDevice, withTemporarySimulators } from './lib/simulators.mjs';

const OTHERS = {
  'AAAAAAAA-0000-0000-0000-000000000001': 'iPhone 17 Pro',
  'AAAAAAAA-0000-0000-0000-000000000002': 'iPhone 17e',
  'AAAAAAAA-0000-0000-0000-000000000003': 'ro-test-fresh',
  'AAAAAAAA-0000-0000-0000-000000000004': `${PREFIX}iphone-older-run`,
};

/** A fake simctl: a device table, a log of calls, and a step that fails. */
function fakeSimctl(failAt) {
  const devices = new Map(Object.entries(OTHERS));
  const calls = [];
  let made = 0;
  const simctl = (args) => {
    calls.push(args);
    const [verb] = args;
    if (failAt === `${verb}#${calls.filter((c) => c[0] === verb).length}`) return { code: 1, stdout: '', stderr: `${verb} failed` };
    if (verb === 'create') {
      made += 1;
      const udid = `BBBBBBBB-0000-0000-0000-00000000000${made}`;
      devices.set(udid, args[1]);
      return { code: 0, stdout: `${udid}\n`, stderr: '' };
    }
    if (verb === 'delete') {
      devices.delete(args[1]);
      return { code: 0, stdout: '', stderr: '' };
    }
    if (verb === 'list') {
      return { code: 0, stdout: JSON.stringify({ devices: { 'iOS 27': [...devices].map(([udid, name]) => ({ udid, name })) } }), stderr: '' };
    }
    return { code: 0, stdout: '', stderr: '' };
  };
  return { simctl, calls, devices };
}

const plans = [
  { kind: 'iphone', deviceTypeId: 'iPhone-18-Pro', runtimeId: 'iOS-27-3', model: 'iPhone 18 Pro', runtime: 'iOS 27.3' },
  { kind: 'ipad', deviceTypeId: 'iPad-Pro-13', runtimeId: 'iOS-27-3', model: 'iPad Pro 13-inch (M5)', runtime: 'iOS 27.3' },
];

/** What the device stage does with simctl, in order, so a failure can land on each step. */
async function stages(simctl, sims) {
  for (const sim of sims) {
    for (const verb of ['boot', 'install', 'launch', 'io', 'terminate', 'shutdown']) {
      const done = simctl([verb, sim.udid]);
      if (done.code !== 0) throw new Error(done.stderr);
    }
  }
}

const failures = [null, 'create#1', 'create#2', 'boot#1', 'boot#2', 'install#1', 'install#2', 'launch#1', 'launch#2', 'io#2', 'shutdown#1'];

for (const failAt of failures) {
  test(`a failure at ${failAt ?? 'no step'} deletes exactly the simulators this run made`, async () => {
    const { simctl, calls, devices } = fakeSimctl(failAt);
    const registry = { simulators: [], cleanup: null };
    const run = withTemporarySimulators({ simctl, plans, runId: 'r1', registry }, (sims) => stages(simctl, sims));
    if (failAt) await assert.rejects(run);
    else await run;
    const created = calls.filter((c) => c[0] === 'create').length - (failAt?.startsWith('create') ? 1 : 0);
    const madeIds = [...Array(created).keys()].map((i) => `BBBBBBBB-0000-0000-0000-00000000000${i + 1}`);
    const deleted = calls.filter((c) => c[0] === 'delete').map((c) => c[1]);
    assert.deepEqual(deleted, madeIds);
    assert.deepEqual(registry.cleanup.map((c) => c.deleted), madeIds.map(() => true));
    assert.deepEqual(Object.fromEntries(devices), OTHERS, 'every other simulator is still there');
    for (const udid of Object.keys(OTHERS)) {
      assert.ok(!calls.some((c) => c.includes(udid)), `no call names ${OTHERS[udid]}`);
    }
    assert.ok(!calls.some((c) => c.includes('unavailable')), 'never "delete unavailable"');
    assert.deepEqual(registry.simulators, []);
  });
}

test('cleanup refuses a simulator that is not this run\'s or was renamed', () => {
  const { simctl, calls } = fakeSimctl(null);
  const out = cleanupSimulators(simctl, [
    { udid: 'AAAAAAAA-0000-0000-0000-000000000001', name: 'iPhone 17 Pro' },
    { udid: 'AAAAAAAA-0000-0000-0000-000000000003', name: `${PREFIX}iphone-r1` },
    { udid: 'not-a-udid', name: `${PREFIX}ipad-r1` },
  ]);
  assert.deepEqual(out.map((o) => o.reason), ['not ours', 'renamed', 'not ours']);
  assert.ok(!calls.some((c) => c[0] === 'delete' || c[0] === 'shutdown'));
});

test('the newest iOS and a Pro model are picked', () => {
  const type = (name, family) => ({ identifier: name.replace(/\W/g, '-'), name, productFamily: family });
  const listing = {
    runtimes: [
      { identifier: 'r-27-2', name: 'iOS 27.2', version: '27.2', platform: 'iOS', isAvailable: true, supportedDeviceTypes: [type('iPhone 18 Pro', 'iPhone')] },
      { identifier: 'r-27-3', name: 'iOS 27.3', version: '27.3', platform: 'iOS', isAvailable: true, supportedDeviceTypes: [type('iPhone 17 Pro', 'iPhone'), type('iPhone 18 Pro', 'iPhone'), type('iPhone Air', 'iPhone'), type('iPad Air 11-inch (M4)', 'iPad'), type('iPad Pro 13-inch (M5)', 'iPad')] },
      { identifier: 'r-28-0', name: 'iOS 28.0', version: '28.0', platform: 'iOS', isAvailable: false, supportedDeviceTypes: [type('iPhone 19 Pro', 'iPhone')] },
    ],
  };
  assert.deepEqual(pickDevice(listing, 'iphone'), { kind: 'iphone', deviceTypeId: 'iPhone-18-Pro', model: 'iPhone 18 Pro', runtimeId: 'r-27-3', runtime: 'iOS 27.3' });
  assert.equal(pickDevice(listing, 'ipad').model, 'iPad Pro 13-inch (M5)');
  assert.equal(pickDevice({ runtimes: [] }, 'ipad'), null);
});

test('the page size is read with rounding off, then on from the saved settings', async () => {
  const support = path.join(mkdtempSync(path.join(tmpdir(), 'ro-sizes-')), 'support');
  const settingsAtLaunch = [];
  const simctl = (args) => {
    if (args[0] === 'launch') {
      const file = path.join(support, 'settings.json');
      settingsAtLaunch.push(existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null);
    }
    return { code: 0, stdout: '', stderr: '' };
  };
  const seen = { 'ipad-size-off': [1056, 975], 'ipad-size-on': [1000, 900] };
  const server = { bases: { ip: 'http://127.0.0.1:1/x/' }, waitReport: async (tag) => ({ size: { inner: seen[tag] } }) };
  try {
    const sizes = await measureSizes({ simctl, sim: { kind: 'ipad', udid: 'U' }, bundleId: 'b', support, server });
    assert.deepEqual(sizes, { off: { inner: [1056, 975] }, on: { inner: [1000, 900] } });
    assert.deepEqual(settingsAtLaunch, [null, ROUNDED_SETTINGS]);
    assert.match(readFileSync(path.join(support, 'tabs.json'), 'utf8'), /probe\?tag=ipad-size-on&light=1/);
  } finally {
    rmSync(path.dirname(support), { recursive: true, force: true });
  }
});
