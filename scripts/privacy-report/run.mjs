#!/usr/bin/env node
// cargo xtask privacy-report: measures what websites see from ro, on this
// Mac (a real test window) and in temporary iPhone and iPad simulators, and
// keeps docs/protection.html current. See docs/privacy-report.md.

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { CYT_HOSTS } from './lib/cyt.mjs';
import { localDay } from './lib/format.mjs';
import { existingFolders, measureMac, planDataCleanup, removePlanned } from './lib/mac.mjs';
import { applyRegions, renderRegions, skeleton } from './lib/page.mjs';
import { COOKIE_PROBE, PROBES, probeHosts } from './lib/probes.mjs';
import { SCHEMA, allChecks, diffPublished, mergePublished, summarize, validate } from './lib/report.mjs';
import { startServer } from './lib/server.mjs';
import { PREFIX, cleanupSimulators, leftovers, measureDevice, pickDevice, realSimctl, withTemporarySimulators } from './lib/simulators.mjs';

const ROOT = path.resolve(fileURLToPath(new URL('../..', import.meta.url)));
const DOCS_PAGE = path.join(ROOT, 'docs', 'protection.html');
const DOCS_DATA = path.join(ROOT, 'docs', 'protection-data.json');
const INSTALLED_APP = '/Applications/ro.app';
const MAC_LIMIT_MS = 15 * 60_000;
const DEVICE_LIMIT_MS = 12 * 60_000;
const BUILD_LIMIT_MS = 90 * 60_000;

export const USAGE = `usage: cargo xtask privacy-report [options]

Measures what websites see from ro and compares it with docs/protection.html.

  --mac-only, --no-simulators  measure the Mac only
  --out DIR                    where to write the results (default: target/privacy-report/<date and time>)
  --write-docs                 also update docs/protection.html and docs/protection-data.json
  --yes                        start without waiting for Enter
  --no-build                   use the apps built last time
  --from DIR                   measure nothing: use the results.json in DIR (with --write-docs, publish it)
  --docs-only                  measure nothing: render the page from the published data (shows the stale line when due)
  --help                       show this`;

/** The command line, as options; throws with a plain message when it is wrong. */
export function parseArgs(argv) {
  const options = { simulators: true, out: null, writeDocs: false, yes: false, build: true, from: null, docsOnly: false, help: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const value = () => {
      const next = argv[i + 1];
      if (!next || next.startsWith('--')) throw new Error(`${arg} needs a folder`);
      i += 1;
      return next;
    };
    switch (arg) {
      case '--mac-only':
      case '--no-simulators':
        options.simulators = false;
        break;
      case '--out':
        options.out = value();
        break;
      case '--write-docs':
        options.writeDocs = true;
        break;
      case '--yes':
        options.yes = true;
        break;
      case '--no-build':
        options.build = false;
        break;
      case '--from':
        options.from = value();
        break;
      case '--docs-only':
        options.docsOnly = true;
        break;
      case '--help':
      case '-h':
        options.help = true;
        break;
      default:
        throw new Error(`unknown option ${arg}`);
    }
  }
  if (options.from && options.docsOnly) throw new Error('use --from or --docs-only, not both');
  return options;
}

/** Refuses an output folder inside docs/: results are published only by --write-docs. */
export function checkOutDir(root, out) {
  const resolved = path.resolve(root, out);
  const docs = path.join(root, 'docs');
  if (resolved === docs || resolved.startsWith(docs + path.sep)) throw new Error('the output folder cannot be inside docs/');
  return resolved;
}

function stamp(date) {
  const pad = (n) => String(n).padStart(2, '0');
  return `${localDay(date)}_${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}`;
}

const say = (line = '') => process.stdout.write(`${line}\n`);
let runLog = null;
const log = (line) => {
  const text = `  ${line}`;
  say(text);
  if (runLog) runLog.push(`[${new Date().toISOString()}] ${line}`);
};

function read(cmd, args, options = {}) {
  const run = spawnSync(cmd, args, { encoding: 'utf8', cwd: ROOT, ...options });
  return run.status === 0 ? run.stdout.trim() : null;
}

function plistValue(file, key) {
  return read('plutil', ['-extract', key, 'raw', '-o', '-', file]);
}

function installedAppStamp() {
  try {
    const info = statSync(path.join(INSTALLED_APP, 'Contents', 'Info.plist'));
    return `${info.mtimeMs}:${info.size}`;
  } catch {
    return null;
  }
}

/** Runs one build step with its own log file and time limit; stops only the process it started. */
function build(label, cmd, args, { env, logFile }) {
  return new Promise((resolve, reject) => {
    const started = Date.now();
    log(`${label}...`);
    const out = [];
    const child = spawn(cmd, args, { cwd: ROOT, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
    child.stdout.on('data', (d) => out.push(d));
    child.stderr.on('data', (d) => out.push(d));
    const timer = setTimeout(() => {
      log(`${label}: over ${BUILD_LIMIT_MS / 60000} minutes, stopping it`);
      try {
        process.kill(child.pid, 'SIGTERM');
      } catch {
        // gone
      }
    }, BUILD_LIMIT_MS);
    child.on('exit', (code) => {
      clearTimeout(timer);
      writeFileSync(logFile, Buffer.concat(out));
      const minutes = ((Date.now() - started) / 60000).toFixed(1);
      if (code === 0) {
        log(`${label}: done in ${minutes} min`);
        resolve();
      } else {
        reject(new Error(`${label} failed (see ${logFile})`));
      }
    });
    child.on('error', (error) => {
      clearTimeout(timer);
      reject(new Error(`${label} could not start: ${error.message}`));
    });
  });
}

function waitForEnter(question) {
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin, output: process.stdout });
    // Nothing has started yet, so Ctrl-C here only ends the run.
    rl.on('SIGINT', () => {
      rl.close();
      say('\nStopped before anything started.');
      process.exit(130);
    });
    rl.question(question, () => {
      rl.close();
      resolve();
    });
  });
}

function writeJson(file, value) {
  writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
}

function readPublished() {
  if (!existsSync(DOCS_DATA)) return null;
  const data = JSON.parse(readFileSync(DOCS_DATA, 'utf8'));
  const errors = validate(data, 'published');
  if (errors.length) throw new Error(`docs/protection-data.json is not valid: ${errors.join('; ')}`);
  return data;
}

/** Renders the page from published data; refuses when markers are wrong or anything outside them would change. */
function renderPage(data, today) {
  const before = readFileSync(DOCS_PAGE, 'utf8');
  const after = applyRegions(before, renderRegions(data, { today }));
  if (skeleton(before) !== skeleton(after)) throw new Error('the page would change outside its markers; nothing written');
  return { before, after };
}

function publish(results, today, write) {
  const published = readPublished();
  const { data, notes } = mergePublished(published, results, today);
  const errors = validate(data, 'published');
  if (errors.length) throw new Error(`the data to publish is not valid: ${errors.join('; ')}`);
  const { before, after } = renderPage(data, today);
  say();
  say(write ? 'Publishing:' : 'Not published (add --write-docs). It would publish:');
  for (const note of notes) say(`  ${note}`);
  if (!write) return;
  writeJson(DOCS_DATA, data);
  writeFileSync(DOCS_PAGE, after);
  say(before === after ? '  docs/protection.html: no change' : '  docs/protection.html: updated between its markers only');
  say('  docs/protection-data.json: written');
  say('Review the change with "git diff docs/", then commit and push it.');
}

function printPlan(options, outDir) {
  const trackers = [...new Set(PROBES.filter((p) => p.kind === 'tracker').map((p) => new URL(p.url).host))];
  const controls = probeHosts().filter((h) => !trackers.includes(h));
  say('ro privacy report');
  say(`This measures what websites can see from ro, on this Mac${options.simulators ? ' and in iPhone and iPad simulators' : ''}.`);
  say();
  say('Steps:');
  if (options.build) {
    say('  1. Build the Mac test app: 15 to 25 minutes the first time, 1 to 3 minutes after that.');
    if (options.simulators) say('  2. Build ro for the simulators: 10 to 20 minutes the first time, 1 to 3 minutes after that.');
  } else {
    say('  1. No build: the apps built last time are used.');
  }
  say(`  ${options.build ? (options.simulators ? 3 : 2) : 2}. Measure: 2 to 5 minutes in a Mac test window${options.simulators ? ', then about 6 minutes in two simulators' : ''}.`);
  say();
  say('Outside sites this run contacts:');
  say(`  EFF's Cover Your Tracks test: ${CYT_HOSTS.join(', ')}`);
  say(`  Network checks that must load: ${controls.join(', ')}`);
  say(`  Known trackers the test page asks for, which ro must block: ${trackers.join(', ')}`);
  say('  If ro fails to block a tracker, that tracker is really contacted. That is the fault the test looks for.');
  say(`  One cookie consent script, loaded once while the cookie list is off: ${new URL(COOKIE_PROBE.url).host}`);
  say('  Nothing else leaves this Mac: the test pages come from a server on 127.0.0.1 that only this run knows the address of.');
  say();
  say(`Results go to ${outDir}`);
  say(options.writeDocs ? 'Afterwards docs/protection.html and docs/protection-data.json are updated.' : 'docs/ is not changed. Add --write-docs to publish.');
  say();
}

async function buildAll(options, targetDir, logs) {
  await build('Building the page code (frame)', 'pnpm', ['-C', 'frame', 'run', 'build'], { logFile: path.join(logs, 'build-frame.log') });
  await build('Building the Mac test app', 'cargo', ['build', '--locked', '-p', 'zephium-desktop', '--profile', 'protection-qa', '--features', 'adblock-qa'], {
    env: { TAURI_CONFIG: readFileSync(path.join(ROOT, 'desktop', 'tauri.protection-qa.conf.json'), 'utf8') },
    logFile: path.join(logs, 'build-mac.log'),
  });
  if (options.simulators) {
    const crate = path.join(ROOT, 'crates', 'zephium-mobile');
    const bundleId = read(path.join(crate, 'scripts', 'bundle-id.sh'), []);
    await build('Building ro for the simulators', 'xcodebuild', [
      '-project', path.join(crate, 'gen', 'apple', 'zephium-mobile.xcodeproj'),
      '-scheme', 'zephium-mobile_iOS', '-configuration', 'release', '-sdk', 'iphonesimulator',
      '-destination', 'generic/platform=iOS Simulator', '-derivedDataPath', path.join(targetDir, 'privacy-report-ios'),
      'build', 'CODE_SIGNING_ALLOWED=NO', `RO_BUNDLE_ID=${bundleId}`,
    ], { env: { PATH: `${path.join(crate, 'tools')}:${process.env.PATH}` }, logFile: path.join(logs, 'build-simulator.log') });
  }
}

function simulatorApp(targetDir) {
  const products = path.join(targetDir, 'privacy-report-ios', 'Build', 'Products', 'release-iphonesimulator');
  const found = existsSync(products) ? spawnSync('find', [products, '-maxdepth', '1', '-name', '*.app', '-type', 'd'], { encoding: 'utf8' }).stdout.trim().split('\n')[0] : '';
  return found || null;
}

function withLimit(promise, ms, what) {
  let timer;
  return Promise.race([promise, new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(`${what} reached its ${ms / 60000}-minute limit`)), ms); })]).finally(() => clearTimeout(timer));
}

async function measure(options, outDir) {
  const started = new Date();
  const today = localDay(started);
  const runId = stamp(started).replace(/[-_]/g, '');
  const label = `privacy-report-${runId}`;
  const targetDir = process.env.CARGO_TARGET_DIR ? path.resolve(process.env.CARGO_TARGET_DIR) : path.join(ROOT, 'target');
  const logs = path.join(outDir, 'logs');
  mkdirSync(logs, { recursive: true });
  runLog = [];
  printPlan(options, outDir);

  if (options.build) await buildAll(options, targetDir, logs);
  const binary = path.join(targetDir, 'protection-qa', 'zephium-desktop');
  if (!existsSync(binary)) throw new Error(`no Mac test app at ${binary}; run without --no-build`);
  const app = options.simulators ? simulatorApp(targetDir) : null;
  if (options.simulators && !app) throw new Error('no simulator app was built; run without --no-build');
  const bundleId = app ? plistValue(path.join(app, 'Info.plist'), 'CFBundleIdentifier') : null;

  say();
  if (!options.yes) {
    if (!process.stdin.isTTY) throw new Error('nobody can press Enter here; add --yes to start without waiting');
    await waitForEnter(`A test window of ro will come to the front for 2 to 5 minutes${options.simulators ? ', and then two simulators will start in the background' : ''}. Please leave the Mac alone until it is done. Press Enter to start, or Ctrl-C to stop. `);
  }

  const home = homedir();
  const registry = { harness: null, simulators: [], cleanup: null };
  const before = existingFolders(home);
  const installedBefore = installedAppStamp();
  let server = null;
  let emergencyDone = false;
  const emergency = (signal) => {
    if (emergencyDone) return;
    emergencyDone = true;
    say(`\nStopped (${signal}). Cleaning up...`);
    registry.harness?.killNow();
    cleanupSimulators(realSimctl, registry.simulators, log);
    try {
      removePlanned(home, planDataCleanup({ home, before, after: existingFolders(home), label }), log);
    } catch (error) {
      log(`could not remove the test data: ${error.message}`);
    }
    server?.close();
    process.exit(130);
  };
  process.once('SIGINT', () => emergency('Ctrl-C'));
  process.once('SIGTERM', () => emergency('SIGTERM'));

  const ro = {
    version: /^version\s*=\s*"([^"]+)"/m.exec(readFileSync(path.join(ROOT, 'desktop', 'Cargo.toml'), 'utf8'))?.[1] ?? null,
    commit: read('git', ['rev-parse', 'HEAD']),
    dirty: (read('git', ['status', '--porcelain', '--untracked-files=no']) ?? '') !== '',
  };
  const host = {
    macos: read('sw_vers', ['-productVersion']),
    safari: plistValue('/Applications/Safari.app/Contents/Info.plist', 'CFBundleShortVersionString'),
  };
  const results = {
    schema: SCHEMA,
    date: today,
    startedAt: started.toISOString(),
    finishedAt: null,
    ro,
    host,
    mac: null,
    devices: { iphone: null, ipad: null },
    notes: [
      'On iPhone and iPad, Cover Your Tracks shows its verdicts only on the screen: the simulator app has no way to hand the page over as data, so they are kept as screenshots and not read.',
      'Simulators borrow the Mac\'s chip and screen, so no fingerprint numbers are taken from them.',
    ],
    safety: {},
    checks: [],
  };

  server = await startServer({ log });
  log(`test server on 127.0.0.1:${server.port}`);
  try {
    say();
    say('On the Mac:');
    results.mac = await measureMac({ binary, root: ROOT, server, outDir, label, host, ro, today, log, limitMs: MAC_LIMIT_MS, registry });
    const after = existingFolders(home);
    const plan = planDataCleanup({ home, before, after, label });
    removePlanned(home, plan, log);
    results.safety.qaApp = { pid: registry.harness?.pid ?? null, exited: registry.harness?.exited ?? null };
    results.safety.dataFoldersRemoved = plan.remove;
    results.safety.dataFoldersLeftAsTheyWere = plan.kept;
    results.safety.dataFoldersLeft = existingFolders(home).filter((f) => !before.includes(f));

    if (options.simulators) {
      say();
      say('In simulators:');
      const listing = JSON.parse(realSimctl(['list', '-j', 'devicetypes', 'runtimes']).stdout || '{}');
      const plans = ['iphone', 'ipad'].map((kind) => pickDevice(listing, kind)).filter(Boolean);
      if (plans.length < 2) log('no suitable iPhone or iPad simulator type is installed');
      await withTemporarySimulators({ simctl: realSimctl, plans, runId, registry, log }, async (sims) => {
        for (const sim of sims) {
          const plan = plans.find((p) => p.kind === sim.kind);
          results.devices[sim.kind] = await withLimit(
            measureDevice({ simctl: realSimctl, sim, plan, app, bundleId, server, outDir, ro, today, log }),
            DEVICE_LIMIT_MS,
            `the ${sim.kind} part`,
          ).catch((error) => {
            log(error.message);
            return null;
          });
        }
      });
      results.safety.simulators = registry.cleanup;
      results.safety.simulatorsLeft = leftovers(realSimctl, runId);
    }
  } finally {
    server.close();
    results.safety.installedAppUnchanged = installedAppStamp() === installedBefore;
    results.safety.strayRequests = server.strayCount();
  }
  results.finishedAt = new Date().toISOString();
  results.checks = allChecks(results);
  writeFileSync(path.join(logs, 'run.log'), `${runLog.join('\n')}\n`);
  return results;
}

async function main(argv) {
  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    say(`error: ${error.message}`);
    say(USAGE);
    return 2;
  }
  if (options.help) {
    say(USAGE);
    return 0;
  }
  if (process.platform !== 'darwin') {
    say('error: the privacy report runs on a Mac only');
    return 2;
  }
  const today = localDay(new Date());
  if (options.docsOnly) {
    const data = readPublished();
    if (!data) throw new Error('nothing is published yet');
    const { before, after } = renderPage(data, today);
    say(before === after ? 'docs/protection.html already matches the published data.' : 'docs/protection.html would change between its markers.');
    if (options.writeDocs && before !== after) {
      writeFileSync(DOCS_PAGE, after);
      say('docs/protection.html: updated between its markers only');
    }
    return 0;
  }

  let results;
  let outDir;
  if (options.from) {
    outDir = checkOutDir(ROOT, options.from);
    results = JSON.parse(readFileSync(path.join(outDir, 'results.json'), 'utf8'));
  } else {
    outDir = checkOutDir(ROOT, options.out ?? path.join('target', 'privacy-report', stamp(new Date())));
    results = await measure(options, outDir);
  }
  const errors = validate(results, 'results');
  if (!options.from) writeJson(path.join(outDir, 'results.json'), results);
  const summary = summarize(results);
  const diff = diffPublished(readPublished(), results);
  writeFileSync(path.join(outDir, 'summary.txt'), `${[...summary, '', 'Compared with the published data:', ...diff].join('\n')}\n`);
  say();
  say('Summary:');
  for (const line of summary) say(`  ${line}`);
  say();
  say('Compared with the published data (docs/protection-data.json):');
  for (const line of diff) say(`  ${line}`);
  if (results.safety && Object.keys(results.safety).length) {
    const s = results.safety;
    say();
    say('Clean-up:');
    if (s.qaApp) say(`  test app process ${s.qaApp.pid}: ${s.qaApp.exited ? 'ended' : 'STILL RUNNING'}`);
    if (s.dataFoldersLeft) say(`  test data folders left behind: ${s.dataFoldersLeft.length ? s.dataFoldersLeft.join(', ') : 'none'}`);
    if (s.simulators) say(`  simulators deleted: ${s.simulators.filter((x) => x.deleted).length} of ${s.simulators.length}; left behind: ${s.simulatorsLeft ? s.simulatorsLeft.length : 'unknown'}`);
    say(`  installed ro app untouched: ${s.installedAppUnchanged ? 'yes' : 'CHANGED OR MISSING'}`);
  }
  say();
  say(`Everything is in ${outDir}`);
  if (errors.length) {
    say(`error: results.json does not match its schema: ${errors.join('; ')}`);
    return 2;
  }
  publish(results, today, options.writeDocs);
  return results.checks.some((c) => c.pass === false) ? 1 : 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).then(
    (code) => process.exit(code),
    (error) => {
      say(`error: ${error.message ?? error}`);
      process.exit(2);
    },
  );
}
