// The Mac part: the protection QA build of ro in a real window, driven over
// its JSON line harness (desktop/src/blocker_bench.rs), in a throwaway QA
// profile. The app is started here, stopped here by its own process id, and
// the data folders it made are removed at the end.

import { spawn } from 'node:child_process';
import { createWriteStream, existsSync, readFileSync, rmSync } from 'node:fs';
import path from 'node:path';
import { CYT_URL, READ_JS, parseCytRead } from './cyt.mjs';
import { COOKIE_PROBE } from './probes.mjs';
import { expectedMacUserAgent, isCommonSize, probeSet } from './report.mjs';

const QA_IDENTIFIER = 'app.zephium.protection-qa';
const EXECUTABLE = 'zephium-desktop';
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Every folder the QA app may make in the home folder. A run removes the
 * ones it made; one that was there before is left as it was, except for this
 * run's own QA session inside it.
 */
export function qaDataFolders(home) {
  const lib = path.join(home, 'Library');
  return [
    path.join(lib, 'Application Support', QA_IDENTIFIER),
    path.join(lib, 'Logs', QA_IDENTIFIER),
    path.join(lib, 'WebKit', EXECUTABLE),
    path.join(lib, 'WebKit', QA_IDENTIFIER),
    path.join(lib, 'Caches', EXECUTABLE),
    path.join(lib, 'Caches', QA_IDENTIFIER),
    path.join(lib, 'HTTPStorages', EXECUTABLE),
    path.join(lib, 'HTTPStorages', QA_IDENTIFIER),
    path.join(lib, 'Saved Application State', `${QA_IDENTIFIER}.savedState`),
  ];
}

/** A QA session label: letters, digits and hyphens, as the app accepts. */
export function validLabel(label) {
  return /^[A-Za-z0-9-]{1,48}$/.test(label);
}

/**
 * What to remove after a run, as plain data: folders absent before and present
 * now, and, for an application-support folder that was there before, only
 * this run's session inside it.
 */
export function planDataCleanup({ home, before, after, label }) {
  if (!validLabel(label)) throw new Error('not a QA session label');
  const candidates = qaDataFolders(home);
  const remove = [];
  const kept = [];
  for (const folder of candidates) {
    if (!after.includes(folder)) continue;
    if (!before.includes(folder)) remove.push(folder);
    else kept.push(folder);
  }
  const support = candidates[0];
  if (before.includes(support) && after.includes(support)) {
    remove.push(path.join(support, 'qa-sessions', `session-${label}`));
  }
  return { remove, kept };
}

export function existingFolders(home) {
  return qaDataFolders(home).filter((folder) => existsSync(folder));
}

/** Removes exactly the planned folders, each only if it is one of the QA folders or a session inside the first. */
export function removePlanned(home, plan, log) {
  const allowed = qaDataFolders(home);
  const sessions = path.join(allowed[0], 'qa-sessions') + path.sep;
  for (const folder of plan.remove) {
    if (!allowed.includes(folder) && !folder.startsWith(sessions)) throw new Error(`refusing to remove ${folder}`);
    rmSync(folder, { recursive: true, force: true });
    log(`removed ${folder}`);
  }
}

/** The protection QA app, spoken to over stdin and stdout. */
export class Harness {
  constructor({ binary, cwd, label, logFile, log }) {
    this.binary = binary;
    this.cwd = cwd;
    this.label = label;
    this.logFile = logFile;
    this.log = log;
    this.nextId = 1;
    this.waiters = new Map();
    this.exited = null;
  }

  start() {
    const child = spawn(this.binary, ['--blocker-bench', '--blocker-bench-protection=on', `--blocker-bench-session=${this.label}`], {
      cwd: this.cwd,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.child = child;
    this.pid = child.pid;
    const out = createWriteStream(this.logFile);
    let buffer = '';
    this.readyPromise = new Promise((resolve) => {
      this.resolveReady = resolve;
    });
    this.exitPromise = new Promise((resolve) => {
      child.on('exit', (code, signal) => {
        this.exited = { code, signal };
        this.resolveReady({ event: 'error', message: `the app ended (${code ?? signal})` });
        resolve(this.exited);
      });
    });
    child.on('error', (error) => this.resolveReady({ event: 'error', message: String(error) }));
    child.stderr.on('data', (data) => out.write(data));
    child.stdout.on('data', (data) => {
      out.write(data);
      buffer += data.toString();
      let at;
      while ((at = buffer.indexOf('\n')) >= 0) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 1);
        const mark = line.indexOf('@bench ');
        if (mark < 0) continue;
        let message;
        try {
          message = JSON.parse(line.slice(mark + 7));
        } catch {
          continue;
        }
        if (message.event) {
          if (message.event === 'ready' || message.event === 'error') this.resolveReady(message);
          continue;
        }
        const waiter = this.waiters.get(message.id);
        if (waiter) {
          this.waiters.delete(message.id);
          waiter(message);
        }
      }
    });
    return this.pid;
  }

  ready(ms) {
    return Promise.race([this.readyPromise, sleep(ms).then(() => ({ event: 'error', message: `not ready within ${ms / 1000} s` }))]);
  }

  send(command, ms = 30_000) {
    if (this.exited) return Promise.resolve({ ok: false, error: 'the app has ended' });
    const id = this.nextId++;
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.waiters.delete(id);
        resolve({ id, ok: false, error: 'no reply in time' });
      }, ms);
      this.waiters.set(id, (message) => {
        clearTimeout(timer);
        resolve(message);
      });
      this.child.stdin.write(`${JSON.stringify({ ...command, id })}\n`);
    });
  }

  async eval(tab, js, ms = 10_000) {
    const reply = await this.send({ op: 'eval', tab, js, timeoutMs: ms }, ms + 3000);
    return reply.ok ? reply.value : { error: reply.error };
  }

  /** Asks the app to quit, then stops it by its own process id if it has not ended. */
  async stop() {
    if (!this.child) return;
    if (!this.exited) {
      await this.send({ op: 'quit' }, 10_000);
      this.child.stdin.end();
      await Promise.race([this.exitPromise, sleep(15_000)]);
    }
    if (!this.exited) {
      this.log(`the app did not end in 15 s; stopping process ${this.pid}`);
      try {
        process.kill(this.pid, 'SIGKILL');
      } catch {
        // already gone
      }
      await Promise.race([this.exitPromise, sleep(5000)]);
    }
  }

  /** For the exit and signal path: synchronous, by process id only. */
  killNow() {
    if (this.child && !this.exited) {
      try {
        process.kill(this.pid, 'SIGKILL');
      } catch {
        // already gone
      }
    }
  }
}

/**
 * A setting a step turned on could not be confirmed off again. The settings
 * are then no longer the defaults the Cover Your Tracks captions promise,
 * so the Mac part stops.
 */
export class RestoreFailed extends Error {
  constructor(key, why) {
    super(`the setting ${key} could not be confirmed back to its default: ${why}`);
    this.name = 'RestoreFailed';
    this.key = key;
  }
}

/**
 * Asks `applied` up to `tries` times, `intervalMs` apart, until it says
 * yes; whether it did. `wait` is the pause (a fake's in tests).
 */
export async function pollUntil(applied, { tries = 10, intervalMs = 1000, wait = sleep } = {}) {
  for (let attempt = 1; attempt <= tries; attempt += 1) {
    if (await applied(attempt)) return true;
    if (attempt < tries) await wait(intervalMs);
  }
  return false;
}

/**
 * Sets `key` to `value`, runs `body`, and always sets it back to
 * `restore`: the app's reply must accept it, and `applied` (the same probe
 * the step reads, asked again) must show the default state within `tries`.
 * Otherwise RestoreFailed is thrown, after `body`'s own error is logged.
 * `body` gets whether the app accepted the change.
 */
export async function withSetting(app, { key, value, restore, applied, tries = 10, intervalMs = 1000, wait = sleep, log = () => {} }, body) {
  let bodyError = null;
  let result;
  try {
    const reply = await app.send({ op: 'setting', key, value, timeoutMs: 10_000 }, 15_000);
    if (!reply.ok) log(`the setting ${key} was refused: ${reply.error}`);
    result = await body(reply.ok === true);
  } catch (error) {
    bodyError = error;
  }
  const back = await app.send({ op: 'setting', key, value: restore, timeoutMs: 10_000 }, 15_000);
  if (!back.ok) {
    if (bodyError) log(`the step with ${key} failed first: ${bodyError.message ?? bodyError}`);
    throw new RestoreFailed(key, `the app did not accept it (${back.error ?? 'no reason'})`);
  }
  let settled = false;
  try {
    settled = await pollUntil(applied, { tries, intervalMs, wait });
  } catch (error) {
    if (bodyError) log(`the step with ${key} failed first: ${bodyError.message ?? bodyError}`);
    throw new RestoreFailed(key, `its check failed (${error.message ?? error})`);
  }
  if (!settled) {
    if (bodyError) log(`the step with ${key} failed first: ${bodyError.message ?? bodyError}`);
    throw new RestoreFailed(key, `the app still showed it on after ${tries} checks`);
  }
  if (bodyError) throw bodyError;
  return result;
}

/**
 * Runs each step in order. A step that throws is kept as a failed step and
 * the next one runs; a RestoreFailed stops the rest, since what follows
 * would run with a setting left on.
 */
export async function runSteps(steps, log = () => {}) {
  const out = { results: {}, failed: [], restoreFailed: null };
  for (const { name, run } of steps) {
    try {
      out.results[name] = await run();
    } catch (error) {
      const message = String(error?.message ?? error);
      if (error instanceof RestoreFailed) {
        out.restoreFailed = { step: name, key: error.key, error: message };
        log(`error: ${message}; the rest of the Mac part is not run`);
        return out;
      }
      out.failed.push({ step: name, error: message });
      log(`error: the step ${name} failed: ${message}`);
    }
  }
  return out;
}

const PAGE = "return { href: location.href, ready: document.readyState, hist: history.length };";

async function until(app, tab, predicate, ms = 10_000) {
  const started = Date.now();
  let value = null;
  while (Date.now() - started < ms) {
    value = await app.eval(tab, PAGE);
    if (value && !value.error && value.ready === 'complete' && predicate(value)) return value;
    await sleep(300);
  }
  return { ...(value ?? {}), timedOut: true };
}

function search(href) {
  try {
    return new URL(href).search;
  } catch {
    return null;
  }
}

/** Opens a probe page and waits for its report. */
async function probe(app, server, tag, { privateWindow = false, light = false, cookie = false } = {}) {
  const url = `${server.bases.ip}probe?tag=${tag}${light ? '&light=1' : ''}${cookie ? '&cookie=1' : ''}`;
  const opened = await app.send({ op: 'open', url, private: privateWindow, timeoutMs: 20_000 }, 25_000);
  const report = await server.waitReport(tag, light ? 10_000 : 20_000);
  const request = server.pageRequest(tag);
  return { tab: opened.tab ?? null, report, request };
}

function gpcOf({ report, request }) {
  if (!report && !request) return null;
  return { header: request ? request.gpc : null, navigator: report ? report.globalPrivacyControl : null };
}

/**
 * Changes a setting, then opens light probe pages until one shows the
 * expected signal: the app applies a setting a few seconds after it accepts it.
 */
async function settleGpc(app, server, value, prefix, log) {
  const started = Date.now();
  const reply = await app.send({ op: 'setting', key: 'privacy.global-privacy-control', value, timeoutMs: 10_000 }, 15_000);
  const want = value === 'true';
  let last = null;
  for (let attempt = 1; attempt <= 10; attempt += 1) {
    await sleep(1000);
    const seen = await probe(app, server, `${prefix}-${attempt}`, { light: true });
    if (seen.tab) await app.send({ op: 'close', tab: seen.tab }, 10_000);
    last = gpcOf(seen);
    if (last && (last.header === '1') === want && last.navigator === want) {
      return { ...last, settledAfterMs: Date.now() - started, accepted: reply.ok === true };
    }
  }
  log(`the Global Privacy Control setting did not take effect (${value})`);
  return { ...(last ?? { header: null, navigator: null }), settledAfterMs: null, accepted: reply.ok === true };
}

/**
 * The cookie-banner list: with the app setting off, the listed consent
 * script loads; turned on, it is blocked once the list is made and attached
 * (no reload: each try is a new page). The setting is turned off again.
 */
export async function cookieList(app, server, log) {
  const key = 'privacy.block-cookie-banners';
  const once = async (tag) => {
    const seen = await probe(app, server, tag, { cookie: true });
    if (seen.tab) await app.send({ op: 'close', tab: seen.tab }, 10_000);
    return seen.report?.probes?.[COOKIE_PROBE.name]?.result ?? null;
  };
  const off = await once('mac-cookie-off');
  const started = Date.now();
  // Off again is the listed script loading again.
  const applied = async (attempt) => (await once(`mac-cookie-restore-${attempt}`)) === 'load';
  return withSetting(app, { key, value: 'true', restore: 'false', applied, log }, async (accepted) => {
    let on = null;
    let settledAfterMs = null;
    for (let attempt = 1; attempt <= 15; attempt += 1) {
      await sleep(1000);
      on = await once(`mac-cookie-on-${attempt}`);
      if (on === 'error') {
        settledAfterMs = Date.now() - started;
        break;
      }
    }
    if (on !== 'error') log('the cookie-banner list did not block the consent script');
    return { off, on, settledAfterMs, accepted };
  });
}

async function click(app, tab, id) {
  return app.eval(tab, `document.getElementById(${JSON.stringify(id)}).click(); return true;`);
}

/** The tracking-code cases: off, then on across sites, within one site, a semicolon query, and a site that keeps adding codes. */
async function trackingCodes(app, server, log) {
  const { ip, name } = server.bases;
  const out = {};
  const opened = await app.send({ op: 'open', url: `${ip}codes/a`, timeoutMs: 20_000 }, 25_000);
  const tab = opened.tab;
  if (!tab) return { error: `the test page did not open: ${opened.error ?? 'no tab'}` };
  const back = async () => {
    await app.eval(tab, 'history.back(); return true;');
    await until(app, tab, (v) => v.href === `${ip}codes/a`);
  };
  const landings = (mark, page) => server.since(mark).filter((r) => r.path === page);

  let mark = server.now();
  await click(app, tab, 'cross');
  let landed = await until(app, tab, (v) => v.href.startsWith(`${name}codes/b`));
  out.offCrossSite = {
    label: 'setting off, link to another site keeps its codes',
    expected: '?utm_source=x&id=7&fbclid=y',
    observed: search(landed.href),
    pass: search(landed.href) === '?utm_source=x&id=7&fbclid=y',
  };
  await back();

  // Off again is the link to another site keeping its codes.
  const applied = async () => {
    const check = await app.send({ op: 'open', url: `${ip}codes/a`, timeoutMs: 20_000 }, 25_000);
    if (!check.tab) return false;
    await click(app, check.tab, 'cross');
    const seen = await until(app, check.tab, (v) => v.href.startsWith(`${name}codes/b`));
    await app.send({ op: 'close', tab: check.tab }, 10_000);
    return search(seen.href) === '?utm_source=x&id=7&fbclid=y';
  };
  return withSetting(app, { key: 'privacy.remove-tracking-codes', value: 'true', restore: 'false', applied, log }, async () => {
    // The app applies the setting a few seconds after it accepts it.
    let crossAt = null;
    for (let attempt = 1; attempt <= 6; attempt += 1) {
      await sleep(1500);
      mark = server.now();
      await click(app, tab, 'cross');
      landed = await until(app, tab, (v) => v.href.startsWith(`${name}codes/b`));
      await sleep(800);
      if (search(landed.href) === '?id=7' || attempt === 6) {
        const requests = landings(mark, 'codes/b');
        crossAt = mark;
        // One history entry: a single step back is page A again.
        await app.eval(tab, 'history.back(); return true;');
        const backed = await until(app, tab, (v) => v.href === `${ip}codes/a`, 5000);
        const oneEntry = !backed.timedOut;
        out.onCrossSite = {
          label: 'setting on, link to another site loses its codes in one request and one history entry',
          expected: '?id=7, 1 request, one step back is the page before',
          observed: `${search(landed.href)}, ${requests.length} request, one step back is ${oneEntry ? 'the page before' : 'not the page before'}`,
          pass: search(landed.href) === '?id=7' && requests.length === 1 && requests[0].query === '?id=7' && oneEntry,
        };
        if (!oneEntry) await back();
        break;
      }
      await back();
    }

    mark = server.now();
    await click(app, tab, 'same');
    landed = await until(app, tab, (v) => v.href.startsWith(`${ip}codes/s`));
    out.onSameSite = {
      label: 'setting on, link within one site keeps its codes',
      expected: '?utm_source=x&id=1',
      observed: search(landed.href),
      pass: search(landed.href) === '?utm_source=x&id=1',
    };
    await back();

    await click(app, tab, 'semi');
    landed = await until(app, tab, (v) => v.href.startsWith(`${name}codes/semi`));
    out.onSemicolon = {
      label: 'setting on, a query joined with ";" (recorded, not judged)',
      expected: 'recorded only',
      observed: search(landed.href),
      pass: null,
    };
    await back();

    // ro lets a site through after three cleaned loads in ten seconds; the
    // window opened by the cross-site case closes first.
    const wait = Math.max(0, 10_500 - (server.now() - (crossAt ?? 0)));
    await sleep(wait);
    mark = server.now();
    await click(app, tab, 'loop');
    await sleep(8000);
    const final = await app.eval(tab, PAGE);
    const lands = landings(mark, 'codes/land');
    const cleaned = lands.filter((r) => !r.query.includes('utm_')).length;
    out.onReAdding = {
      label: 'setting on, a site that keeps adding codes back is let through after three tries',
      expected: '3 cleaned loads, then the codes',
      observed: `${cleaned} cleaned loads, final ${search(final.href)}`,
      pass: cleaned === 3 && String(final.href).includes('utm_source=x'),
    };
    await app.send({ op: 'close', tab }, 10_000);
    return out;
  });
}

/** What a page reads about its own size and the screen. */
export const SIZE_JS = "const v = window.visualViewport; return { inner: [innerWidth, innerHeight], outer: [outerWidth, outerHeight], screen: [screen.width, screen.height], avail: [screen.availWidth, screen.availHeight], dpr: devicePixelRatio, visual: v ? [v.width, v.height, v.scale] : null, media: matchMedia('(width: ' + innerWidth + 'px) and (height: ' + innerHeight + 'px)').matches };";

/** A PNG's width and height in pixels, from its header; null if it is not one. */
export function pngSize(bytes) {
  if (!bytes || bytes.length < 24 || bytes.readUInt32BE(12) !== 0x49484452) return null;
  return [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
}

async function readSize(app, server, tag) {
  const opened = await app.send({ op: 'open', url: `${server.bases.ip}probe?tag=${tag}&light=1`, timeoutMs: 20_000 }, 25_000);
  if (!opened.tab) return { error: opened.error ?? 'no tab' };
  const size = await app.eval(opened.tab, SIZE_JS);
  return { ...size, tab: opened.tab };
}

/**
 * The page size a page reads with rounding off, then on through the app
 * setting (every room left on the app setting follows it), and the window's
 * own size from a capture, to tell whether outerWidth gives it away. With
 * rounding still on, `whileOn` runs (the Cover Your Tracks run); then the
 * setting goes back off.
 */
export async function pageSize(app, server, outDir, log, whileOn) {
  const out = { off: null, on: null, window: null, settledAfterMs: null };
  const off = await readSize(app, server, 'mac-size-off');
  if (off.tab) await app.send({ op: 'close', tab: off.tab }, 10_000);
  out.off = off.error ? null : { ...off, tab: undefined };
  const started = Date.now();
  // Off again is a page that reads its whole pane: the size read with the
  // setting off, or else one that is no common size.
  const applied = async (attempt) => {
    const seen = await readSize(app, server, `mac-size-restore-${attempt}`);
    if (seen.tab) await app.send({ op: 'close', tab: seen.tab }, 10_000);
    if (seen.error || !Array.isArray(seen.inner)) return false;
    return out.off ? seen.inner[0] === out.off.inner[0] && seen.inner[1] === out.off.inner[1] : !isCommonSize(seen.inner);
  };
  await withSetting(app, { key: 'privacy.round-page-size', value: 'true', restore: 'false', applied, log }, async () => {
    await roundedSize(app, server, outDir, out, started);
    if (whileOn) out.whileOn = await whileOn();
  });
  log(`checked the rounded page size: ${out.on?.inner?.join(' × ') ?? 'not read'} (off: ${out.off?.inner?.join(' × ') ?? 'not read'})`);
  return out;
}

/** With rounding on: reads the page size until it is a common one, and captures the window. */
async function roundedSize(app, server, outDir, out, started) {
  // The app applies the setting a few seconds after it accepts it.
  for (let attempt = 1; attempt <= 10; attempt += 1) {
    await sleep(1000);
    const on = await readSize(app, server, `mac-size-on-${attempt}`);
    if (on.error) continue;
    if (isCommonSize(on.inner) || attempt === 10) {
      out.on = { ...on, tab: undefined };
      out.settledAfterMs = Date.now() - started;
      const file = 'page-size-rounded.png';
      const shot = await app.send({ op: 'capture', path: path.join(outDir, file) }, 15_000);
      if (shot.ok) {
        out.screenshot = file;
        const pixels = pngSize(readFileSync(path.join(outDir, file)));
        const scale = Number.isFinite(on.dpr) && on.dpr > 0 ? on.dpr : 1;
        if (pixels) out.window = [Math.round(pixels[0] / scale), Math.round(pixels[1] / scale)];
      }
      await app.send({ op: 'close', tab: on.tab }, 10_000);
      break;
    }
    await app.send({ op: 'close', tab: on.tab }, 10_000);
  }
}

/**
 * What a link to another site sends as its Referer: an ordinary room sends
 * the site only (WebKit's own rule); a strict room sends none, on a link in
 * the same tab, in a new tab (a Command-click, posted to the window as a
 * person's click; and target=_blank), through a server redirect from the
 * same site, and for a download, straight or sent on by the same site; its
 * new page's own loads are recorded.
 * Strict is turned on through the app setting every room follows by
 * default, and off again after, confirmed by a link sending the site again.
 */
export async function measureReferrer(app, server, log) {
  const { ip } = server.bases;
  const site = ip.replace(/[^/]+\/$/, '');
  const out = {};
  // Each way of reaching the other site, from the source page in tab `tab`.
  const ways = {
    link: (tab) => click(app, tab, 'go'),
    newTab: async (tab) => {
      const spot = await app.eval(tab, "const b = document.getElementById('go').getBoundingClientRect(); return { href: location.href, x: b.left + b.width / 2, y: b.top + b.height / 2 };");
      if (!spot || spot.error) return log(`the link was not found for a Command-click: ${spot?.error ?? 'no answer'}`);
      const clicked = await app.send({ op: 'click', url: spot.href, x: spot.x, y: spot.y, command: true }, 10_000);
      if (!clicked.ok) log(`the Command-click was not posted: ${clicked.error}`);
    },
    blank: (tab) => click(app, tab, 'blank'),
    redirect: (tab) => click(app, tab, 'hop'),
    download: (tab) => click(app, tab, 'file'),
    downloadHop: (tab) => click(app, tab, 'filehop'),
  };
  const follow = async (tag, way = 'link') => {
    const opened = await app.send({ op: 'open', url: `${ip}ref/src?tag=${tag}`, timeoutMs: 20_000 }, 25_000);
    if (!opened.tab) return null;
    // ro refuses a new tab from a page not yet shown, as a person could not
    // have clicked it there; a page is shown a moment after it loads.
    await until(app, opened.tab, (v) => v.href.includes('ref/src'));
    await sleep(500);
    await ways[way](opened.tab);
    const download = way.startsWith('download');
    const page = await server.waitRequest(download ? 'ref/file' : 'ref/dst', tag, 10_000);
    const seen = download ? null : await server.waitRequest('ref/seen.gif', tag, 5000);
    const picture = download ? null : await server.waitRequest('ref/picture.png', tag, 5000);
    await app.send({ op: 'close', tab: opened.tab }, 10_000);
    const documentReferrer = seen ? new URLSearchParams(seen.query).get('r') : null;
    return { page, picture, documentReferrer };
  };
  const shown = (value) => (value === null ? 'none' : value);
  const ordinary = await follow('mac-ref-ordinary');
  out.ordinary = {
    label: 'ordinary room, link to another site sends the site only',
    expected: site,
    observed: ordinary?.page ? shown(ordinary.page.referer) : 'not measured',
    pass: ordinary?.page?.referer === site,
  };
  // Off again is a link sending the site again.
  const applied = async (attempt) => (await follow(`mac-ref-restore-${attempt}`))?.page?.referer === site;
  return withSetting(app, { key: 'privacy.strict', value: 'true', restore: 'false', applied, intervalMs: 1500, log }, async () => {
    // The app applies a setting a few seconds after it accepts it.
    let strict = null;
    for (let attempt = 1; attempt <= 6; attempt += 1) {
      await sleep(1500);
      strict = await follow(`mac-ref-strict-${attempt}`);
      if (strict?.page && strict.page.referer === null) break;
    }
    out.strict = {
      label: 'strict room, link to another site sends no Referer',
      expected: 'none',
      observed: strict?.page ? shown(strict.page.referer) : 'not measured',
      pass: !!strict?.page && strict.page.referer === null,
    };
    // The page reached and what it reads as document.referrer: both empty.
    const judged = (seen) => ({
      observed: seen?.page ? `${shown(seen.page.referer)}, document.referrer ${seen.documentReferrer === null ? 'not read' : JSON.stringify(seen.documentReferrer)}` : 'not measured',
      pass: !!seen?.page && seen.page.referer === null && seen.documentReferrer === '',
    });
    const newTab = await follow('mac-ref-strict-new-tab', 'newTab');
    out.strictNewTab = {
      label: 'strict room, link opened in a new tab (Command-click) sends no Referer',
      expected: 'none, document.referrer ""',
      ...judged(newTab),
    };
    const blank = await follow('mac-ref-strict-blank', 'blank');
    out.strictBlank = {
      label: 'strict room, link with target=_blank sends no Referer',
      expected: 'none, document.referrer ""',
      ...judged(blank),
    };
    const redirect = await follow('mac-ref-strict-redirect', 'redirect');
    out.strictRedirect = {
      label: 'strict room, link within the site that the server sends on to another site sends no Referer there',
      expected: 'none, document.referrer ""',
      ...judged(redirect),
    };
    const download = await follow('mac-ref-strict-download', 'download');
    out.strictDownload = {
      label: 'strict room, download from another site sends no Referer',
      expected: 'none',
      observed: download?.page ? shown(download.page.referer) : 'not measured',
      pass: !!download?.page && download.page.referer === null,
    };
    const downloadHop = await follow('mac-ref-strict-download-hop', 'downloadHop');
    out.strictDownloadHop = {
      label: 'strict room, download from the site that the server sends on to another site sends no Referer there',
      expected: 'none',
      observed: downloadHop?.page ? shown(downloadHop.page.referer) : 'not measured',
      pass: !!downloadHop?.page && downloadHop.page.referer === null,
    };
    out.strictSubresource = {
      label: "strict room, the new page's own picture (recorded, not judged)",
      expected: 'recorded only',
      observed: strict?.picture ? shown(strict.picture.referer) : 'not measured',
      pass: null,
    };
    return out;
  });
}

/** One Cover Your Tracks run in an ordinary or a private window. */
export async function coverYourTracks(app, mode, outDir, log) {
  const started = Date.now();
  const opened = await app.send({ op: 'open', url: CYT_URL, private: mode === 'private', timeoutMs: 60_000 }, 75_000);
  if (!opened.tab) {
    log(`Cover Your Tracks did not open (${mode}): ${opened.error ?? 'no tab'}`);
    return { ...parseCytRead(null), screenshots: [], error: opened.error ?? 'no tab' };
  }
  let read = null;
  while (Date.now() - started < 180_000) {
    await sleep(3000);
    const value = await app.eval(opened.tab, READ_JS, 15_000);
    if (value && value.done) {
      await sleep(3000);
      const again = await app.eval(opened.tab, READ_JS, 15_000);
      read = again && again.done ? again : value;
      break;
    }
  }
  const screenshots = [];
  const shot = async (file, js) => {
    await app.eval(opened.tab, js, 5000);
    await sleep(800);
    const reply = await app.send({ op: 'capture', path: path.join(outDir, file) }, 15_000);
    if (reply.ok) screenshots.push(file);
  };
  await shot(`cyt-${mode}-top.png`, 'window.scrollTo(0, 0); return true;');
  if (read) await shot(`cyt-${mode}-table.png`, "const e = document.querySelector('#fingerprintTable'); if (e) e.scrollIntoView(); return true;");
  await app.send({ op: 'close', tab: opened.tab }, 10_000);
  const result = parseCytRead(read);
  log(`Cover Your Tracks (${mode}): ${result.done ? result.verdicts.overall : 'did not finish'} after ${Math.round((Date.now() - started) / 1000)} s`);
  return { ...result, screenshots };
}

/** The whole Mac section. `limitMs` bounds the window time. */
export async function measureMac({ binary, root, server, outDir, label, host, ro, today, log, limitMs, registry }) {
  const app = new Harness({ binary, cwd: root, label, logFile: path.join(outDir, 'mac-app.log'), log });
  registry.harness = app;
  const section = {
    date: today,
    ro,
    host,
    cyt: { normal: null, private: null, repeatSameVerdicts: null },
    probes: { userAgent: null, gpc: {}, trackers: { ordinary: null, private: null }, trackingCodes: {}, pageSize: null, referrer: {} },
    files: { screenshots: [], log: 'mac-app.log' },
    errors: [],
    failedSteps: [],
    restoreFailed: null,
  };
  let timedOut = false;
  const limit = setTimeout(() => {
    timedOut = true;
    log(`the Mac part reached its ${limitMs / 60000}-minute limit; stopping the app`);
    app.killNow();
  }, limitMs);
  try {
    const pid = app.start();
    log(`started the test app, process ${pid}`);
    const ready = await app.ready(300_000);
    if (ready.event !== 'ready') throw new Error(`the test app did not get ready: ${ready.message}`);
    log(`the test app is ready (${Math.round(ready.sourcesSettledMs / 1000)} s)`);

    const ordinary = await probe(app, server, 'mac-ordinary');
    section.probes.userAgent = {
      header: ordinary.request?.userAgent ?? null,
      navigator: ordinary.report?.userAgent ?? null,
      expected: expectedMacUserAgent(host.safari),
    };
    section.probes.gpc.ordinary = gpcOf(ordinary);
    section.probes.trackers.ordinary = probeSet(ordinary.report);

    const priv = await probe(app, server, 'mac-private', { privateWindow: true });
    section.probes.gpc.private = gpcOf(priv);
    section.probes.trackers.private = probeSet(priv.report);
    if (priv.tab) await app.send({ op: 'close', tab: priv.tab }, 10_000);

    if (ordinary.tab) {
      const url = `${server.bases.name}probe?tag=mac-popup&light=1`;
      await app.eval(ordinary.tab, `window.open(${JSON.stringify(url)}); return true;`);
      const report = await server.waitReport('mac-popup', 15_000);
      section.probes.gpc.popup = gpcOf({ report, request: server.pageRequest('mac-popup') });
      await app.send({ op: 'close', tab: ordinary.tab }, 10_000);
    }
    log('checked the browser name, the privacy signal and the trackers');

    // Each step that turns a setting on turns it off again and waits until
    // the app shows it off. One that cannot stops the Mac part here, before
    // the Cover Your Tracks runs whose captions say "default settings".
    const steps = await runSteps([
      {
        name: 'gpc',
        run: async () => {
          section.probes.gpc.settingOff = await settleGpc(app, server, 'false', 'mac-gpc-off', log);
          section.probes.gpc.settingOn = await settleGpc(app, server, 'true', 'mac-gpc-on', log);
          if (section.probes.gpc.settingOn.settledAfterMs === null) throw new RestoreFailed('privacy.global-privacy-control', 'the signal was not seen again');
          log('checked the privacy signal setting off and on');
        },
      },
      {
        name: 'trackingCodes',
        run: async () => {
          section.probes.trackingCodes = await trackingCodes(app, server, log);
          log('checked tracking-code removal');
        },
      },
      {
        name: 'cookieList',
        run: async () => {
          section.probes.cookieList = await cookieList(app, server, log);
          log('checked the cookie-banner list off and on');
        },
      },
      {
        name: 'referrer',
        run: async () => {
          section.probes.referrer = await measureReferrer(app, server, log);
          log('checked the referrer in an ordinary and a strict room');
        },
      },
    ], log);
    section.failedSteps = steps.failed;
    if (steps.restoreFailed) {
      section.restoreFailed = steps.restoreFailed;
      throw new Error(steps.restoreFailed.error);
    }

    section.cyt.normal = await coverYourTracks(app, 'normal', outDir, log);
    section.cyt.private = await coverYourTracks(app, 'private', outDir, log);
    section.files.screenshots = [...section.cyt.normal.screenshots, ...section.cyt.private.screenshots];
    delete section.cyt.normal.screenshots;
    delete section.cyt.private.screenshots;

    const last = await runSteps([
      {
        name: 'pageSize',
        run: async () => {
          const size = await pageSize(app, server, outDir, log, () => coverYourTracks(app, 'rounded', outDir, log));
          section.cyt.rounded = size.whileOn;
          delete size.whileOn;
          section.probes.pageSize = size;
          section.files.screenshots.push(...(section.cyt.rounded?.screenshots ?? []), ...(size.screenshot ? [size.screenshot] : []));
          if (section.cyt.rounded) delete section.cyt.rounded.screenshots;
        },
      },
    ], log);
    section.failedSteps.push(...last.failed);
    if (last.restoreFailed) {
      section.restoreFailed = last.restoreFailed;
      throw new Error(last.restoreFailed.error);
    }
  } catch (error) {
    section.errors.push(timedOut ? 'stopped at the time limit' : String(error.message ?? error));
    log(`Mac part failed: ${error.message ?? error}`);
  } finally {
    clearTimeout(limit);
    await app.stop();
    log(`the test app has ended (${JSON.stringify(app.exited)})`);
  }
  for (const mode of ['normal', 'private']) {
    if (!section.cyt[mode]) section.cyt[mode] = parseCytRead(null);
  }
  return section;
}
