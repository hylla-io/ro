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

/**
 * A consent script the cookie-banner list names (`||cookiebot.com^$third-party`
 * in easylist-cookie) and no base list blocks from a local page. It is
 * contacted only while the list is off.
 */
export const COOKIE_PROBE = { name: 'cookiebot-consent-script', kind: 'consent', tag: 'script', url: 'https://consent.cookiebot.com/uc.js' };

/** Every outside host the probe page names. */
export function probeHosts() {
  return [...new Set(PROBES.filter((p) => p.url.startsWith('https://')).map((p) => new URL(p.url).host))];
}

/** How long a light page waits before it reports, so the app has placed it. */
export const LIGHT_SETTLE_MS = 2_000;

/** How long one probe may take before it counts as "timeout". */
export const PROBE_TIMEOUT_MS = 12_000;

/**
 * The probe page. It loads every probe, then reports what the page saw to
 * the local server's report address with fetch, as data. Relative addresses
 * keep it under the run's random path. A light page loads no probe: it only
 * reports the browser's name, its privacy signal and its size, after a short
 * wait, so the size is the one the app settled on. A cookie page loads only
 * the consent script.
 */
export function probePage(tag, { light = false, cookie = false } = {}) {
  const list = cookie ? [COOKIE_PROBE] : light ? [] : PROBES;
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
const settle = ${light ? LIGHT_SETTLE_MS : 0};
Promise.all(runs).then(() => new Promise((resolve) => setTimeout(resolve, settle))).then(() => {
  const pair = (a, b) => (Number.isFinite(a) && Number.isFinite(b) ? [a, b] : null);
  const report = {
    tag: ${JSON.stringify(tag)},
    userAgent: navigator.userAgent,
    platform: navigator.platform,
    globalPrivacyControl: 'globalPrivacyControl' in navigator ? navigator.globalPrivacyControl : null,
    size: {
      inner: pair(innerWidth, innerHeight),
      screen: pair(screen.width, screen.height),
      avail: pair(screen.availWidth, screen.availHeight),
      outer: pair(outerWidth, outerHeight),
      visual: window.visualViewport ? pair(visualViewport.width, visualViewport.height) : null,
      devicePixelRatio,
    },
    probes: results,
  };
  document.getElementById('out').textContent = JSON.stringify(report, null, 1);
  fetch('report?tag=' + encodeURIComponent(report.tag), { method: 'POST', headers: { 'content-type': 'text/plain' }, body: JSON.stringify(report) });
});
</script></body></html>`;
}
