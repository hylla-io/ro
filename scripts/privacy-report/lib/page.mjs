// docs/protection.html: the regions this report writes, made from the
// published data by pure functions, and the marker-bounded replacement.
// The page stays plain static HTML with no script; only the text between
// <!-- privacy-report:begin NAME --> and <!-- privacy-report:end NAME -->
// is ever rewritten.

import { escapeHtml as esc, longDate, bitsText, oneInText, thousands } from './format.mjs';
import { expectedMacUserAgent, isStale, oldestDate, phoneUserAgentMatchesSafari, runtimeVersion, safariVersion, trackerOutcome } from './report.mjs';

export const REGIONS = ['updated', 'notice', 'verdicts', 'bits-example', 'detail', 'screen-note', 'phones'];

/** The rows of the detailed table, in the page's order: EFF's name, the page's label, a short name and how the value is shown. */
const DETAIL_ROWS = [
  ['USER AGENT', 'Browser name (user agent)', 'browser name', (row, ctx) => (ctx.safariUserAgent ? `Safari's own: <code>${esc(row.value)}</code>` : `<code>${esc(row.value)}</code>`)],
  ['HASH OF CANVAS FINGERPRINT', 'Canvas drawing', 'canvas drawing', (row) => esc(sentenceCase(row.value))],
  ['HASH OF WEBGL FINGERPRINT', 'WebGL drawing', 'WebGL drawing', (row) => esc(sentenceCase(row.value))],
  ['AUDIOCONTEXT FINGERPRINT', 'Audio', 'audio', (row) => esc(sentenceCase(row.value))],
  ['HARDWARE CONCURRENCY', 'Processor count', 'processor count', (row) => esc(sentenceCase(row.value))],
  ['SCREEN SIZE AND COLOR DEPTH', 'Screen size and colour depth', 'screen size', (row) => screen(row.value)],
  ['TIME ZONE', 'Time zone', 'time zone', () => "The Mac's own"],
  ['SYSTEM FONTS', 'System fonts', 'fonts', (row) => fonts(row.value)],
  ['WEBGL VENDOR & RENDERER', 'WebGL vendor and renderer', 'WebGL vendor and renderer', (row) => `<code>${esc(row.value)}</code>`],
  ['PLATFORM', 'Platform', 'platform', (row) => `<code>${esc(row.value)}</code>`],
  ['LANGUAGE', 'Language', 'language', (row) => `<code>${esc(row.value)}</code>`],
  ['DNT HEADER ENABLED?', 'Do Not Track header', 'Do Not Track header', (row) => (/^true$/i.test(row.value) ? 'Sent' : 'Not sent')],
  ['ARE COOKIES ENABLED?', 'Cookies enabled', 'cookies', (row) => esc(row.value)],
];

function sentenceCase(text) {
  const t = String(text ?? '').trim();
  return t ? t[0].toUpperCase() + t.slice(1) : t;
}

function screen(value) {
  const m = /^(\d+)x(\d+)x(\d+)$/.exec(String(value).trim());
  return m ? `${m[1]}×${m[2]}, ${m[3]}-bit` : esc(value);
}

function fonts(value) {
  const list = String(value).replace(/\s*\(via [^)]*\)\s*$/, '').split(',').map((f) => f.trim()).filter(Boolean);
  const preferred = ['Arial', 'Helvetica', 'Times'].filter((f) => list.includes(f));
  const examples = [...preferred, ...list.filter((f) => !preferred.includes(f))].slice(0, 3);
  const joined = examples.length > 1 ? `${examples.slice(0, -1).join(', ')} and ${examples.at(-1)}` : examples.join('');
  return esc(`${list.length} common fonts, such as ${joined}`);
}

function rows(cyt) {
  return new Map((cyt?.rows ?? []).map((row) => [row.name, row]));
}

function shownRows(cyt) {
  const byName = rows(cyt);
  return DETAIL_ROWS.map(([name, label, short, show]) => ({ row: byName.get(name), label, short, show, name })).filter((r) => r.row);
}

function sectionDates(data) {
  return { mac: data.mac?.date ?? null, phones: [data.devices?.iphone?.date, data.devices?.ipad?.date].filter(Boolean) };
}

function newestDate(data) {
  return [data.mac?.date, data.devices?.iphone?.date, data.devices?.ipad?.date].filter(Boolean).sort().at(-1) ?? null;
}

function renderUpdated(data) {
  const newest = newestDate(data);
  return newest ? `<p class="updated">Last updated: ${longDate(newest)}</p>` : '<p class="updated">Not measured yet</p>';
}

function renderNotice(data, today) {
  const { mac, phones } = sectionDates(data);
  const phoneDays = [...new Set(phones)].sort();
  let lead;
  let tail;
  if (mac && phoneDays.length === 1 && phoneDays[0] === mac) {
    lead = `Measured on one Mac and in iPhone and iPad simulators on ${longDate(mac)}.`;
    tail = 'Fingerprint numbers are from the Mac only.';
  } else if (mac && phoneDays.length) {
    lead = `Measured on one Mac on ${longDate(mac)}, and in iPhone and iPad simulators on ${phoneDays.map(longDate).join(' and ')}.`;
    tail = 'Fingerprint numbers are from the Mac only.';
  } else if (mac) {
    lead = `Measured on one Mac on ${longDate(mac)}.`;
    tail = 'iPhone and iPad are not measured yet.';
  } else {
    lead = 'Not measured yet.';
    tail = '';
  }
  const lines = [`<p><strong class="notice-label">${lead}</strong>${tail ? ` ${tail}` : ''}</p>`];
  if (isStale(data, today)) lines.push(`<p>These numbers are from ${longDate(oldestDate(data))}.</p>`);
  return lines.join('\n');
}

function verdictCell(cyt, key) {
  if (!cyt?.done) return 'Not measured';
  return esc(cyt.verdicts?.[key] ?? 'Not shown');
}

function renderVerdicts(data) {
  const mac = data.mac;
  if (!mac?.cyt?.normal?.done) return '<p>The Mac has not been measured yet.</p>';
  const { normal, private: priv } = mac.cyt;
  const row = (label, key) => `<tr><th scope="row">${label}</th><td>${verdictCell(normal, key)}</td><td>${verdictCell(priv, key)}</td></tr>`;
  const sample = normal.sampleSize ? `EFF compares you with the browsers it tested in the past ${normal.sampleDays ?? 45} days: about ${thousands(Math.round(normal.sampleSize / 1000) * 1000)}.` : '';
  const repeat = mac.cyt.repeatSameVerdicts === true ? ' A second run later the same day gave the same verdicts.' : '';
  return [
    '<div class="table-box" role="region" aria-labelledby="verdicts-caption" tabindex="0">',
    '<table>',
    `<caption id="verdicts-caption"><span>EFF's verdicts for ro on a Mac, ${longDate(mac.date)}.</span></caption>`,
    '<thead>',
    '<tr><th scope="col">EFF asks</th><th scope="col">ro</th><th scope="col">ro, private window</th></tr>',
    '</thead>',
    '<tbody>',
    row('Overall', 'overall'),
    row('Blocking tracking ads?', 'ads'),
    row('Blocking invisible trackers?', 'trackers'),
    row('Protecting you from fingerprinting?', 'fingerprint'),
    '</tbody>',
    '</table>',
    '</div>',
    `<p>${sample}${repeat}</p>`,
  ].join('\n');
}

function renderBitsExample(data) {
  const language = rows(data.mac?.cyt?.normal).get('LANGUAGE');
  const example = language
    ? ` For example, the language <code>${esc(language.value)}</code> is ${bitsText(language.bits)} bits: about one browser in ${Math.round(language.oneIn)} shares it.`
    : '';
  return `<p>EFF counts each fact in bits. Each bit halves the crowd you hide in.${example} Lower is better.</p>`;
}

/** Rows where the private window's bits differ from the ordinary window's. */
function privateDifferences(mac) {
  const priv = rows(mac.cyt?.private);
  return shownRows(mac.cyt.normal)
    .map(({ row, short, name }) => ({ short, name, a: row, b: priv.get(name) }))
    .filter(({ a, b }) => b && b.bits !== a.bits);
}

function renderDetail(data) {
  const mac = data.mac;
  if (!mac?.cyt?.normal?.done) return '<p>The Mac has not been measured yet.</p>';
  const normal = mac.cyt.normal;
  const ua = rows(normal).get('USER AGENT');
  const ctx = { safariUserAgent: !!ua && ua.value === expectedMacUserAgent(mac.host?.safari) };
  let privateNote = '';
  if (mac.cyt.private?.done) {
    const diffs = privateDifferences(mac);
    if (diffs.length === 0) privateNote = ' The private window gave the same bits on every row.';
    else if (diffs.length === 1) privateNote = ` The private window gave the same bits on every row except ${diffs[0].short}: ${bitsText(diffs[0].b.bits)} bits, one in ${oneInText(diffs[0].b.oneIn)}.`;
    else {
      const parts = diffs.map((d) => `${d.short} (${bitsText(d.b.bits)} bits, one in ${oneInText(d.b.oneIn)})`);
      privateNote = ` The private window gave the same bits on every row except ${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}.`;
    }
  }
  const caption = `What Cover Your Tracks (coveryourtracks.eff.org) read from an ordinary ro window on ${longDate(mac.date)}. Mac with macOS ${esc(mac.host?.macos ?? '?')} and Safari ${esc(mac.host?.safari ?? '?')} installed; ro ${esc(mac.ro?.version ?? '?')} built from that day's source; protection on, default settings.${privateNote}`;
  return [
    '<div class="table-box table-wide" role="region" aria-labelledby="detail-caption" tabindex="0">',
    '<table>',
    `<caption id="detail-caption"><span>${caption}</span></caption>`,
    '<thead>',
    '<tr><th scope="col">What a site reads</th><th scope="col">What it got from ro</th><th scope="col" class="num">Bits</th><th scope="col" class="num">One browser in</th></tr>',
    '</thead>',
    '<tbody>',
    ...shownRows(normal).map(({ row, label, show }) => `<tr><th scope="row">${label}</th><td>${show(row, ctx)}</td><td class="num">${bitsText(row.bits)}</td><td class="num">${oneInText(row.oneIn)}</td></tr>`),
    '</tbody>',
    '</table>',
    '</div>',
  ].join('\n');
}

function renderScreenNote(data) {
  const mac = data.mac;
  const shown = mac?.cyt?.normal?.done ? shownRows(mac.cyt.normal) : [];
  if (!shown.length) return '<li><strong>Screen size</strong> often tells sites the most. EFF reads the size of the browser window, so the number changes when you resize it.</li>';
  const top = shown.reduce((a, b) => (b.row.bits > a.row.bits ? b : a));
  if (top.name !== 'SCREEN SIZE AND COLOR DEPTH') {
    return `<li><strong>${top.label}</strong> is the most telling single fact here. Few browsers in EFF's sample reported exactly this value.</li>`;
  }
  const priv = rows(mac.cyt.private).get(top.name);
  const after = priv && priv.bits !== top.row.bits ? `: the private window, tested right after, gave ${bitsText(priv.bits)} bits.` : '.';
  return `<li><strong>Screen size</strong> is the most telling single fact here. EFF reads the size of the browser window, so the number changes when you resize it. It also moves as EFF's sample changes${after}</li>`;
}

function deviceName(model) {
  return String(model).replace(/(\s*\([^)]*\))+\s*$/, '');
}

function systemName(kind, runtime) {
  const version = runtimeVersion(runtime) ?? '?';
  return kind === 'ipad' ? `iPadOS ${version}` : `iOS ${version}`;
}

function nameSitesSee(kind, device) {
  const ua = device.launches?.second?.userAgent?.header;
  if (!ua) return 'Not measured';
  if (phoneUserAgentMatchesSafari(kind, device.runtime, ua)) {
    return kind === 'iphone'
      ? `Safari on iPhone, ending <code>Version/${esc(safariVersion(device.runtime))} Mobile/15E148 Safari/604.1</code>`
      : "Safari's desktop-class name, as Safari on iPad sends by default";
  }
  return `<code>${esc(ua)}</code>`;
}

function gpcSent(device) {
  const gpc = device.launches?.second?.gpc;
  if (!gpc) return 'Not measured';
  return gpc.header === '1' && gpc.navigator === true ? 'Yes' : 'No';
}

/** Whether ro's name is Safari's, letter for letter, as Safari on the same simulator sent it. */
function sameAsSafari(device) {
  const ours = device.launches?.second?.userAgent?.header;
  if (!device.safari || !ours) return 'Not measured';
  if (!device.safari.userAgent) return 'Could not read Safari';
  return device.safari.userAgent === ours ? 'Yes' : 'No';
}

function trackersCell(device, launch = 'second') {
  const outcome = trackerOutcome(device.launches?.[launch]?.trackers ?? null);
  return { blocked: 'Blocked', 'not blocked': 'Not blocked', 'partly blocked': 'Not all blocked', 'network failed': 'Unclear: the network failed', 'not measured': 'Not measured' }[outcome];
}

function seconds(ms) {
  return `${(ms / 1000).toFixed(1)} seconds`;
}

function joinAnd(parts) {
  return parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : parts.join('');
}

/** The first launch after installing, in plain words, right for both outcomes. */
function renderFirstLaunch(measured) {
  const seen = measured.filter(([, , d]) => d.launches?.first);
  if (!seen.length) return '';
  const outcome = ([, , d]) => trackerOutcome(d.launches.first.trackers);
  const blocked = seen.filter((m) => outcome(m) === 'blocked');
  const failed = seen.filter((m) => ['not blocked', 'partly blocked'].includes(outcome(m)));
  const unclear = seen.filter((m) => !blocked.includes(m) && !failed.includes(m));
  const out = [failed.length
    ? 'On the very first launch after installing, the blocker needs a few seconds to get ready, and ro is meant to hold pages until it is.'
    : 'On the very first launch after installing, the blocker needs a few seconds to get ready. An earlier test found that pages opened in those seconds were not blocked. Now a page waits until the blocker is ready.'];
  if (blocked.length) {
    const timed = blocked.filter(([, , d]) => Number.isFinite(d.launches.first.firstPageMs) && Number.isFinite(d.launches.second?.firstPageMs));
    if (timed.length) {
      const where = timed.map(([, label, d]) => `${seconds(d.launches.first.firstPageMs)} after launch on the ${label}`);
      const later = timed.map(([, , d]) => seconds(d.launches.second.firstPageMs));
      out.push(`On a fresh install in the simulator, the first page came ${joinAnd(where)}. On the second launch it came after ${joinAnd(later)}.`);
    }
    out.push(`Every tracker we tried was blocked on that first page on the ${joinAnd(blocked.map(([, label]) => label))}.`);
  }
  if (failed.length) {
    out.push(`But in this test, trackers we tried loaded on the first page after installing on the ${joinAnd(failed.map(([, label]) => label))}. That is a fault in ro: that first page was not protected.`);
  }
  if (unclear.length) out.push(`On the ${joinAnd(unclear.map(([, label]) => label))}, the first page could not be checked: the network test failed.`);
  out.push('If the blocker cannot start at all, ro opens pages anyway and tells you so.');
  return `<p>${out.join(' ')}</p>`;
}

function renderPhones(data) {
  const devices = [['iphone', 'iPhone', data.devices?.iphone], ['ipad', 'iPad', data.devices?.ipad]];
  const measured = devices.filter(([, , d]) => d);
  if (!measured.length) return '<p>iPhone and iPad are not measured yet.</p>';
  const days = [...new Set(measured.map(([, , d]) => d.date))].sort().map(longDate).join(' and ');
  const version = measured[0][2].ro?.version ?? '?';
  const who = devices.map(([kind, label, d]) => (d ? ` The ${label} was an ${esc(deviceName(d.model))} on ${systemName(kind, d.runtime)}.` : ` The ${label} was not measured.`)).join('');
  const withVerdicts = devices.every(([, , d]) => !d || d.cyt?.verdicts);
  const lines = [
    `<p>We measured these on ${days} in Apple's simulators.${who} We used ro ${esc(version)} with default settings.</p>`,
    "<p>A simulator runs the real iPhone system and the real ro. So the blocking, the browser name and the signals are true. But a simulator borrows the Mac's chip and screen. Its fingerprint numbers would describe no real device, so we do not print them.</p>",
  ];
  if (!withVerdicts) lines.push("<p>EFF's test ran here too. On a simulator its answers can only be read from a picture, not as data, so this table leaves them out.</p>");
  const cell = (d, fn) => (d ? fn(d) : 'Not measured');
  const row = (label, fn) => `<tr><th scope="row">${label}</th><td>${cell(devices[0][2], fn)}</td><td>${cell(devices[1][2], fn)}</td></tr>`;
  lines.push(
    '<div class="table-box" role="region" aria-labelledby="phones-caption" tabindex="0">',
    '<table>',
    `<caption id="phones-caption"><span>What we found for ro in Apple's simulators, ${days}.</span></caption>`,
    '<thead>',
    '<tr><th scope="col">Check</th><th scope="col">iPhone</th><th scope="col">iPad</th></tr>',
    '</thead>',
    '<tbody>',
  );
  if (withVerdicts) {
    lines.push(
      row('EFF overall verdict', (d) => esc(d.cyt.verdicts.overall ?? 'Not shown')),
      row('Blocking tracking ads?', (d) => esc(d.cyt.verdicts.ads ?? 'Not shown')),
      row('Blocking invisible trackers?', (d) => esc(d.cyt.verdicts.trackers ?? 'Not shown')),
    );
  }
  lines.push(
    row('Name sites see', (d) => nameSitesSee(d === devices[0][2] ? 'iphone' : 'ipad', d)),
    ...(measured.some(([, , d]) => d.safari) ? [row('Same name as Safari on this device, letter for letter', sameAsSafari)] : []),
    row('&ldquo;Do not sell or share&rdquo; signal sent', gpcSent),
    row('Known trackers we tried ourselves: Google Analytics, DoubleClick, the Facebook pixel', (d) => trackersCell(d)),
    row('The same trackers on the first page after installing', (d) => trackersCell(d, 'first')),
    '</tbody>',
    '</table>',
    '</div>',
  );
  const firstLaunch = renderFirstLaunch(measured);
  if (firstLaunch) lines.push(firstLaunch);
  return lines.join('\n');
}

/** Every region's HTML, from the published data. `today` (YYYY-MM-DD) decides only the stale line. */
export function renderRegions(data, { today }) {
  return {
    updated: renderUpdated(data),
    notice: renderNotice(data, today),
    verdicts: renderVerdicts(data),
    'bits-example': renderBitsExample(data),
    detail: renderDetail(data),
    'screen-note': renderScreenNote(data),
    phones: renderPhones(data),
  };
}

const MARKER = /<!-- privacy-report:(begin|end) ([a-z-]+) -->/g;

/** Where each region's body starts and ends; throws when a marker is missing, doubled, unknown, nested or out of order. */
export function findRegions(html) {
  const found = new Map();
  let open = null;
  for (const match of html.matchAll(MARKER)) {
    const [text, side, name] = match;
    if (!REGIONS.includes(name)) throw new Error(`unknown region marker "${name}"`);
    if (side === 'begin') {
      if (open) throw new Error(`region "${name}" begins inside region "${open.name}"`);
      if (found.has(name)) throw new Error(`region "${name}" appears more than once`);
      open = { name, start: match.index + text.length };
    } else {
      if (!open || open.name !== name) throw new Error(`region "${name}" ends without its begin marker`);
      found.set(name, { start: open.start, end: match.index });
      open = null;
    }
  }
  if (open) throw new Error(`region "${open.name}" has no end marker`);
  for (const name of REGIONS) if (!found.has(name)) throw new Error(`region "${name}" is missing`);
  return found;
}

/** The page with each region's body replaced; nothing outside the markers changes. */
export function applyRegions(html, regions) {
  const found = findRegions(html);
  const ordered = [...found.entries()].sort((a, b) => b[1].start - a[1].start);
  let out = html;
  for (const [name, { start, end }] of ordered) {
    if (typeof regions[name] !== 'string') throw new Error(`no content for region "${name}"`);
    out = `${out.slice(0, start)}\n${regions[name]}\n${out.slice(end)}`;
  }
  return out;
}

/** The page with every region body emptied: two pages with the same skeleton differ only inside markers. */
export function skeleton(html) {
  const found = findRegions(html);
  const ordered = [...found.values()].sort((a, b) => b.start - a.start);
  let out = html;
  for (const { start, end } of ordered) out = out.slice(0, start) + out.slice(end);
  return out;
}
