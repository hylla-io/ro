// Cover Your Tracks (EFF): what the page script reads out of the results
// page, and the pure parser that turns that into the report's data.

export const CYT_URL = 'https://coveryourtracks.eff.org/kcarter?aat=1';

/** EFF's own hosts the test page loads or sends the browser to. */
export const CYT_HOSTS = [
  'coveryourtracks.eff.org',
  'firstpartysimulator.net',
  'firstpartysimulator.org',
  'trackersimulator.org',
  'eviltracker.net',
  'do-not-tracker.org',
  'anon-stats.eff.org',
  'www.eff.org',
];

/**
 * The body of an async function run in the results page (the harness's eval
 * op). It returns { done: false } until the page has finished its tests.
 */
export const READ_JS = String.raw`
const t = (s) => { const e = document.querySelector(s); return e ? e.innerText.trim() : null; };
const table = document.querySelector('#fingerprintTable');
const done = location.pathname.startsWith('/results') && !!t('#fp_status')
  && !document.querySelector('#fp_status img') && !!table && table.innerText.trim().length > 50;
const base = { path: location.pathname, host: location.host, done };
if (!done) return base;
const statuses = Array.from(document.querySelectorAll('[id$="_status"]')).map((e) => ({
  id: e.id,
  visible: !!(e.closest('tr') && e.closest('tr').offsetParent !== null),
  text: e.innerText.trim(),
}));
const rows = Array.from(document.querySelectorAll('.detailed-results > div')).map((d) => d.innerText.trim());
return Object.assign(base, { summary: t('#summary_sentence'), statuses, fingerprintText: table.innerText, rows });
`;

const STATUS_KEYS = { ad_status: 'ads', tracker_status: 'trackers', fp_status: 'fingerprint' };

/** "◕ your browser has a randomized fingerprint" -> "Your browser has a randomized fingerprint". */
export function cleanVerdict(text) {
  const plain = String(text ?? '').replace(/^[^\p{L}\p{N}]+/u, '').trim().replace(/\.$/, '');
  return plain ? plain[0].toUpperCase() + plain.slice(1) : null;
}

/** "you have strong protection against Web tracking." -> "Strong protection against Web tracking". */
export function cleanSummary(text) {
  const plain = String(text ?? '').trim().replace(/^our tests indicate that\s+/i, '').replace(/^you have\s+/i, '');
  return cleanVerdict(plain);
}

function number(text) {
  if (text == null) return null;
  const value = Number(String(text).replace(/,/g, ''));
  return Number.isFinite(value) ? (Object.is(value, -0) ? 0 : value) : null;
}

/** One detailed-results block: name, value, bits and "one in x". */
export function parseRow(block) {
  const lines = String(block).split('\n');
  const name = lines[0].trim();
  const what = block.indexOf('\n\nWHAT IS THIS?');
  const value = block.slice(lines[0].length + 1, what < 0 ? undefined : what).trim();
  const bits = /Bits of identifying information:\s*(-?[\d.]+)/.exec(block);
  const oneIn = /One in x browsers have this value:\s*([\d.,]+)/.exec(block);
  if (!name || !bits || !oneIn) return null;
  return { name, value, bits: number(bits[1]), oneIn: number(oneIn[1]) };
}

/**
 * What READ_JS returned, as the report's Cover Your Tracks record. A run that
 * never reached the results page gives done: false and nulls.
 */
export function parseCytRead(read) {
  const empty = { done: false, summary: null, verdicts: null, sampleSize: null, sampleDays: null, totalBits: null, rows: [] };
  if (!read || !read.done) return empty;
  const verdicts = { overall: cleanSummary(read.summary), ads: null, trackers: null, fingerprint: null };
  for (const status of read.statuses ?? []) {
    const key = STATUS_KEYS[status.id];
    if (key) verdicts[key] = cleanVerdict(status.text);
  }
  const text = String(read.fingerprintText ?? '');
  const sample = /among the ([\d,]+) tested in the past (\d+) days/.exec(text);
  const bits = /conveys (?:at least )?([\d.]+) bits/.exec(text);
  const seen = new Set();
  const rows = [];
  for (const block of read.rows ?? []) {
    const row = parseRow(block);
    if (row && !seen.has(row.name)) {
      seen.add(row.name);
      rows.push(row);
    }
  }
  return {
    done: true,
    summary: read.summary ? String(read.summary).trim() : null,
    verdicts,
    sampleSize: sample ? number(sample[1]) : null,
    sampleDays: sample ? number(sample[2]) : null,
    totalBits: bits ? number(bits[1]) : null,
    rows,
  };
}
