// The local test server: loopback only, a random port and a random path
// token, so no other page or program can guess its addresses. It serves the
// probe page and the tracking-code pages, and keeps every request it sees
// (headers that matter here only) and every report the probe page sends.

import http from 'node:http';
import { randomBytes } from 'node:crypto';
import { probePage } from './probes.mjs';

const GIF = Buffer.from('47494638396101000100800000000000ffffff21f90401000000002c00000000010001000002024401003b', 'hex');
const TAG = /^[a-z0-9-]{1,48}$/;

function page(title, body, head = '') {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${title}</title>${head}</head><body><h1>${title}</h1>${body}</body></html>`;
}

export async function startServer({ log = () => {} } = {}) {
  const token = randomBytes(16).toString('hex');
  const started = Date.now();
  const requests = [];
  const reports = new Map();
  const reportTimes = new Map();
  const waiters = new Map();
  let stray = 0;
  let port = 0;
  const bases = () => ({
    ip: `http://127.0.0.1:${port}/${token}/`,
    name: `http://localhost:${port}/${token}/`,
  });

  const handler = (req, res) => {
    const url = new URL(req.url, 'http://local');
    const prefix = `/${token}/`;
    if (!url.pathname.startsWith(prefix)) {
      stray += 1;
      res.writeHead(404, { 'cache-control': 'no-store' });
      return res.end();
    }
    const path = url.pathname.slice(prefix.length);
    const tag = TAG.test(url.searchParams.get('tag') ?? '') ? url.searchParams.get('tag') : null;
    const record = {
      t: Date.now() - started,
      method: req.method,
      host: req.headers.host ?? null,
      path,
      query: url.search.replace(/[?&]tag=[^&]*/, '').replace(/^&/, '?'),
      tag,
      userAgent: req.headers['user-agent'] ?? null,
      gpc: req.headers['sec-gpc'] ?? null,
      dest: req.headers['sec-fetch-dest'] ?? null,
      referer: req.headers.referer ?? null,
    };
    requests.push(record);
    const html = (body) => {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
      res.end(body);
    };
    const { ip, name } = bases();
    switch (path) {
      case 'probe':
        return html(probePage(tag ?? 'untagged', { light: url.searchParams.get('light') === '1', cookie: url.searchParams.get('cookie') === '1' }));
      case 'ua':
        // Opened in another browser (Safari in a simulator): only its
        // request's User-Agent header is wanted, kept in requests.
        return html(page('ro privacy report: browser name', '<p>Read. This page can be closed.</p>'));
      case 'pixel.gif':
        res.writeHead(200, { 'content-type': 'image/gif', 'cache-control': 'no-store' });
        return res.end(GIF);
      case 'report': {
        if (req.method !== 'POST') break;
        let body = '';
        req.setEncoding('utf8');
        req.on('data', (chunk) => {
          body += chunk;
          if (body.length > 65_536) req.destroy();
        });
        req.on('end', () => {
          let parsed = null;
          try {
            parsed = JSON.parse(body);
          } catch {
            log(`a report for ${tag} was not JSON`);
          }
          if (tag && parsed) {
            reports.set(tag, parsed);
            reportTimes.set(tag, Date.now() - started);
            for (const resolve of waiters.get(tag) ?? []) resolve(parsed);
            waiters.delete(tag);
          }
          res.writeHead(204, { 'cache-control': 'no-store' });
          res.end();
        });
        return;
      }
      case 'codes/a':
        return html(page('Page A',
          `<p><a id="cross" href="${name}codes/b?utm_source=x&amp;id=7&amp;fbclid=y">another site, with codes</a></p>` +
          `<p><a id="same" href="${ip}codes/s?utm_source=x&amp;id=1">same site, with codes</a></p>` +
          `<p><a id="semi" href="${name}codes/semi?utm_source=x;id=2">another site, semicolon query</a></p>` +
          `<p><a id="loop" href="${name}codes/land?id=7&amp;utm_source=x">another site that adds its codes back</a></p>`));
      case 'ref/src': {
        // The strict-room referrer cases, each a way to reach the other
        // site: a link, the same link in a new tab (target=_blank, or opened
        // by a modifier click on "go"), a link within this site that the
        // server sends on to the other site, and a download from it.
        const at = `tag=${tag ?? 'untagged'}`;
        return html(page('Referrer source',
          `<p><a id="go" href="${name}ref/dst?${at}">another site</a></p>` +
          `<p><a id="blank" target="_blank" href="${name}ref/dst?${at}">another site, in a new tab</a></p>` +
          `<p><a id="hop" href="${ip}ref/hop?${at}">this site, sent on to another</a></p>` +
          `<p><a id="file" download href="${name}ref/file?${at}">a download from another site</a></p>` +
          `<p><a id="filehop" download href="${ip}ref/filehop?${at}">a download from this site, sent on to another</a></p>`));
      }
      case 'ref/dst':
        // The page reports what it reads as document.referrer.
        return html(page('Referrer target', `<img alt="" src="${name}ref/picture.png?tag=${tag ?? 'untagged'}">` +
          `<script>new Image().src = 'seen.gif?tag=${tag ?? 'untagged'}&r=' + encodeURIComponent(document.referrer);</script>`));
      case 'ref/hop':
        res.writeHead(302, { location: `${name}ref/dst?tag=${tag ?? 'untagged'}`, 'cache-control': 'no-store' });
        return res.end();
      case 'ref/filehop':
        res.writeHead(302, { location: `${name}ref/file?tag=${tag ?? 'untagged'}`, 'cache-control': 'no-store' });
        return res.end();
      case 'ref/file':
        res.writeHead(200, { 'content-type': 'text/plain', 'content-disposition': 'attachment; filename="ro-referrer-check.txt"', 'cache-control': 'no-store' });
        return res.end('ro referrer check\n');
      case 'ref/picture.png':
      case 'ref/seen.gif':
        res.writeHead(200, { 'content-type': 'image/gif', 'cache-control': 'no-store' });
        return res.end(GIF);
      case 'codes/b':
      case 'codes/s':
      case 'codes/semi':
        return html(page(`Page ${path.slice(6)}`, '<p>landed</p>'));
      case 'codes/land':
        if (url.searchParams.has('utm_source')) return html(page('Landed with codes', '<p>final</p>'));
        return html(page('Landed without codes', '<p>bouncing</p>', `<meta http-equiv="refresh" content="0;url=${ip}codes/hop?id=7">`));
      case 'codes/hop':
        return html(page('Hop', `<script>location.replace(${JSON.stringify(`${name}codes/land?id=7&utm_source=x`)})</script>`));
      default:
        break;
    }
    res.writeHead(404, { 'cache-control': 'no-store' });
    res.end();
  };

  const v4 = http.createServer(handler);
  await new Promise((resolve, reject) => {
    v4.once('error', reject);
    v4.listen(0, '127.0.0.1', resolve);
  });
  port = v4.address().port;
  // "localhost" is a second site for the tracking-code test; it may resolve
  // to ::1 first, so the same port listens on IPv6 loopback when it can.
  const v6 = http.createServer(handler);
  await new Promise((resolve) => {
    v6.once('error', () => resolve());
    v6.listen(port, '::1', resolve);
  });

  return {
    token,
    port,
    get bases() {
      return bases();
    },
    requests,
    reports,
    reportTimes,
    strayCount: () => stray,
    /** The probe page's report for a tag, or null after ms. */
    waitReport(tag, ms) {
      if (reports.has(tag)) return Promise.resolve(reports.get(tag));
      return new Promise((resolve) => {
        const timer = setTimeout(() => resolve(null), ms);
        const list = waiters.get(tag) ?? [];
        list.push((report) => {
          clearTimeout(timer);
          resolve(report);
        });
        waiters.set(tag, list);
      });
    },
    /** The first request for a path and tag, or null after ms. */
    async waitRequest(path, tag, ms) {
      const deadline = Date.now() + ms;
      for (;;) {
        const found = requests.find((r) => r.path === path && r.tag === tag);
        if (found || Date.now() >= deadline) return found ?? null;
        await new Promise((resolve) => setTimeout(resolve, 250));
      }
    },
    /** The document request for a probe page tag. */
    pageRequest(tag) {
      return requests.find((r) => r.path === 'probe' && r.tag === tag) ?? null;
    },
    since(t) {
      return requests.filter((r) => r.t >= t);
    },
    now: () => Date.now() - started,
    close() {
      v4.close();
      v6.close();
      v4.closeAllConnections?.();
      v6.closeAllConnections?.();
    },
  };
}
