// The iPhone and iPad part. It makes its own simulators, named with
// PREFIX, keeps their ids, and shuts down and deletes exactly those at the
// end, also when a step fails or the run is stopped. It never boots, shuts
// down or deletes any other simulator, and never runs "delete unavailable".
//
// Pages are opened the way release-smoke.sh opens one: the app's saved tabs
// (tabs.json) name the page before a launch. The probe page reports to the
// local server as data. Safari's own browser name is read by opening a local
// page in the simulator's Safari with `simctl openurl`. Cover Your Tracks' verdicts can only be seen on the
// screen there, so they are kept as screenshots, not read.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { CYT_URL } from './cyt.mjs';
import { probeSet, trackerOutcome } from './report.mjs';

export const PREFIX = 'ro-privacy-report-';
const UDID = /^[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$/;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** `xcrun simctl`, synchronous, so the exit path can use it too. */
export function realSimctl(args, { timeoutMs = 120_000 } = {}) {
  const run = spawnSync('xcrun', ['simctl', ...args], { encoding: 'utf8', timeout: timeoutMs, maxBuffer: 64 * 1024 * 1024 });
  return { code: run.status ?? 1, stdout: run.stdout ?? '', stderr: run.stderr ?? String(run.error ?? '') };
}

function versionKey(version) {
  return String(version).split('.').map((n) => Number(n) || 0);
}

function newer(a, b) {
  const x = versionKey(a);
  const y = versionKey(b);
  for (let i = 0; i < Math.max(x.length, y.length); i += 1) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
  }
  return 0;
}

/** The device type and runtime to make, from `simctl list -j devicetypes runtimes`: the newest iOS, and a Pro model. */
export function pickDevice(listing, kind) {
  const family = kind === 'iphone' ? 'iPhone' : 'iPad';
  const preferred = kind === 'iphone' ? /^iPhone \d+ Pro$/ : /^iPad Pro 13-inch/;
  const runtimes = (listing.runtimes ?? [])
    .filter((r) => r.isAvailable && r.platform === 'iOS')
    .sort((a, b) => newer(b.version, a.version) || a.identifier.length - b.identifier.length);
  for (const runtime of runtimes) {
    const types = (runtime.supportedDeviceTypes ?? []).filter((t) => t.productFamily === family);
    // The newest Pro model, and its plain variant over one that names a memory size.
    const plain = (t) => !/\)\s*\(/.test(t.name);
    const best = types
      .filter((t) => preferred.test(t.name))
      .sort((a, b) => plain(b) - plain(a) || b.name.localeCompare(a.name, 'en', { numeric: true }))[0] ?? types[0];
    if (best) return { kind, deviceTypeId: best.identifier, model: best.name, runtimeId: runtime.identifier, runtime: runtime.name };
  }
  return null;
}

/** The names of all simulators, by id, or null when simctl cannot list them. */
function namesById(simctl) {
  const listed = simctl(['list', '-j', 'devices'], { timeoutMs: 60_000 });
  if (listed.code !== 0) return null;
  const names = new Map();
  for (const devices of Object.values(JSON.parse(listed.stdout).devices ?? {})) {
    for (const device of devices) names.set(device.udid, device.name);
  }
  return names;
}

/**
 * Shuts down and deletes the simulators this run made, and nothing else.
 * Synchronous. Returns what it did to each, as plain data.
 */
export function cleanupSimulators(simctl, created, log = () => {}) {
  const names = namesById(simctl);
  const done = [];
  for (const sim of created) {
    if (!UDID.test(sim.udid) || !sim.name.startsWith(PREFIX)) {
      log(`not deleting ${sim.udid}: not one of this run's simulators`);
      done.push({ udid: sim.udid, deleted: false, reason: 'not ours' });
      continue;
    }
    const now = names?.get(sim.udid);
    if (names && now === undefined) {
      done.push({ udid: sim.udid, deleted: false, reason: 'already gone' });
      continue;
    }
    if (now !== undefined && now !== sim.name) {
      log(`not deleting ${sim.udid}: it is now called "${now}"`);
      done.push({ udid: sim.udid, deleted: false, reason: 'renamed' });
      continue;
    }
    simctl(['shutdown', sim.udid], { timeoutMs: 120_000 });
    const removed = simctl(['delete', sim.udid], { timeoutMs: 120_000 });
    log(removed.code === 0 ? `deleted simulator ${sim.name}` : `could not delete simulator ${sim.name}: ${removed.stderr.trim()}`);
    done.push({ udid: sim.udid, deleted: removed.code === 0, reason: removed.code === 0 ? null : removed.stderr.trim() });
  }
  return done;
}

/** This run's simulators that still exist; empty after a clean end. */
export function leftovers(simctl, runId) {
  const names = namesById(simctl);
  if (!names) return null;
  return [...names.entries()].filter(([, name]) => name.startsWith(PREFIX) && name.endsWith(runId)).map(([udid, name]) => ({ udid, name }));
}

/**
 * Makes one simulator per plan, runs `body` with them, and always cleans up.
 * `registry` is shared with the caller's signal handler, which calls
 * cleanupSimulators on it when the run is stopped.
 */
export async function withTemporarySimulators({ simctl, plans, runId, registry, log = () => {} }, body) {
  try {
    for (const plan of plans) {
      const name = `${PREFIX}${plan.kind}-${runId}`;
      const made = simctl(['create', name, plan.deviceTypeId, plan.runtimeId], { timeoutMs: 120_000 });
      const udid = made.stdout.trim();
      if (made.code !== 0 || !UDID.test(udid)) throw new Error(`could not make the ${plan.kind} simulator: ${made.stderr.trim()}`);
      registry.simulators.push({ kind: plan.kind, name, udid });
      log(`made simulator ${name} (${plan.model}, ${plan.runtime})`);
    }
    return await body(registry.simulators.slice());
  } finally {
    registry.cleanup = cleanupSimulators(simctl, registry.simulators, log);
    registry.simulators.length = 0;
  }
}

function seedTabs(support, url, title) {
  rmSync(support, { recursive: true, force: true });
  mkdirSync(support, { recursive: true });
  writeFileSync(path.join(support, 'tabs.json'), `${JSON.stringify({ tabs: [{ url, title }], active: 0 })}\n`);
}

/** Whether the saved tabs show EFF's results page: true, false, or null when nothing names EFF. */
function savedCytPath(support) {
  if (!existsSync(support)) return null;
  let seen = null;
  for (const file of readdirSync(support)) {
    if (!file.endsWith('.json')) continue;
    const text = readFileSync(path.join(support, file), 'utf8');
    if (/coveryourtracks\.eff\.org\/results/.test(text)) return true;
    if (/coveryourtracks\.eff\.org/.test(text)) seen = false;
  }
  return seen;
}

function must(result, what) {
  if (result.code !== 0) throw new Error(`${what}: ${result.stderr.trim() || `exit ${result.code}`}`);
  return result.stdout;
}

/** How long a launch may take to show its first page: past the app's 20 s wait for its rules, plus the probes' own 12 s. */
export const FIRST_PAGE_LIMIT_MS = 90_000;
/** How long Safari may take to open the page that reads its name. */
const SAFARI_LIMIT_MS = 45_000;
const SAFARI = 'com.apple.mobilesafari';

/**
 * Opens the local page that reads a browser's name in the simulator's own
 * Safari, with `simctl openurl`, and gives back the User-Agent header it
 * sent, or null when Safari did not load the page (a first-run screen, say).
 */
export async function readSafariUserAgent({ simctl, sim, server, log = () => {} }) {
  const tag = `${sim.kind}-safari`;
  const opened = simctl(['openurl', sim.udid, `${server.bases.ip}ua?tag=${tag}`], { timeoutMs: 60_000 });
  if (opened.code !== 0) {
    log(`${sim.kind}: could not open Safari: ${opened.stderr.trim() || `exit ${opened.code}`}`);
    return null;
  }
  const request = await server.waitRequest('ua', tag, SAFARI_LIMIT_MS);
  simctl(['terminate', sim.udid, SAFARI], { timeoutMs: 30_000 });
  return request?.userAgent ?? null;
}

/** The app's saved settings with "Round page size" on, as its Settings switch keeps them; the rest are the defaults. */
export const ROUNDED_SETTINGS = { searchEngine: 'duckduckgo', contentBlocking: true, roundPageSize: true };

/**
 * The size a light probe page reads, launched with "Round page size" off
 * (the app's defaults) and then on (saved in its settings before the
 * launch). Contacts nothing but the local server. Gives back
 * `{ off, on }`, each the page's size report or null.
 */
export async function measureSizes({ simctl, sim, bundleId, support, server, shot = () => null, log = () => {} }) {
  const sizes = { off: null, on: null };
  for (const round of ['off', 'on']) {
    const tag = `${sim.kind}-size-${round}`;
    seedTabs(support, `${server.bases.ip}probe?tag=${tag}&light=1`, 'ro privacy report');
    if (round === 'on') writeFileSync(path.join(support, 'settings.json'), `${JSON.stringify(ROUNDED_SETTINGS)}\n`);
    must(simctl(['launch', sim.udid, bundleId], { timeoutMs: 60_000 }), 'the app did not start');
    const report = await server.waitReport(tag, FIRST_PAGE_LIMIT_MS);
    shot(`${tag}.png`);
    simctl(['terminate', sim.udid, bundleId], { timeoutMs: 30_000 });
    sizes[round] = report?.size ?? null;
    const inner = sizes[round]?.inner;
    log(`${sim.kind}, rounding ${round}: ${inner ? `page ${inner[0]} × ${inner[1]}` : 'no report from the probe page'}`);
    await sleep(1500);
  }
  return sizes;
}

/** One simulator: two probe launches (first after install, then a second), the page size with rounding off and on, Safari's own name, then Cover Your Tracks. */
export async function measureDevice({ simctl, sim, plan, app, bundleId, server, outDir, ro, today, log }) {
  const device = {
    date: today,
    ro,
    model: plan.model,
    runtime: plan.runtime,
    udid: sim.udid,
    launches: { first: null, second: null },
    safari: { userAgent: null, read: false },
    cyt: { source: 'not-run', verdicts: null, reachedResults: null, screenshots: [] },
    files: { screenshots: [] },
    errors: [],
  };
  const shot = (file) => {
    const target = path.join(outDir, file);
    if (simctl(['io', sim.udid, 'screenshot', target], { timeoutMs: 60_000 }).code === 0) {
      device.files.screenshots.push(file);
      return file;
    }
    return null;
  };
  try {
    simctl(['boot', sim.udid], { timeoutMs: 180_000 });
    must(simctl(['bootstatus', sim.udid, '-b'], { timeoutMs: 300_000 }), 'the simulator did not start');
    must(simctl(['install', sim.udid, app], { timeoutMs: 300_000 }), 'the app did not install');
    const data = must(simctl(['get_app_container', sim.udid, bundleId, 'data']), 'no app data folder').trim();
    const support = path.join(data, 'Library', 'Application Support', bundleId);
    for (const launch of ['first', 'second']) {
      const tag = `${sim.kind}-${launch}`;
      // On the first launch the app makes its blocking rules, and holds
      // pages until they are ready (at most 20 s). The page is asked for
      // once; the time from launch to its request is the wait people see.
      seedTabs(support, `${server.bases.ip}probe?tag=${tag}`, 'ro privacy report');
      const launchedAt = server.now();
      must(simctl(['launch', sim.udid, bundleId], { timeoutMs: 60_000 }), 'the app did not start');
      // The app stays open until its page has reported, or the limit passed.
      const report = await server.waitReport(tag, FIRST_PAGE_LIMIT_MS);
      const request = server.pageRequest(tag);
      const screenshot = shot(`${sim.kind}-${launch}-launch.png`);
      simctl(['terminate', sim.udid, bundleId], { timeoutMs: 30_000 });
      const firstPageMs = request ? Math.max(0, request.t - launchedAt) : null;
      device.launches[launch] = report || request
        ? {
            userAgent: { header: request?.userAgent ?? null, navigator: report?.userAgent ?? null },
            gpc: { header: request?.gpc ?? null, navigator: report?.globalPrivacyControl ?? null },
            platform: report?.platform ?? null,
            trackers: probeSet(report),
            firstPageMs,
            screenshot,
          }
        : null;
      const outcome = trackerOutcome(probeSet(report));
      log(`${sim.kind}, ${launch} launch: ${report ? `trackers ${outcome}` : 'no report from the probe page'}${firstPageMs === null ? '' : `; first page ${(firstPageMs / 1000).toFixed(1)} s after launch`}`);
      await sleep(1500);
    }
    device.sizes = await measureSizes({ simctl, sim, bundleId, support, server, shot, log });
    device.safari.userAgent = await readSafariUserAgent({ simctl, sim, server, log });
    device.safari.read = device.safari.userAgent !== null;
    log(`${sim.kind}, Safari: ${device.safari.read ? 'its browser name was read' : 'could not read Safari'}`);
    seedTabs(support, CYT_URL, 'Cover Your Tracks');
    must(simctl(['launch', sim.udid, bundleId], { timeoutMs: 60_000 }), 'the app did not start');
    device.cyt.source = 'screenshot-only';
    let waited = 0;
    for (const at of [45, 75, 100]) {
      await sleep((at - waited) * 1000);
      waited = at;
      const file = shot(`${sim.kind}-cyt-${at}s.png`);
      if (file) device.cyt.screenshots.push(file);
    }
    simctl(['terminate', sim.udid, bundleId], { timeoutMs: 30_000 });
    await sleep(1000);
    device.cyt.reachedResults = savedCytPath(support);
    log(`${sim.kind}, Cover Your Tracks: screenshots kept; results page ${device.cyt.reachedResults === true ? 'reached' : device.cyt.reachedResults === false ? 'not reached' : 'not known'}`);
  } catch (error) {
    device.errors.push(String(error.message ?? error));
    log(`${sim.kind} failed: ${error.message ?? error}`);
  } finally {
    simctl(['shutdown', sim.udid], { timeoutMs: 120_000 });
  }
  return device;
}
