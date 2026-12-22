// The fixed list of outside addresses the probe page asks for, and the page
// itself. Trackers must be blocked; controls must load, which shows the
// network worked, so a blocked tracker is the blocker's doing.
//
// A tracker that is NOT blocked is really contacted: that is the failure the
// probe is there to catch.

export const PROBES = [
  { name: 'google-analytics-script', kind: 'tracker', tag: 'script', url: 'https://www.google-analytics.com/analytics.js' },
  { name: 'google-analytics-pixel', kind: 'tracker', tag: 'img', url: 'https://www.google-analytics.com/collect?v=1&t=pageview' },
  { name: 'doubleclick-ads-script', kind: 'tracker', tag: 'script', url: 'https://securepubads.g.doubleclick.net/tag/js/gpt.js' },
  { name: 'facebook-pixel-script', kind: 'tracker', tag: 'script', url: 'https://connect.facebook.net/en_US/fbevents.js' },
  { name: 'local-control-pixel', kind: 'control', tag: 'img', url: 'pixel.gif' },
  { name: 'jquery-control-script', kind: 'control', tag: 'script', url: 'https://code.jquery.com/jquery-3.7.1.min.js' },
  { name: 'wikipedia-control-icon', kind: 'control', tag: 'img', url: 'https://www.wikipedia.org/static/favicon/wikipedia.ico' },
];

/** Every outside host the probe page names. */
export function probeHosts() {
  return [...new Set(PROBES.filter((p) => p.url.startsWith('https://')).map((p) => new URL(p.url).host))];
}

export const MAX_ATTEMPTS = 40;

/** How long one probe may take before it counts as "timeout". */
export const PROBE_TIMEOUT_MS = 12_000;

/**
 * The probe page. It loads every probe, then reports what the page saw to
 * the local server's report address with fetch, as data. Relative addresses
 * keep it under the run's random path. A light page loads no probe: it only
 * reports the browser's name and its privacy signal. A repeating page loads
 * itself again every two seconds until the trackers are blocked, at most
 * MAX_ATTEMPTS times; each attempt reports as "<tag>-try<n>" (the first as
 * "<tag>"), so a first launch shows when the blocker became ready.
 */
export function probePage(tag, { light = false, repeat = false, attempt = 1 } = {}) {
  const list = light ? [] : PROBES;
  const probes = JSON.stringify(list.map(({ name, kind, tag: element, url }) => ({ name, kind, element, url })));
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>ro privacy report probe</title></head>
<body><h1>ro privacy report probe</h1><p>This page checks what a website sees. It reports to this computer only.</p><pre id="out">running</pre>
<script>
const probes = ${probes};
const results = {};
const runs = probes.map((probe) => new Promise((resolve) => {
  const element = document.createElement(probe.element);
  const started = performance.now();
  let settled = false;
  const finish = (result) => {
    if (settled) return;
    settled = true;
    results[probe.name] = { result, ms: Math.round(performance.now() - started) };
    resolve();
  };
  element.onload = () => finish('load');
  element.onerror = () => finish('error');
  setTimeout(() => finish('timeout'), ${PROBE_TIMEOUT_MS});
  element.src = probe.url;
  document.body.appendChild(element);
}));
Promise.all(runs).then(() => {
  const report = {
    tag: ${JSON.stringify(attempt > 1 ? `${tag}-try${attempt}` : tag)},
    attempt: ${attempt},
    userAgent: navigator.userAgent,
    platform: navigator.platform,
    globalPrivacyControl: 'globalPrivacyControl' in navigator ? navigator.globalPrivacyControl : null,
    probes: results,
  };
  document.getElementById('out').textContent = JSON.stringify(report, null, 1);
  const sent = fetch('report?tag=' + encodeURIComponent(report.tag), { method: 'POST', headers: { 'content-type': 'text/plain' }, body: JSON.stringify(report) });
  const blocked = probes.every((p) => p.kind === 'control' ? results[p.name].result === 'load' : results[p.name].result === 'error');
  if (${repeat} && !blocked && ${attempt} < ${MAX_ATTEMPTS}) {
    sent.finally(() => setTimeout(() => location.replace('probe?tag=' + encodeURIComponent(${JSON.stringify(tag)}) + '&repeat=1&try=${attempt + 1}'), 2000));
  }
});
</script></body></html>`;
}
