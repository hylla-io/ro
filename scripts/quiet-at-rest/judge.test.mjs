import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { appAttempts, judge, parseAllowList, parseAnswer, parsePacket, parseProxyLog, parseQuery, readPackets, summary } from './judge.mjs';
import { APP_NAMES, mayRecord, parseArguments } from './run.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const fixture = (name, file) => readFileSync(path.join(HERE, 'fixtures', name, file), 'utf8');
const allow = parseAllowList(readFileSync(path.join(HERE, 'allowed-hosts.json'), 'utf8'));
const verdictOf = (name) =>
  judge({ allow, proxyEvents: parseProxyLog(fixture(name, 'proxy.jsonl')), packetsText: fixture(name, 'packets.txt'), appNames: APP_NAMES, proxyPid: 3100, proxyPort: 49152 });

test('a packet line gives its process, direction and endpoints', () => {
  for (const [line, want] of [
    [
      '2026-12-22 03:23:00.1 (proc ro-desktop:4242, eproc ro-desktop:4242, out) IP 10.1.0.4.50200 > 93.184.216.50.443: Flags [S], seq 1, length 0',
      { proc: 'ro-desktop', eproc: 'ro-desktop', dir: 'out', dst: { ip: '93.184.216.50', port: 443 }, proto: 'tcp', syn: true },
    ],
    [
      '2026-12-22 03:23:00.1 (proc com.apple.WebKit:4300, eproc ro-desktop:4242, out) IP6 2001:db8::4.50300 > 2606:4700::6810:1.443: UDP, length 1200',
      { proc: 'com.apple.WebKit', eproc: 'ro-desktop', dir: 'out', dst: { ip: '2606:4700::6810:1', port: 443 }, proto: 'udp', syn: false },
    ],
    [
      '2026-12-22 03:23:00.1 (proc node:3100, eproc node:3100, out) IP 127.0.0.1.49152 > 127.0.0.1.50001: Flags [S.], ack 101, length 0',
      { proc: 'node', eproc: 'node', dir: 'out', dst: { ip: '127.0.0.1', port: 50001 }, proto: 'tcp', syn: false },
    ],
    [
      '2026-12-22 03:23:00.1 (proc trustd:210, in) IP 17.253.1.1.80 > 10.1.0.4.50101: Flags [S.E], length 0',
      { proc: 'trustd', eproc: null, dir: 'in', dst: { ip: '10.1.0.4', port: 50101 }, proto: 'tcp', syn: false },
    ],
  ]) {
    const packet = parsePacket(line);
    assert.equal(packet.proc?.name ?? null, want.proc, line);
    assert.equal(packet.eproc?.name ?? null, want.eproc, line);
    assert.equal(packet.dir, want.dir, line);
    assert.deepEqual(packet.dst, want.dst, line);
    assert.equal(packet.proto, want.proto, line);
    assert.equal(packet.syn, want.syn, line);
  }
  assert.equal(parsePacket('tcpdump: listening on pktap'), null);
  assert.equal(parsePacket('2026-12-22 IP 1.2.3.4.5 > 5.6.7.8.443: Flags [S]'), null);
});

test('DNS queries and answers are read from the packet text', () => {
  assert.deepEqual(parseQuery('1111+ A? easylist.to. (29)'), { id: 1111, type: 'A', name: 'easylist.to' });
  assert.deepEqual(parseQuery('2222+ [1au] AAAA? UBlockOrigin.github.io. (51)'), { id: 2222, type: 'AAAA', name: 'ublockorigin.github.io' });
  assert.deepEqual(parseQuery('3333+ Type65? metrics.example.net. (37)'), { id: 3333, type: 'Type65', name: 'metrics.example.net' });
  assert.deepEqual(parseAnswer('1111 2/0/0 A 104.21.0.10, A 172.67.0.10 (61)'), { id: 1111, addresses: ['104.21.0.10', '172.67.0.10'], cnames: [] });
  assert.deepEqual(parseAnswer('4444 2/0/0 CNAME cdn.example.net., AAAA 2606:4700::1 (90)'), { id: 4444, addresses: ['2606:4700::1'], cnames: ['cdn.example.net'] });
  assert.deepEqual(parseAnswer('5555 NXDomain 0/1/0 (100)'), { id: 5555, addresses: [], cnames: [] });
  const { names, queries } = readPackets(fixture('fail', 'packets.txt'), { appNames: APP_NAMES });
  assert.deepEqual([...names.get('185.199.108.153')], ['ublockorigin.github.io']);
  assert.deepEqual(queries.map((query) => query.name), ['metrics.example.net']);
});

test('only the app\'s first packets to other hosts are attempts', () => {
  const { packets } = readPackets(fixture('pass', 'packets.txt'), { appNames: APP_NAMES });
  // Loopback to the proxy, the proxy's own traffic, the runner and trustd are not ro's.
  assert.deepEqual(appAttempts(packets, { appNames: APP_NAMES }), []);
  const { packets: failing } = readPackets(fixture('fail', 'packets.txt'), { appNames: APP_NAMES });
  assert.deepEqual(
    appAttempts(failing, { appNames: APP_NAMES }).map(({ proto, ip, port, process }) => ({ proto, ip, port, process })),
    [
      { proto: 'tcp', ip: '93.184.216.50', port: 443, process: 'ro-desktop' },
      { proto: 'udp', ip: '2606:4700::6810:1', port: 443, process: 'ro-desktop' },
    ],
  );
});

test('the recorded sample of a quiet run passes', () => {
  const verdict = verdictOf('pass');
  assert.deepEqual(verdict.problems, []);
  assert.deepEqual(verdict.broken, []);
  assert.equal(verdict.ok, true);
  assert.deepEqual(
    verdict.contacted.map(({ host, port, count }) => ({ host, port, count })),
    [
      { host: 'easylist.to', port: 443, count: 1 },
      { host: 'ublockorigin.github.io', port: 443, count: 2 },
    ],
  );
});

test('a host off the list fails, whichever witness saw it', () => {
  const verdict = verdictOf('fail');
  assert.equal(verdict.ok, false);
  assert.deepEqual(verdict.problems, [
    '2606:4700::6810:1:443 (udp (QUIC); seen by packets (ro-desktop)) is not on the allow-list',
    'api.github.com:443 (tls via proxy; seen by proxy) is not on the allow-list',
    'metrics.example.net (dns A; seen by dns) is not on the allow-list',
    'metrics.example.net:443 (tcp; seen by packets (ro-desktop)) is not on the allow-list',
  ]);
});

test('a host seen once fails, and so does an allowed host on another port', () => {
  for (const event of [
    { kind: 'connect', host: 'telemetry.example.com', port: 443 },
    { kind: 'http', host: 'easylist.to', port: 80 },
  ]) {
    const verdict = judge({ allow, proxyEvents: [event], packetsText: fixture('pass', 'packets.txt'), appNames: APP_NAMES, proxyPid: 3100, proxyPort: 49152 });
    assert.equal(verdict.problems.length, 1, JSON.stringify(event));
  }
});

test('with a proxy set in ro, any connection of ro\'s that is not to the proxy fails', () => {
  const judgeManual = (name) =>
    judge({ allow, proxyEvents: parseProxyLog(fixture(name, 'proxy.jsonl')), packetsText: fixture(name, 'packets.txt'), appNames: APP_NAMES, proxyPid: 3100, proxyPort: 49152, manualProxy: true });
  // Everything went to the proxy: the quiet sample passes in this mode too.
  assert.deepEqual(judgeManual('pass').problems, []);
  assert.equal(judgeManual('pass').ok, true);
  // A direct connection, even to a listed host, and a lookup of ro's own fail.
  const verdict = judgeManual('fail');
  assert.equal(verdict.ok, false);
  assert.deepEqual(verdict.problems, [
    '2606:4700::6810:1:443 (udp (QUIC); seen by packets (ro-desktop)) went around the proxy set in ro',
    'api.github.com:443 (tls via proxy; seen by proxy) is not on the allow-list',
    'metrics.example.net (dns A; seen by dns) went around the proxy set in ro',
    'metrics.example.net:443 (tcp; seen by packets (ro-desktop)) went around the proxy set in ro',
  ]);
  const direct = '2026-12-22 03:23:03.000000 (proc ro-desktop:4242, eproc ro-desktop:4242, out) IP 10.1.0.4.50300 > 104.21.0.10.443: Flags [S], seq 9, win 65535, length 0\n';
  const withDirect = judge({ allow, proxyEvents: parseProxyLog(fixture('pass', 'proxy.jsonl')), packetsText: fixture('pass', 'packets.txt') + direct, appNames: APP_NAMES, proxyPid: 3100, proxyPort: 49152, manualProxy: true });
  assert.deepEqual(withDirect.problems, ['easylist.to:443 (tls via proxy; seen by proxy, packets (ro-desktop)) went around the proxy set in ro']);
  const text = summary({ verdict: withDirect, date: 'd', commit: 'c', runner: 'r', minutes: 10, appStatus: '', manualProxy: true });
  assert.match(text, /an HTTP proxy set in ro/);
  assert.match(text, /FAIL: ro went around the proxy set in ro/);
});

test('a capture without process names proves nothing', () => {
  const verdict = verdictOf('no-metadata');
  assert.equal(verdict.ok, false);
  assert.deepEqual(verdict.problems, []);
  assert.match(verdict.broken.join('\n'), /no packet with a process name/);
  assert.match(verdict.broken.join('\n'), /proxy's own outbound connections/);
});

test('the summary names the date, the commit and every host', () => {
  const text = summary({ verdict: verdictOf('pass'), date: '2026-12-22', commit: 'abc123', runner: 'GitHub-hosted macos15', minutes: 10, appStatus: 'The app quit when asked.' });
  for (const part of ['2026-12-22', 'abc123', 'macos15', '10 minutes', 'easylist.to', 'ublockorigin.github.io', 'Verdict: pass']) {
    assert.ok(text.includes(part), part);
  }
  assert.match(summary({ verdict: verdictOf('fail'), date: 'd', commit: 'c', runner: 'r', minutes: 10, appStatus: '' }), /FAIL/);
});

test('the allow-list needs a host, ports and a reason', () => {
  assert.throws(() => parseAllowList('{"hosts": []}'));
  assert.throws(() => parseAllowList('{"hosts": [{"host": "a.com", "ports": [443]}]}'));
  assert.throws(() => parseAllowList('{"hosts": [{"host": "a.com", "ports": [], "reason": "r"}]}'));
  assert.deepEqual([...allow.keys()], ['easylist.to', 'ublockorigin.github.io']);
});

test('recording is refused anywhere but a GitHub-hosted macOS runner', () => {
  assert.equal(mayRecord({}, 'darwin'), false);
  assert.equal(mayRecord({ GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'self-hosted' }, 'darwin'), false);
  assert.equal(mayRecord({ GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'github-hosted' }, 'linux'), false);
  assert.equal(mayRecord({ GITHUB_ACTIONS: 'true', RUNNER_ENVIRONMENT: 'github-hosted' }, 'darwin'), true);
  const env = { ...process.env };
  delete env.GITHUB_ACTIONS;
  delete env.RUNNER_ENVIRONMENT;
  const run = spawnSync(process.execPath, [path.join(HERE, 'run.mjs'), 'record', '--binary', '/nonexistent/ro', '--out', '/nonexistent/out'], { env, encoding: 'utf8' });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /only on a GitHub-hosted macOS runner/);
});

test('the judge command reads recorded logs and exits by the verdict', () => {
  for (const [name, status] of [['pass', 0], ['fail', 1], ['no-metadata', 2]]) {
    const run = spawnSync(process.execPath, [path.join(HERE, 'run.mjs'), 'judge', '--dir', path.join(HERE, 'fixtures', name)], { encoding: 'utf8' });
    assert.equal(run.status, status, `${name}: ${run.stdout}${run.stderr}`);
  }
});

test('options are checked before anything starts', () => {
  assert.deepEqual(parseArguments(['judge', '--dir', 'x']), { command: 'judge', minutes: 10, manualProxy: false, dir: 'x' });
  assert.equal(parseArguments(['record', '--binary', 'b', '--out', 'o', '--minutes', '2']).minutes, 2);
  assert.equal(parseArguments(['record', '--binary', 'b', '--out', 'o', '--manual-proxy']).manualProxy, true);
  assert.equal(parseArguments(['record', '--binary', 'b', '--out', 'o']).manualProxy, false);
  assert.throws(() => parseArguments(['judge', '--dir', 'x', '--manual-proxy', 'yes']));
  for (const argv of [['judge'], ['record', '--binary', 'b'], ['watch', '--dir', 'x'], ['judge', '--dir'], ['judge', '--dir', 'x', '--minutes', '0'], ['judge', '--dir', 'x', '--size', '1']]) {
    assert.throws(() => parseArguments(argv), argv.join(' '));
  }
});
