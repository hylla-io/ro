// Small fixed data for the privacy-report tests: a published file and a
// fresh run, shaped as the real ones are.

import { SCHEMA } from './lib/report.mjs';

const row = (name, value, bits, oneIn) => ({ name, value, bits, oneIn });

export function cyt({ screenBits = 17.27, screenOneIn = 157721, sample = 315442 } = {}) {
  return {
    done: true,
    summary: 'you have strong protection against Web tracking.',
    verdicts: { overall: 'Strong protection against Web tracking', ads: 'Yes', trackers: 'Yes', fingerprint: 'Your browser has a randomized fingerprint' },
    sampleSize: sample,
    sampleDays: 45,
    totalBits: screenBits,
    rows: [
      row('USER AGENT', 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15', 5.86, 57.96),
      row('HASH OF CANVAS FINGERPRINT', 'randomized by first party domain', 0.92, 1.9),
      row('SCREEN SIZE AND COLOR DEPTH', '1464x1068x24', screenBits, screenOneIn),
      row('TIME ZONE', 'Europe/Stockholm', 4.47, 22.09),
      row('SYSTEM FONTS', 'Arial, Courier, Helvetica, Times (via javascript)', 3.57, 11.85),
      row('LANGUAGE', 'en-US', 0.94, 1.92),
      row('DNT HEADER ENABLED?', 'False', 0.39, 1.31),
      row('CPU CLASS', 'N/A', 0.08, 1.06),
    ],
  };
}

const probes = (trackers, controls = 'load') => ({
  'google-analytics-script': { kind: 'tracker', host: 'www.google-analytics.com', result: trackers, ms: 5 },
  'facebook-pixel-script': { kind: 'tracker', host: 'connect.facebook.net', result: trackers, ms: 5 },
  'local-control-pixel': { kind: 'control', host: 'local', result: controls, ms: 5 },
});

export function launch(trackers = 'error', kind = 'iphone', version = '27.3', firstPageMs = 1300) {
  const ua = kind === 'iphone'
    ? `Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/${version} Mobile/15E148 Safari/604.1`
    : `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/${version} Safari/605.1.15`;
  return { userAgent: { header: ua, navigator: ua }, gpc: { header: '1', navigator: true }, platform: kind === 'iphone' ? 'iPhone' : 'MacIntel', trackers: probes(trackers), firstPageMs };
}

export function device(kind, { first = 'error', verdicts = null, date = '2026-12-21', safari = 'same' } = {}) {
  const ours = launch('error', kind).userAgent.header;
  return {
    date,
    ro: { version: '0.0.1', commit: 'abc' },
    model: kind === 'iphone' ? 'iPhone 18 Pro' : 'iPad Pro 13-inch (M5)',
    runtime: 'iOS 27.3',
    udid: '11111111-2222-3333-4444-555555555555',
    launches: { first: first ? launch(first, kind, '27.3', 5100) : null, second: launch('error', kind) },
    safari: { userAgent: safari === 'same' ? ours : safari, read: safari !== null },
    cyt: verdicts
      ? { source: 'read-by-hand', verdicts, reachedResults: true }
      : { source: 'screenshot-only', verdicts: null, reachedResults: true, screenshots: ['a.png'] },
    files: { screenshots: ['a.png'] },
  };
}

export function macSection({ date = '2026-12-21', priv = {} } = {}) {
  return {
    date,
    ro: { version: '0.0.1', commit: 'abc' },
    host: { macos: '27.2.1', safari: '27.2' },
    cyt: { normal: cyt(), private: cyt({ screenBits: 16.68, screenOneIn: 105148, ...priv }), repeatSameVerdicts: true },
    probes: {
      userAgent: { header: 'x', navigator: 'x', expected: 'x' },
      gpc: { ordinary: { header: '1', navigator: true }, settingOff: { header: null, navigator: false } },
      trackers: { ordinary: probes('error'), private: probes('error') },
      trackingCodes: { onCrossSite: { label: 'on', expected: '?id=7', observed: '?id=7', pass: true } },
    },
    files: { screenshots: ['cyt-normal-top.png'] },
  };
}

export function results(overrides = {}) {
  return {
    schema: SCHEMA,
    date: '2026-12-21',
    startedAt: '2026-12-21T20:00:00.000Z',
    finishedAt: '2026-12-21T20:20:00.000Z',
    ro: { version: '0.0.1', commit: 'abc', dirty: false },
    host: { macos: '27.2.1', safari: '27.2' },
    mac: macSection(),
    devices: { iphone: device('iphone'), ipad: device('ipad') },
    notes: [],
    safety: {},
    checks: [],
    ...overrides,
  };
}
