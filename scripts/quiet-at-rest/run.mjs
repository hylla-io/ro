#!/usr/bin/env node
// ro at rest: does a fresh ro, left alone with one blank window, contact any
// host that is not on scripts/quiet-at-rest/allowed-hosts.json?
//
//   node scripts/quiet-at-rest/run.mjs judge --dir DIR [--out DIR]
//     Parse and judge logs that were already recorded (DIR/proxy.jsonl and
//     DIR/packets.txt). Starts nothing and changes nothing; try it with
//     --dir scripts/quiet-at-rest/fixtures/pass.
//
//   node scripts/quiet-at-rest/run.mjs record --binary PATH --out DIR [--minutes 10] [--manual-proxy]
//     The nightly run. Only on a GitHub-hosted macOS runner: it refuses
//     anywhere else, so it never starts an app on a person's Mac. It starts a
//     recording proxy and a packet capture (sudo tcpdump on PKTAP), starts the
//     protection QA build of ro with a throwaway profile, waits until it is
//     ready, leaves it alone for the given minutes, quits it, and judges.
//     With --manual-proxy, the recording proxy is set as ro's own HTTP proxy
//     (Settings › General) instead of in the environment: a first start sets
//     it and quits, unrecorded; the recorded start then reads it from the
//     profile. Any connection of ro's that is not to the proxy fails the run.
//
// Exit codes: 0 pass; 1 ro contacted a host off the list; 2 the run or a
// witness failed, so nothing was proven.

import { spawn } from 'node:child_process';
import { createWriteStream, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { judge, parseAllowList, parseProxyLog, summary } from './judge.mjs';
import { startRecordingProxy } from './proxy.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ALLOW_LIST = path.join(HERE, 'allowed-hosts.json');
// The QA build's binary, and WebKit's helpers (the kernel keeps 16 characters
// of a name: com.apple.WebKit.Networking is "com.apple.WebKit").
export const APP_NAMES = ['ro-desktop', 'com.apple.WebKit'];
const READY_MS = 6 * 60_000;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export function parseArguments(argv) {
  const [command, ...rest] = argv;
  const options = { command, minutes: 10, manualProxy: false };
  for (let index = 0; index < rest.length; index += 1) {
    const flag = rest[index];
    const value = rest[index + 1];
    if (flag === '--manual-proxy') {
      options.manualProxy = true;
      continue;
    }
    if (!['--dir', '--out', '--binary', '--minutes'].includes(flag) || value === undefined || value.startsWith('--')) {
      throw new Error(`unknown or incomplete option ${flag}`);
    }
    options[flag.slice(2)] = flag === '--minutes' ? Number(value) : value;
    index += 1;
  }
  if (command === 'judge' && !options.dir) throw new Error('judge needs --dir');
  if (command === 'record' && (!options.binary || !options.out)) throw new Error('record needs --binary and --out');
  if (!['judge', 'record'].includes(command)) throw new Error('the command is judge or record');
  if (!(options.minutes > 0)) throw new Error('--minutes must be a positive number');
  return options;
}

/** Recording starts an app and a root packet capture: only on a hosted runner. */
export function mayRecord(env, platform) {
  return env.GITHUB_ACTIONS === 'true' && env.RUNNER_ENVIRONMENT === 'github-hosted' && platform === 'darwin';
}

function context(minutes, appStatus) {
  const image = [process.env.ImageOS, process.env.ImageVersion].filter(Boolean).join(' ');
  return {
    date: new Date().toISOString().slice(0, 10),
    commit: process.env.GITHUB_SHA ?? '',
    runner: image ? `GitHub-hosted ${image}` : '',
    minutes,
    appStatus,
  };
}

function judgeFiles(dir, { proxyPid, proxyPort, manualProxy } = {}) {
  const allow = parseAllowList(readFileSync(ALLOW_LIST, 'utf8'));
  const proxyEvents = parseProxyLog(readFileSync(path.join(dir, 'proxy.jsonl'), 'utf8'));
  const packetsText = readFileSync(path.join(dir, 'packets.txt'), 'utf8');
  const meta = (() => {
    try {
      return JSON.parse(readFileSync(path.join(dir, 'run.json'), 'utf8'));
    } catch {
      return {};
    }
  })();
  return judge({ allow, proxyEvents, packetsText, appNames: APP_NAMES, proxyPid: proxyPid ?? meta.proxyPid, proxyPort: proxyPort ?? meta.proxyPort, manualProxy: manualProxy ?? Boolean(meta.manualProxy) });
}

function writeResults(out, verdict, info) {
  mkdirSync(out, { recursive: true });
  // The connection log: one line per host, no payloads.
  writeFileSync(path.join(out, 'connections.jsonl'), verdict.contacted.map((item) => JSON.stringify(item)).join('\n') + (verdict.contacted.length ? '\n' : ''));
  writeFileSync(path.join(out, 'summary.md'), summary({ verdict, ...info }));
}

function exitCode(verdict) {
  if (verdict.problems.length) return 1;
  return verdict.broken.length ? 2 : 0;
}

/**
 * Starts the QA build with a throwaway profile named by `label`. Resolves
 * `ready` with the driver's ready or error message; `exit` when it ends.
 */
function launch(binary, label, env, appLog) {
  const app = spawn(path.resolve(binary), ['--blocker-bench', '--blocker-bench-protection=on', `--blocker-bench-session=${label}`], { env, stdio: ['pipe', 'pipe', 'pipe'] });
  const state = { exited: null };
  const exit = new Promise((resolve) => app.on('exit', (code, signal) => resolve((state.exited = { code, signal }))));
  const replies = new Map();
  const ready = new Promise((resolve) => {
    let buffer = '';
    app.stdout.on('data', (data) => {
      appLog.write(data);
      buffer += data.toString();
      for (let at = buffer.indexOf('\n'); at >= 0; at = buffer.indexOf('\n')) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 1);
        const mark = line.indexOf('@bench ');
        if (mark < 0) continue;
        try {
          const message = JSON.parse(line.slice(mark + 7));
          if (message.event === 'ready' || message.event === 'error') resolve(message);
          if (message.id !== undefined && replies.has(message.id)) replies.get(message.id)(message);
        } catch {
          // not a protocol line
        }
      }
    });
    exit.then(() => resolve({ event: 'error', message: 'the app ended before it was ready' }));
    setTimeout(() => resolve({ event: 'error', message: `not ready within ${READY_MS / 60_000} minutes` }), READY_MS);
  });
  app.stderr.on('data', (data) => appLog.write(data));
  /** Sends one driver command and waits up to 30 s for its reply. */
  const send = (command) =>
    new Promise((resolve) => {
      replies.set(command.id, resolve);
      app.stdin.write(`${JSON.stringify(command)}\n`);
      setTimeout(() => resolve({ ok: false, error: 'no reply in 30 s' }), 30_000);
    });
  return { app, exit, ready, send, state };
}

/** Quits the app, or stops it by its own process id after 30 s. */
async function quit(launched) {
  if (launched.state.exited) return 'The app ended early.';
  launched.app.stdin.write(`${JSON.stringify({ op: 'quit', id: 1 })}\n`);
  await Promise.race([launched.exit, sleep(30_000)]);
  if (launched.state.exited) return 'The app quit when asked.';
  // Stopped by its own process id, which this script started.
  launched.app.kill('SIGKILL');
  await Promise.race([launched.exit, sleep(5000)]);
  return 'The app did not quit in 30 s and was stopped.';
}

/**
 * The unrecorded first start for --manual-proxy: sets the recording proxy as
 * ro's own HTTP proxy in the throwaway profile, then quits.
 */
async function setManualProxy(binary, label, env, port, appLog) {
  const launched = launch(binary, label, env, appLog);
  const started = await launched.ready;
  if (started.event !== 'ready') {
    await quit(launched);
    throw new Error(`the setup start did not get ready: ${started.message}`);
  }
  for (const [id, key, value] of [
    [2, 'network.proxy-address', `127.0.0.1:${port}`],
    [3, 'network.proxy', 'http'],
  ]) {
    const reply = await launched.send({ id, op: 'setting', key, value });
    if (!reply.ok) {
      await quit(launched);
      throw new Error(`the setup start could not set ${key}: ${reply.error ?? 'refused'}`);
    }
  }
  await quit(launched);
}

async function record(options) {
  if (!mayRecord(process.env, process.platform)) {
    throw new Error('record runs only on a GitHub-hosted macOS runner; here, use judge');
  }
  const out = path.resolve(options.out);
  mkdirSync(out, { recursive: true });
  const proxyLog = createWriteStream(path.join(out, 'proxy.jsonl'));
  // Only the recorded start counts; the --manual-proxy setup start does not.
  let recording = !options.manualProxy;
  const proxy = await startRecordingProxy((event) => {
    if (recording) proxyLog.write(`${JSON.stringify(event)}\n`);
  });
  writeFileSync(path.join(out, 'run.json'), JSON.stringify({ proxyPid: process.pid, proxyPort: proxy.port, manualProxy: options.manualProxy }));

  const proxyUrl = `http://127.0.0.1:${proxy.port}`;
  // With --manual-proxy the environment names no proxy: ro's own setting
  // must carry every connection, and one that ignores it goes out directly,
  // where the packet capture sees it.
  const env = { ...process.env };
  for (const name of ['HTTPS_PROXY', 'https_proxy', 'HTTP_PROXY', 'http_proxy', 'ALL_PROXY', 'all_proxy', 'NO_PROXY', 'no_proxy']) delete env[name];
  if (!options.manualProxy) {
    Object.assign(env, { HTTPS_PROXY: proxyUrl, https_proxy: proxyUrl, HTTP_PROXY: proxyUrl, http_proxy: proxyUrl, ALL_PROXY: proxyUrl, all_proxy: proxyUrl });
  }
  const label = `quiet-at-rest-${process.env.GITHUB_RUN_ID ?? Date.now()}`.slice(0, 48);
  const appLog = createWriteStream(path.join(out, 'app.log'));
  if (options.manualProxy) {
    try {
      await setManualProxy(options.binary, label, env, proxy.port, appLog);
    } catch (error) {
      await proxy.close();
      throw error;
    }
    recording = true;
  }

  // Headers only: the text tcpdump prints, never written as a capture file.
  const packetsFile = createWriteStream(path.join(out, 'packets.txt'));
  const capture = spawn('sudo', ['-n', 'tcpdump', '-i', 'pktap,all', '-k', 'NPD', '-n', '-tttt', '-l', 'tcp or udp'], { stdio: ['ignore', 'pipe', 'pipe'] });
  capture.stdout.pipe(packetsFile);
  const listening = new Promise((resolve) => {
    let text = '';
    capture.stderr.on('data', (data) => {
      text += data.toString();
      if (/listening on/.test(text)) resolve(true);
    });
    capture.on('exit', () => resolve(false));
    setTimeout(() => resolve(false), 30_000);
  });
  if (!(await listening)) {
    await proxy.close();
    throw new Error('the packet capture did not start');
  }

  const launched = launch(options.binary, label, env, appLog);
  let appStatus;
  const started = await launched.ready;
  if (started.event === 'ready') {
    console.log(`ro is ready (pid ${launched.app.pid}); leaving it alone for ${options.minutes} minutes`);
    await Promise.race([sleep(options.minutes * 60_000), launched.exit]);
    appStatus = launched.state.exited ? `The app ended early (${launched.state.exited.code ?? launched.state.exited.signal}).` : await quit(launched);
  } else {
    appStatus = `The app did not reach its rest state: ${started.message}.`;
    if (!launched.state.exited) {
      launched.app.kill('SIGKILL');
      await Promise.race([launched.exit, sleep(5000)]);
    }
  }

  await sleep(5000);
  // sudo passes the signal on to tcpdump, which flushes and ends.
  await new Promise((resolve) => {
    const stop = spawn('sudo', ['-n', 'kill', '-INT', String(capture.pid)], { stdio: 'ignore' });
    stop.on('exit', resolve);
  });
  await Promise.race([new Promise((resolve) => capture.on('exit', resolve)), sleep(15_000)]);
  await new Promise((resolve) => packetsFile.end(resolve));
  await proxy.close();
  await new Promise((resolve) => proxyLog.end(resolve));
  appLog.end();

  const verdict = judgeFiles(out, { proxyPid: process.pid, proxyPort: proxy.port, manualProxy: options.manualProxy });
  if (started.event !== 'ready' || launched.state.exited?.code) {
    verdict.broken.push(appStatus);
    verdict.ok = false;
  }
  writeResults(out, verdict, { ...context(options.minutes, appStatus), manualProxy: options.manualProxy });
  return verdict;
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  let verdict;
  let out;
  if (options.command === 'judge') {
    verdict = judgeFiles(options.dir);
    out = options.out;
    if (out) writeResults(out, verdict, context(options.minutes, 'Judged from recorded logs.'));
    console.log(summary({ verdict, ...context(options.minutes, 'Judged from recorded logs.') }));
  } else {
    verdict = await record(options);
    console.log(readFileSync(path.join(options.out, 'summary.md'), 'utf8'));
  }
  process.exit(exitCode(verdict));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(`quiet at rest: ${error.message}`);
    process.exit(2);
  });
}
