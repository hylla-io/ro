// The report's data: its schema, the checks drawn from it, the public view
// that is published, and the plain-language summary and diff. Pure: no file,
// process or clock access here.

import { PROBES } from './probes.mjs';
import { longDate, daysBetween } from './format.mjs';

export const SCHEMA = 'ro-privacy-report/1';
/** Rows whose values say where the measuring Mac is; the public file hides them. */
export const PRIVATE_ROWS = ['TIME ZONE', 'TIME ZONE OFFSET'];
export const HIDDEN = '(not published)';
export const STALE_AFTER_DAYS = 45;

export function expectedMacUserAgent(safari) {
  return safari
    ? `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/${safari} Safari/605.1.15`
    : null;
}

/** The iOS or iPadOS version of a runtime name: "iOS 27.3" -> "27.3". */
export function runtimeVersion(runtime) {
  const match = /(\d+(?:\.\d+)*)/.exec(String(runtime ?? ''));
  return match ? match[1] : null;
}

/** Safari's version for a system: its major and minor numbers ("27.2.1" -> "27.2", "27" -> "27.0"). */
export function safariVersion(runtime) {
  const version = runtimeVersion(runtime);
  if (!version) return null;
  const [major, minor = '0'] = version.split('.');
  return `${major}.${minor}`;
}

/** The "Version/x.y" number a user agent names, or null. */
export function userAgentVersion(userAgent) {
  const match = /\bVersion\/([^\s]+)/.exec(String(userAgent ?? ''));
  return match ? match[1] : null;
}

/** Whether a phone's user agent is the one Safari sends on that device and system. */
export function phoneUserAgentMatchesSafari(kind, runtime, userAgent) {
  const version = safariVersion(runtime);
  if (!version || !userAgent) return false;
  const v = version.replace(/\./g, '\\.');
  const pattern = kind === 'iphone'
    ? new RegExp(`^Mozilla/5\\.0 \\(iPhone; CPU iPhone OS [\\d_]+ like Mac OS X\\) AppleWebKit/605\\.1\\.15 \\(KHTML, like Gecko\\) Version/${v} Mobile/15E148 Safari/604\\.1$`)
    : new RegExp(`^Mozilla/5\\.0 \\(Macintosh; Intel Mac OS X 10_15_7\\) AppleWebKit/605\\.1\\.15 \\(KHTML, like Gecko\\) Version/${v} Safari/605\\.1\\.15$`);
  return pattern.test(userAgent);
}

/** A probe report from the page, as the schema's probe set. */
export function probeSet(report) {
  if (!report || !report.probes) return null;
  const set = {};
  for (const probe of PROBES) {
    const seen = report.probes[probe.name];
    set[probe.name] = {
      kind: probe.kind,
      host: probe.url.startsWith('https://') ? new URL(probe.url).host : 'local',
      result: seen ? seen.result : null,
      ms: seen && Number.isFinite(seen.ms) ? seen.ms : null,
    };
  }
  return set;
}

/** "blocked" when every tracker failed and every control loaded. */
export function trackerOutcome(set) {
  if (!set) return 'not measured';
  const entries = Object.values(set);
  if (entries.some((p) => p.kind === 'control' && p.result !== 'load')) return 'network failed';
  const trackers = entries.filter((p) => p.kind === 'tracker');
  const loaded = trackers.filter((p) => p.result === 'load').length;
  if (loaded === 0 && trackers.every((p) => p.result === 'error')) return 'blocked';
  return loaded === trackers.length ? 'not blocked' : 'partly blocked';
}

function check(id, label, expected, observed, pass) {
  return { id, label, expected, observed, pass };
}

/** The pass or fail lines for the Mac section. */
export function macChecks(mac) {
  const out = [];
  if (!mac) return out;
  // A setting a step left on makes every later row, and the "default
  // settings" captions, untrue; a step that threw measured nothing.
  if (mac.restoreFailed) {
    out.push(check('mac-settings-restored', 'Every setting a step turned on was confirmed off again', 'confirmed off', mac.restoreFailed.error, false));
  }
  for (const failed of mac.failedSteps ?? []) {
    out.push(check(`mac-step-${failed.step}`, `The ${failed.step} step ran to its end`, 'ran', failed.error, false));
  }
  for (const mode of ['normal', 'private']) {
    const cyt = mac.cyt?.[mode];
    const where = mode === 'normal' ? 'ordinary window' : 'private window';
    out.push(check(`cyt-${mode}-finished`, `Cover Your Tracks finished (${where})`, 'results page read', cyt?.done ? 'results page read' : 'not finished', !!cyt?.done));
    if (cyt?.done) {
      out.push(check(`cyt-${mode}-ads`, `EFF: blocking tracking ads (${where})`, 'Yes', cyt.verdicts.ads, cyt.verdicts.ads === 'Yes'));
      out.push(check(`cyt-${mode}-trackers`, `EFF: blocking invisible trackers (${where})`, 'Yes', cyt.verdicts.trackers, cyt.verdicts.trackers === 'Yes'));
    }
  }
  const ua = mac.probes?.userAgent;
  if (ua) {
    const expected = ua.expected;
    out.push(check('ua-header', 'User agent header is Safari\'s', expected, ua.header, !!expected && ua.header === expected));
    out.push(check('ua-navigator', 'navigator.userAgent is Safari\'s', expected, ua.navigator, !!expected && ua.navigator === expected));
  }
  const gpc = mac.probes?.gpc ?? {};
  for (const [context, label] of [['ordinary', 'ordinary tab'], ['private', 'private window'], ['popup', 'popup'], ['settingOn', 'after turning the setting back on']]) {
    const seen = gpc[context];
    if (seen === undefined) continue;
    out.push(check(`gpc-${context}`, `Sec-GPC sent and navigator.globalPrivacyControl true (${label})`, 'Sec-GPC: 1, true', describeGpc(seen), seen?.header === '1' && seen?.navigator === true));
  }
  if (gpc.settingOff !== undefined) {
    const seen = gpc.settingOff;
    out.push(check('gpc-setting-off', 'No Sec-GPC and navigator.globalPrivacyControl false (setting off)', 'no Sec-GPC, false', describeGpc(seen), !!seen && seen.header === null && seen.navigator === false));
  }
  for (const [context, label] of [['ordinary', 'ordinary tab'], ['private', 'private window']]) {
    const set = mac.probes?.trackers?.[context];
    if (set === undefined) continue;
    const outcome = trackerOutcome(set);
    out.push(check(`trackers-${context}`, `Known trackers blocked, controls loaded (${label})`, 'blocked', outcome, outcome === 'blocked'));
  }
  for (const [name, item] of Object.entries(mac.probes?.trackingCodes ?? {})) {
    out.push(check(`codes-${name}`, `Tracking codes: ${item.label}`, item.expected, item.observed, item.pass));
  }
  out.push(...pageSizeChecks(mac.probes?.pageSize ?? null, mac.cyt?.rounded ?? null, mac.cyt?.normal ?? null));
  if (mac.probes?.cookieList !== undefined) {
    const seen = mac.probes.cookieList;
    out.push(check('cookie-list', 'Cookie list on: a listed consent script is blocked; off: it loads', 'off: load, on: error', cookieListObserved(seen), cookieListPass(seen)));
  }
  for (const [name, item] of Object.entries(mac.probes?.referrer ?? {})) {
    out.push(check(`referrer-${name}`, `Referrer: ${item.label}`, item.expected, item.observed, item.pass));
  }
  return out;
}

/** "1400x1000x24" -> [1400, 1000]; null when it names no size. */
export function cytScreenSize(value) {
  const match = /^(\d+)x(\d+)/.exec(String(value ?? ''));
  return match ? [Number(match[1]), Number(match[2])] : null;
}

const sameSize = (a, b) => Array.isArray(a) && Array.isArray(b) && a[0] === b[0] && a[1] === b[1];

/**
 * The rounded page size rows: what a page reads about its size and the
 * screen with rounding off, then on. Values a page cannot be kept from
 * seeing are judged too, so a leak shows as a failure.
 */
export function pageSizeChecks(size, cytRounded = null, cytNormal = null) {
  const out = [];
  if (!size) return out;
  const { off, on } = size;
  if (off !== undefined) {
    out.push(check('size-off', 'Rounding off: the page size (recorded)', 'recorded only', off?.inner ? `${sizeText(off.inner)}, screen ${sizeText(off.screen)}, window ${sizeText(size.window)}` : 'not read', null));
  }
  if (on === undefined) return out;
  const read = !!on?.inner;
  out.push(check('size-on-common', 'Rounding on: the page is at a common size', 'widths in steps of 200 (100 under 1000, 50 under 500), heights of 100 (50 under 300)', sizeText(on?.inner), read ? isCommonSize(on.inner) : false));
  const visual = on?.visual ? on.visual.slice(0, 2) : null;
  out.push(check('size-on-visual', 'Rounding on: visualViewport is the page size', sizeText(on?.inner), sizeText(visual), read && sameSize(visual, on.inner)));
  out.push(check('size-on-media', 'Rounding on: CSS width and height media queries see the page size', 'match', on?.media === true ? 'match' : 'no match', on?.media === true));
  // A value a page reads gives the unrounded page area away unless it is the
  // rounded size, or a value the page area does not change (the display's).
  const kept = (key) => read && sameSize(on[key], off?.[key]) && !sameSize(on[key], off?.inner);
  // availWidth is the display less the menu bar and Dock, so a window
  // that fills the display has its size; outerWidth is the window's own.
  const why = (key, windowIsALeak = false) => {
    if (!read) return 'not read';
    if (sameSize(on[key], on.inner)) return `${sizeText(on[key])}: the page size`;
    if (sameSize(on[key], [0, 0])) return '0 × 0: no size at all';
    if (windowIsALeak && sameSize(on[key], size.window)) return `${sizeText(on[key])}: the window's own size`;
    return kept(key) ? `${sizeText(on[key])}: not changed by rounding (the display's)` : `${sizeText(on[key])}: changes with the page area`;
  };
  const shown = 'the page size, or a value the page area does not change';
  out.push(check('size-on-screen', 'Rounding on: screen.width × screen.height gives no unrounded page size away', shown, why('screen'), read && (sameSize(on.screen, on.inner) || kept('screen'))));
  out.push(check('size-on-avail', 'Rounding on: screen.availWidth × availHeight gives no unrounded page size away', shown, why('avail'), read && (sameSize(on.avail, on.inner) || kept('avail'))));
  out.push(check('size-on-outer', "Rounding on: outerWidth × outerHeight gives away neither the page area nor the window's size", shown, why('outer', true), read && (sameSize(on.outer, on.inner) || (kept('outer') && !sameSize(on.outer, size.window)))));
  out.push(check('size-on-dpr', 'Rounding on: devicePixelRatio is unchanged (rounding cannot hide it)', String(off?.dpr ?? 'the value with rounding off'), String(on?.dpr ?? 'not read'), read && on.dpr === off?.dpr));
  if (cytRounded?.done) {
    const row = (cyt) => (cyt?.rows ?? []).find((r) => r.name === 'SCREEN SIZE AND COLOR DEPTH') ?? null;
    const rounded = row(cytRounded);
    const normal = row(cytNormal);
    const words = (r) => (r ? `${r.value}, ${r.bits} bits` : 'not read');
    out.push(check('cyt-rounded-screen', 'EFF: screen size with rounding on is a common size', 'a common size', `${words(rounded)} (rounding off: ${words(normal)})`, isCommonSize(cytScreenSize(rounded?.value))));
  }
  return out;
}

/** What the cookie-list check saw, as one line. */
export function cookieListObserved(seen) {
  if (!seen) return 'not measured';
  const after = Number.isFinite(seen.settledAfterMs) ? ` after ${secondsText(seen.settledAfterMs)}` : '';
  return `off: ${seen.off ?? 'no report'}, on: ${seen.on ?? 'no report'}${after}`;
}

/** The consent script loads with the list off and is blocked with it on; null when not measured. */
export function cookieListPass(seen) {
  if (!seen) return null;
  return seen.off === 'load' && seen.on === 'error';
}

function describeGpc(seen) {
  if (!seen) return 'not measured';
  return `${seen.header === null ? 'no Sec-GPC' : `Sec-GPC: ${seen.header}`}, ${String(seen.navigator)}`;
}

/** "5.1 s", or null when the time is unknown. */
export function secondsText(ms) {
  return Number.isFinite(ms) ? `${(ms / 1000).toFixed(1)} s` : null;
}

/**
 * Whether a page's CSS size is one that "Round page size" gives
 * (zephium_core::letterbox): a width in steps of 200 from 1000, of 100 from
 * 500, else of 50, or `keptWidth` (an iPhone page across the whole window
 * keeps its width); a height in steps of 100 from 300, else of 50.
 */
export function isCommonSize(size, { keptWidth = null } = {}) {
  if (!Array.isArray(size) || !size.every((n) => Number.isInteger(n) && n > 0)) return false;
  const [width, height] = size;
  const step = width >= 1000 ? 200 : width >= 500 ? 100 : 50;
  const widthOk = width % step === 0 || width === keptWidth;
  return widthOk && height % (height >= 300 ? 100 : 50) === 0;
}

/** "402 × 600", or "not read". */
export function sizeText(size) {
  return Array.isArray(size) ? `${size[0]} × ${size[1]}` : 'not read';
}

function sizeLine(size) {
  if (!size) return 'not measured';
  return `page ${sizeText(size.inner)}; screen ${sizeText(size.screen)}; outer ${sizeText(size.outer)}`;
}

/**
 * The page size rows of one simulator: `sizes` is what a light probe page
 * read with "Round page size" off and then on, each `{inner, screen, avail,
 * outer, visual, devicePixelRatio}` or null.
 */
export function sizeChecks(kind, sizes) {
  if (!sizes) return [];
  const name = kind === 'iphone' ? 'iPhone' : 'iPad';
  const { off, on } = sizes;
  const keptWidth = kind === 'iphone' && off?.inner ? off.inner[0] : null;
  const out = [
    check(`${kind}-size-off`, `${name}: rounding off: page size recorded`, 'recorded', sizeLine(off), off?.inner ? true : null),
    check(
      `${kind}-size-on`,
      `${name}: rounding on: the page is a common size`,
      kind === 'iphone' ? 'the window\'s width, a height in steps of 100' : 'a width in steps of 200 (100, 50 when narrow), a height in steps of 100',
      sizeLine(on),
      on?.inner ? isCommonSize(on.inner, { keptWidth }) : null,
    ),
  ];
  if (on?.inner && on?.outer) {
    const same = on.outer[0] === on.inner[0] && on.outer[1] === on.inner[1];
    out.push(check(`${kind}-size-outer`, `${name}: rounding on: outerWidth × outerHeight`, 'the page size, or noted as a leak', same ? `${sizeText(on.outer)}, the page size` : `${sizeText(on.outer)}: not the page size (a leak no public API closes)`, same ? true : null));
  }
  return out;
}

/** The pass or fail lines for one simulator. */
export function deviceChecks(kind, device) {
  const out = [];
  if (!device) return out;
  const name = kind === 'iphone' ? 'iPhone' : 'iPad';
  const first = device.launches?.first;
  if (first !== undefined) {
    const outcome = trackerOutcome(first?.trackers ?? null);
    const time = secondsText(first?.firstPageMs);
    const observed = first ? `${outcome === 'blocked' ? 'yes' : `no (${outcome})`}${time ? `; first page ${time} after launch` : ''}` : 'no page';
    out.push(check(`${kind}-trackers-first`, `${name}: first page of a fresh install: trackers blocked`, 'yes', observed, first ? outcome === 'blocked' : null));
  }
  const second = device.launches?.second;
  if (second !== undefined) {
    const outcome = trackerOutcome(second?.trackers ?? null);
    out.push(check(`${kind}-trackers-second`, `${name}: known trackers blocked, controls loaded (second launch)`, 'blocked', outcome, second ? outcome === 'blocked' : null));
  }
  const later = device.launches?.second;
  if (later) {
    const ua = later.userAgent ?? {};
    const want = safariVersion(device.runtime);
    const got = userAgentVersion(ua.header);
    out.push(check(`${kind}-ua-version`, `${name}: user agent's Version/ is the system's major.minor`, want ? `Version/${want}` : 'a runtime version', got ? `Version/${got}` : 'none', !!want && got === want && /^\d+\.\d+$/.test(got)));
    out.push(check(`${kind}-ua`, `${name}: user agent is Safari's for ${device.runtime}`, 'Safari\'s form', ua.header, ua.header === ua.navigator && phoneUserAgentMatchesSafari(kind, device.runtime, ua.header)));
    if (device.safari) {
      const safari = device.safari.userAgent;
      out.push(check(`${kind}-ua-safari`, `${name}: same user agent as Safari on this device`, safari ?? 'Safari\'s', safari ? (safari === ua.header ? 'yes' : `no: ro sends ${ua.header}`) : 'could not read Safari', safari ? safari === ua.header : null));
    }
    out.push(check(`${kind}-gpc`, `${name}: Sec-GPC sent and navigator.globalPrivacyControl true`, 'Sec-GPC: 1, true', describeGpc(later.gpc), later.gpc?.header === '1' && later.gpc?.navigator === true));
  }
  const cyt = device.cyt;
  if (cyt) {
    const observed = cyt.verdicts ? `${cyt.verdicts.overall}; ads ${cyt.verdicts.ads}; trackers ${cyt.verdicts.trackers}` : 'see screenshot';
    const pass = cyt.verdicts ? cyt.verdicts.ads === 'Yes' && cyt.verdicts.trackers === 'Yes' : null;
    out.push(check(`${kind}-cyt`, `${name}: EFF verdicts (${cyt.source})`, 'Yes, Yes', observed, pass));
  }
  out.push(...sizeChecks(kind, device.sizes));
  return out;
}

export function allChecks(results) {
  return [
    ...macChecks(results.mac),
    ...deviceChecks('iphone', results.devices?.iphone ?? null),
    ...deviceChecks('ipad', results.devices?.ipad ?? null),
  ];
}

// ---- validation ----------------------------------------------------------

const isDay = (v) => typeof v === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(v);
const isString = (v) => typeof v === 'string';
const isNullableString = (v) => v === null || typeof v === 'string';

function validateCyt(cyt, at, errors) {
  if (cyt === null) return;
  if (typeof cyt !== 'object') return errors.push(`${at}: not an object`);
  if (typeof cyt.done !== 'boolean') errors.push(`${at}.done: not a boolean`);
  if (!Array.isArray(cyt.rows)) errors.push(`${at}.rows: not a list`);
  if (cyt.done) {
    for (const key of ['overall', 'ads', 'trackers', 'fingerprint']) {
      if (!isNullableString(cyt.verdicts?.[key])) errors.push(`${at}.verdicts.${key}: not text`);
    }
    if (!Number.isFinite(cyt.sampleSize)) errors.push(`${at}.sampleSize: not a number`);
    (cyt.rows ?? []).forEach((row, i) => {
      if (!isString(row?.name) || !isString(row?.value) || !Number.isFinite(row?.bits) || !Number.isFinite(row?.oneIn)) {
        errors.push(`${at}.rows[${i}]: needs name, value, bits and oneIn`);
      }
    });
  }
}

function validateProbeSet(set, at, errors) {
  if (set === null || set === undefined) return;
  for (const [name, probe] of Object.entries(set)) {
    if (!['tracker', 'control'].includes(probe?.kind)) errors.push(`${at}.${name}.kind: not tracker or control`);
    if (![null, 'load', 'error', 'timeout'].includes(probe?.result)) errors.push(`${at}.${name}.result: unknown`);
  }
}

function validateDevice(device, at, errors) {
  if (device === null) return;
  if (typeof device !== 'object') return errors.push(`${at}: not an object`);
  if (!isDay(device.date)) errors.push(`${at}.date: not YYYY-MM-DD`);
  if (!isString(device.model)) errors.push(`${at}.model: not text`);
  if (!isString(device.runtime)) errors.push(`${at}.runtime: not text`);
  for (const launch of ['first', 'second']) {
    const seen = device.launches?.[launch];
    if (seen === undefined) errors.push(`${at}.launches.${launch}: missing (use null)`);
    else if (seen !== null) validateProbeSet(seen.trackers, `${at}.launches.${launch}.trackers`, errors);
  }
  if (!['machine', 'read-by-hand', 'screenshot-only', 'not-run'].includes(device.cyt?.source)) errors.push(`${at}.cyt.source: unknown`);
  if (device.safari !== undefined && (typeof device.safari !== 'object' || !isNullableString(device.safari?.userAgent))) errors.push(`${at}.safari.userAgent: not text or null`);
  if (device.sizes !== undefined && (typeof device.sizes !== 'object' || device.sizes === null || !('off' in device.sizes) || !('on' in device.sizes))) errors.push(`${at}.sizes: needs off and on (each may be null)`);
}

/** Problems with a results.json or a published data file; empty when it is fine. */
export function validate(data, kind = 'results') {
  const errors = [];
  if (!data || typeof data !== 'object') return ['not an object'];
  if (data.schema !== SCHEMA) errors.push(`schema: expected ${SCHEMA}`);
  if (kind === 'results') {
    if (!isDay(data.date)) errors.push('date: not YYYY-MM-DD');
    if (!isString(data.ro?.commit)) errors.push('ro.commit: not text');
  } else if (!isDay(data.publishedOn)) {
    errors.push('publishedOn: not YYYY-MM-DD');
  }
  if (data.mac === undefined) errors.push('mac: missing (use null)');
  const mac = data.mac;
  if (mac) {
    if (!isDay(mac.date)) errors.push('mac.date: not YYYY-MM-DD');
    if (!isString(mac.ro?.version)) errors.push('mac.ro.version: not text');
    if (!isNullableString(mac.host?.macos) || !isNullableString(mac.host?.safari)) errors.push('mac.host: needs macos and safari');
    validateCyt(mac.cyt?.normal ?? null, 'mac.cyt.normal', errors);
    validateCyt(mac.cyt?.private ?? null, 'mac.cyt.private', errors);
    validateCyt(mac.cyt?.rounded ?? null, 'mac.cyt.rounded', errors);
    validateProbeSet(mac.probes?.trackers?.ordinary, 'mac.probes.trackers.ordinary', errors);
    validateProbeSet(mac.probes?.trackers?.private, 'mac.probes.trackers.private', errors);
  }
  for (const kindName of ['iphone', 'ipad']) {
    if (data.devices?.[kindName] === undefined) errors.push(`devices.${kindName}: missing (use null)`);
    else validateDevice(data.devices[kindName], `devices.${kindName}`, errors);
  }
  if (kind === 'published' && JSON.stringify(data).includes('"udid"')) errors.push('a published file names no simulator id');
  return errors;
}

// ---- the published data --------------------------------------------------

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

/** A section as it may be published: no local paths, ids or location. */
export function publicSection(section) {
  if (!section) return null;
  const out = clone(section);
  delete out.files;
  delete out.udid;
  if (out.cyt) {
    for (const mode of ['normal', 'private', 'rounded']) {
      for (const row of out.cyt[mode]?.rows ?? []) {
        if (PRIVATE_ROWS.includes(row.name)) row.value = HIDDEN;
      }
    }
    delete out.cyt.screenshots;
  }
  return out;
}

/** Whether a fresh section is complete enough to replace the published one. */
export function publishable(kind, section) {
  if (!section) return false;
  if (kind === 'mac') return !!section.cyt?.normal?.done;
  return !!section.launches?.second;
}

/**
 * The next published data: each section from this run when it is complete,
 * else the one already published. Returns the data and what happened to each.
 */
export function mergePublished(published, results, today) {
  const old = published ?? { mac: null, devices: { iphone: null, ipad: null } };
  const next = { schema: SCHEMA, publishedOn: today, mac: null, devices: { iphone: null, ipad: null } };
  const notes = [];
  const take = (label, fresh, previous, ok) => {
    if (ok) {
      notes.push(`${label}: new data from ${fresh.date}`);
      return publicSection(fresh);
    }
    notes.push(previous ? `${label}: kept the data from ${previous.date}${fresh ? ' (this run was incomplete)' : ''}` : `${label}: not measured`);
    return previous ? clone(previous) : null;
  };
  next.mac = take('Mac', results.mac, old.mac, publishable('mac', results.mac));
  for (const kind of ['iphone', 'ipad']) {
    const fresh = results.devices?.[kind] ?? null;
    next.devices[kind] = take(kind === 'iphone' ? 'iPhone' : 'iPad', fresh, old.devices?.[kind] ?? null, publishable(kind, fresh));
  }
  return { data: next, notes };
}

/** The oldest measurement date the published data shows. */
export function oldestDate(data) {
  return [data.mac?.date, data.devices?.iphone?.date, data.devices?.ipad?.date].filter(Boolean).sort()[0] ?? null;
}

export function isStale(data, today) {
  const oldest = oldestDate(data);
  return !!oldest && daysBetween(oldest, today) > STALE_AFTER_DAYS;
}

// ---- words for people ----------------------------------------------------

/** A short plain-language summary of one run. */
export function summarize(results) {
  const lines = [];
  const checks = allChecks(results);
  const failed = checks.filter((c) => c.pass === false);
  const unknown = checks.filter((c) => c.pass === null);
  lines.push(`Measured on ${longDate(results.date)}, ro ${results.ro?.version ?? '?'} at ${String(results.ro?.commit ?? '?').slice(0, 9)}${results.ro?.dirty ? ' (with local changes)' : ''}.`);
  const mac = results.mac;
  if (mac?.cyt?.normal?.done) {
    const n = mac.cyt.normal;
    lines.push(`Mac, EFF: ${n.verdicts.overall}. Ads blocked: ${n.verdicts.ads}. Invisible trackers blocked: ${n.verdicts.trackers}. Fingerprint: ${n.verdicts.fingerprint}.`);
    lines.push(`Mac, EFF sample: ${n.sampleSize?.toLocaleString('en-US') ?? '?'} browsers; ${n.totalBits ?? '?'} bits in all.`);
  } else if (mac) {
    lines.push('Mac, EFF: the test did not finish.');
  } else {
    lines.push('Mac: not measured.');
  }
  for (const kind of ['iphone', 'ipad']) {
    const device = results.devices?.[kind];
    const name = kind === 'iphone' ? 'iPhone' : 'iPad';
    if (!device) {
      lines.push(`${name}: not measured.`);
      continue;
    }
    const at = (launch) => {
      const time = secondsText(device.launches[launch]?.firstPageMs);
      return time ? ` (first page ${time} after launch)` : '';
    };
    const first = device.launches.first ? `${trackerOutcome(device.launches.first.trackers)}${at('first')}` : 'not measured';
    const second = device.launches.second ? `${trackerOutcome(device.launches.second.trackers)}${at('second')}` : 'not measured';
    lines.push(`${name} (${device.model}, ${device.runtime}): trackers on the first page of a fresh install ${first}; on the second launch ${second}.`);
    if (device.launches.second) {
      lines.push(`${name}, ro's user agent:    ${device.launches.second.userAgent?.header ?? 'not read'}`);
      if (device.safari) lines.push(`${name}, Safari's user agent: ${device.safari.userAgent ?? 'could not read Safari'}`);
    }
  }
  lines.push(failed.length === 0 ? `All ${checks.length - unknown.length} checks passed.` : `${failed.length} of ${checks.length - unknown.length} checks failed:`);
  for (const c of failed) lines.push(`  FAILED  ${c.label}: expected ${c.expected}, got ${c.observed}`);
  for (const c of unknown) lines.push(`  NOT READ  ${c.label}: ${c.observed}`);
  return lines;
}

function rowMap(cyt) {
  return new Map((cyt?.rows ?? []).map((row) => [row.name, row]));
}

function changed(lines, label, before, after) {
  if (JSON.stringify(before) !== JSON.stringify(after)) lines.push(`  ${label}: ${format(before)} -> ${format(after)}`);
}

function format(value) {
  if (value === null || value === undefined) return 'none';
  return typeof value === 'string' ? value : JSON.stringify(value);
}

/** What differs between the published data and this run, in plain words. */
export function diffPublished(old, results) {
  const lines = [];
  if (!old) return ['Nothing is published yet, so there is nothing to compare.'];
  const fresh = { mac: publicSection(results.mac), devices: { iphone: publicSection(results.devices?.iphone ?? null), ipad: publicSection(results.devices?.ipad ?? null) } };
  if (fresh.mac && old.mac) {
    const section = [];
    for (const mode of ['normal', 'private']) {
      const a = old.mac.cyt?.[mode];
      const b = fresh.mac.cyt?.[mode];
      const where = mode === 'normal' ? 'ordinary window' : 'private window';
      for (const key of ['overall', 'ads', 'trackers', 'fingerprint']) changed(section, `EFF ${key} (${where})`, a?.verdicts?.[key] ?? null, b?.verdicts?.[key] ?? null);
      changed(section, `EFF sample size (${where})`, a?.sampleSize ?? null, b?.sampleSize ?? null);
      changed(section, `EFF bits in all (${where})`, a?.totalBits ?? null, b?.totalBits ?? null);
      const before = rowMap(a);
      const after = rowMap(b);
      for (const name of new Set([...before.keys(), ...after.keys()])) {
        const x = before.get(name);
        const y = after.get(name);
        changed(section, `${name.toLowerCase()} (${where}) value`, x?.value ?? null, y?.value ?? null);
        changed(section, `${name.toLowerCase()} (${where}) bits`, x?.bits ?? null, y?.bits ?? null);
      }
    }
    changed(section, 'macOS', old.mac.host?.macos ?? null, fresh.mac.host?.macos ?? null);
    changed(section, 'Safari', old.mac.host?.safari ?? null, fresh.mac.host?.safari ?? null);
    changed(section, 'ro version', old.mac.ro?.version ?? null, fresh.mac.ro?.version ?? null);
    lines.push(section.length ? `Mac (published ${old.mac.date}, now ${fresh.mac.date}):` : `Mac: same as published on ${old.mac.date}.`, ...section);
  } else if (fresh.mac) {
    lines.push('Mac: nothing published before.');
  }
  for (const kind of ['iphone', 'ipad']) {
    const a = old.devices?.[kind];
    const b = fresh.devices[kind];
    const name = kind === 'iphone' ? 'iPhone' : 'iPad';
    if (!b) continue;
    if (!a) {
      lines.push(`${name}: nothing published before.`);
      continue;
    }
    const section = [];
    changed(section, 'device', a.model, b.model);
    changed(section, 'system', a.runtime, b.runtime);
    for (const launch of ['first', 'second']) {
      changed(section, `trackers, ${launch} launch`, a.launches?.[launch] ? trackerOutcome(a.launches[launch].trackers) : null, b.launches?.[launch] ? trackerOutcome(b.launches[launch].trackers) : null);
    }
    changed(section, 'user agent', a.launches?.second?.userAgent?.header ?? null, b.launches?.second?.userAgent?.header ?? null);
    changed(section, 'Safari\'s user agent', a.safari?.userAgent ?? null, b.safari?.userAgent ?? null);
    changed(section, 'Sec-GPC', a.launches?.second?.gpc?.header ?? null, b.launches?.second?.gpc?.header ?? null);
    changed(section, 'EFF verdicts', a.cyt?.verdicts ?? null, b.cyt?.verdicts ?? null);
    lines.push(section.length ? `${name} (published ${a.date}, now ${b.date}):` : `${name}: same as published on ${a.date}.`, ...section);
  }
  return lines;
}
