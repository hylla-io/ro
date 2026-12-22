// The page generator: exact regions from data, idempotence, marker safety.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { applyRegions, findRegions, renderRegions, skeleton, REGIONS } from './lib/page.mjs';
import { mergePublished, validate } from './lib/report.mjs';
import { device, results } from './fixtures.mjs';

const docs = new URL('../../docs/', import.meta.url);
const page = readFileSync(new URL('protection.html', docs), 'utf8');
const published = JSON.parse(readFileSync(new URL('protection-data.json', docs), 'utf8'));

function publishedFrom(run, today = '2026-12-21') {
  return mergePublished(null, run, today).data;
}

test('the verdict table is made exactly from the data', () => {
  const regions = renderRegions(publishedFrom(results()), { today: '2026-12-21' });
  assert.equal(regions.verdicts, [
    '<div class="table-box" role="region" aria-labelledby="verdicts-caption" tabindex="0">',
    '<table>',
    '<caption id="verdicts-caption"><span>EFF\'s verdicts for ro on a Mac, 21 December 2026.</span></caption>',
    '<thead>',
    '<tr><th scope="col">EFF asks</th><th scope="col">ro</th><th scope="col">ro, private window</th></tr>',
    '</thead>',
    '<tbody>',
    '<tr><th scope="row">Overall</th><td>Strong protection against Web tracking</td><td>Strong protection against Web tracking</td></tr>',
    '<tr><th scope="row">Blocking tracking ads?</th><td>Yes</td><td>Yes</td></tr>',
    '<tr><th scope="row">Blocking invisible trackers?</th><td>Yes</td><td>Yes</td></tr>',
    '<tr><th scope="row">Protecting you from fingerprinting?</th><td>Your browser has a randomized fingerprint</td><td>Your browser has a randomized fingerprint</td></tr>',
    '</tbody>',
    '</table>',
    '</div>',
    '<p>EFF compares you with the browsers it tested in the past 45 days: about 315,000. A second run later the same day gave the same verdicts.</p>',
  ].join('\n'));
});

test('the detailed table shows the chosen rows, in order, in plain words', () => {
  const { detail } = renderRegions(publishedFrom(results()), { today: '2026-12-21' });
  const body = detail.split('\n').filter((line) => line.startsWith('<tr><th scope="row">'));
  assert.deepEqual(body, [
    '<tr><th scope="row">Browser name (user agent)</th><td>Safari\'s own: <code>Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15</code></td><td class="num">5.86</td><td class="num">57.96</td></tr>',
    '<tr><th scope="row">Canvas drawing</th><td>Randomized by first party domain</td><td class="num">0.92</td><td class="num">1.9</td></tr>',
    '<tr><th scope="row">Screen size and colour depth</th><td>1464×1068, 24-bit</td><td class="num">17.27</td><td class="num">157,721</td></tr>',
    '<tr><th scope="row">Time zone</th><td>The Mac\'s own</td><td class="num">4.47</td><td class="num">22.09</td></tr>',
    '<tr><th scope="row">System fonts</th><td>4 common fonts, such as Arial, Helvetica and Times</td><td class="num">3.57</td><td class="num">11.85</td></tr>',
    '<tr><th scope="row">Language</th><td><code>en-US</code></td><td class="num">0.94</td><td class="num">1.92</td></tr>',
    '<tr><th scope="row">Do Not Track header</th><td>Not sent</td><td class="num">0.39</td><td class="num">1.31</td></tr>',
  ]);
  assert.match(detail, /The private window gave the same bits on every row except screen size: 16\.68 bits, one in 105,148\./);
  assert.ok(!detail.includes('Europe/Stockholm'), 'the time zone itself is never printed');
});

test('the published page is exactly what the published data renders', () => {
  assert.deepEqual(validate(published, 'published'), []);
  const regions = renderRegions(published, { today: published.publishedOn });
  assert.equal(applyRegions(page, regions), page);
});

test('publishing the same run twice changes nothing the second time', () => {
  const run = results();
  const first = mergePublished(published, run, '2026-12-22').data;
  const once = applyRegions(page, renderRegions(first, { today: '2026-12-22' }));
  const second = mergePublished(first, run, '2026-12-22').data;
  const twice = applyRegions(once, renderRegions(second, { today: '2026-12-22' }));
  assert.deepEqual(second, first);
  assert.equal(twice, once);
  assert.equal(skeleton(once), skeleton(page), 'only text inside the markers changed');
});

test('a missing, doubled, nested, unknown or unclosed marker is refused', () => {
  const begin = (name) => `<!-- privacy-report:begin ${name} -->`;
  const end = (name) => `<!-- privacy-report:end ${name} -->`;
  const regions = renderRegions(published, { today: published.publishedOn });
  const cases = {
    missing: page.replace(`${begin('phones')}`, ''),
    'missing end': page.replace(`${end('detail')}`, ''),
    doubled: page.replace('</main>', `${begin('notice')}\n${end('notice')}\n</main>`),
    nested: page.replace(`${end('verdicts')}`, `${begin('detail')}${end('verdicts')}`),
    unknown: page.replace('</main>', `${begin('extra')}${end('extra')}</main>`),
  };
  for (const [name, broken] of Object.entries(cases)) {
    assert.throws(() => applyRegions(broken, regions), Error, name);
  }
  assert.equal(findRegions(page).size, REGIONS.length);
});

test('the stale line shows only when the oldest data is over 45 days old', () => {
  const data = publishedFrom(results());
  assert.ok(!renderRegions(data, { today: '2027-02-04' }).notice.includes('These numbers are from'));
  assert.equal(renderRegions(data, { today: '2027-02-05' }).notice.split('\n')[1], '<p>These numbers are from 21 December 2026.</p>');
});

test('phones without readable EFF verdicts leave those rows out and say why', () => {
  const { phones } = renderRegions(publishedFrom(results()), { today: '2026-12-21' });
  assert.ok(!phones.includes('EFF overall verdict'));
  assert.match(phones, /can only be read from a picture/);
  assert.match(phones, /<tr><th scope="row">Name sites see<\/th><td>Safari on iPhone, ending <code>Version\/27\.3 Mobile\/15E148 Safari\/604\.1<\/code><\/td><td>Safari's desktop-class name, as Safari on iPad sends by default<\/td><\/tr>/);
  assert.ok(!phones.includes('is a fault in ro'));
});

test('a first launch with trackers blocked is said plainly, with the seconds to the first page', () => {
  const { phones } = renderRegions(publishedFrom(results()), { today: '2026-12-21' });
  assert.match(phones, /<p>On the very first launch after installing, the blocker needs a few seconds to get ready\. An earlier test found that pages opened in those seconds were not blocked\. Now a page waits until the blocker is ready\. On a fresh install in the simulator, the first page came 5\.1 seconds after launch on the iPhone and 5\.1 seconds after launch on the iPad\. On the second launch it came after 1\.3 seconds and 1\.3 seconds\. Every tracker we tried was blocked on that first page on the iPhone and iPad\. If the blocker cannot start at all, ro opens pages anyway and tells you so\.<\/p>/);
  assert.match(phones, /<tr><th scope="row">The same trackers on the first page after installing<\/th><td>Blocked<\/td><td>Blocked<\/td><\/tr>/);
  assert.ok(!/fix|being built/i.test(phones), 'no sentence about a fix still to come');
});

test('the phone table says whether ro sends Safari\'s name letter for letter', () => {
  const other = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3.1 Mobile/15E148 Safari/604.1';
  const run = results({ devices: { iphone: device('iphone', { safari: other }), ipad: device('ipad', { safari: null }) } });
  const { phones } = renderRegions(publishedFrom(run), { today: '2026-12-21' });
  assert.match(phones, /<tr><th scope="row">Same name as Safari on this device, letter for letter<\/th><td>No<\/td><td>Could not read Safari<\/td><\/tr>/);
  const same = renderRegions(publishedFrom(results()), { today: '2026-12-21' }).phones;
  assert.match(same, /letter for letter<\/th><td>Yes<\/td><td>Yes<\/td>/);
});

test('a first launch that lets trackers through is reported as a fault', () => {
  const verdicts = { overall: 'Strong protection against Web tracking', ads: 'Yes', trackers: 'Yes', fingerprint: 'x' };
  const run = results({ devices: { iphone: device('iphone', { first: 'error', verdicts }), ipad: device('ipad', { first: 'load', verdicts }) } });
  const { phones } = renderRegions(publishedFrom(run), { today: '2026-12-21' });
  assert.match(phones, /<tr><th scope="row">EFF overall verdict<\/th>/);
  assert.match(phones, /ro is meant to hold pages until it is\. On a fresh install in the simulator, the first page came 5\.1 seconds after launch on the iPhone\. On the second launch it came after 1\.3 seconds\. Every tracker we tried was blocked on that first page on the iPhone\. But in this test, trackers we tried loaded on the first page after installing on the iPad\. That is a fault in ro: that first page was not protected\./);
  assert.ok(!phones.includes('Now a page waits'), 'no claim that the wait works when it did not');
  assert.ok(!/<(strong|b)>/.test(phones), 'no bold');
});
