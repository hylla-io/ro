// Parse and judge what ro did at rest: pure functions over the recorded logs,
// so they run anywhere, with sample logs, and start nothing.
//
// Three logs feed the verdict:
//   proxy.jsonl   one JSON line per connection the recording proxy relayed
//                 (host and port only; no path, header or body).
//   packets.txt   tcpdump text from macOS's PKTAP interface with process
//                 metadata (-k NPD): "(proc NAME:PID, eproc NAME:PID, out)"
//                 before each packet. Only the headers are read.
//   The DNS lines are in packets.txt too (port 53): they name the hosts behind
//   the addresses, and a query mDNSResponder makes for ro carries ro as its
//   "eproc".

export const LOOPBACK = /^(127\.|::1$|0\.0\.0\.0$)/;

/** One packet line, or null for a line that is not one. */
export function parsePacket(line) {
  const meta = /\(([^()]*)\) (IP6?) (\S+) > (\S+): (.*)$/.exec(line);
  if (!meta) return null;
  const [, inside, family, from, to, rest] = meta;
  const proc = /(?:^|, )proc ([^,]*?):(\d+)(?:,|$)/.exec(inside);
  const eproc = /(?:^|, )eproc ([^,]*?):(\d+)(?:,|$)/.exec(inside);
  const dir = /(?:^|, )(in|out)(?:,|$)/.exec(inside);
  const split = (endpoint) => {
    const at = endpoint.lastIndexOf('.');
    return at < 0 ? null : { ip: endpoint.slice(0, at), port: Number(endpoint.slice(at + 1).replace(/:$/, '')) };
  };
  const src = split(from);
  const dst = split(to);
  if (!src || !dst || !Number.isInteger(src.port) || !Number.isInteger(dst.port)) return null;
  const flags = /^Flags \[([^\]]*)\]/.exec(rest);
  const proto = flags ? 'tcp' : /\btcp\b/i.test(rest) ? 'tcp' : 'udp';
  return {
    time: line.slice(0, line.indexOf('(')).trim(),
    proc: proc ? { name: proc[1], pid: Number(proc[2]) } : null,
    eproc: eproc ? { name: eproc[1], pid: Number(eproc[2]) } : null,
    dir: dir ? dir[1] : '',
    family,
    src,
    dst,
    proto,
    // A first SYN: S without the ACK dot (ECN may add E and W).
    syn: flags ? /S/.test(flags[1]) && !flags[1].includes('.') : false,
    rest,
  };
}

/** A DNS query in a packet's text: id, type and name. */
export function parseQuery(rest) {
  const query = /^(\d+)\+?(?:\s*\[[^\]]*\])*\s+(\S+)\? (\S+?)\.? \(\d+\)/.exec(rest);
  return query ? { id: Number(query[1]), type: query[2], name: query[3].toLowerCase() } : null;
}

/** A DNS answer in a packet's text: id and the addresses it gives. */
export function parseAnswer(rest) {
  const head = /^(\d+)[*\-|$]*(?: [A-Za-z]+)? (\d+)\/(\d+)\/(\d+)/.exec(rest);
  if (!head) return null;
  const addresses = [];
  for (const match of rest.matchAll(/\b(A|AAAA) ([0-9a-fA-F:.]+[0-9a-fA-F])(?=[, ]|$)/g)) {
    addresses.push(match[2].toLowerCase());
  }
  const cnames = [...rest.matchAll(/\bCNAME (\S+?)\.?(?=[, ]|$)/g)].map((match) => match[1].toLowerCase());
  return { id: Number(head[1]), addresses, cnames };
}

function isApp(process, names) {
  return Boolean(process) && names.some((name) => process.name === name || process.name.startsWith(name));
}

/**
 * Reads the packet log. `appNames` are process names (or name prefixes, as
 * the kernel cuts names at 16 characters) that count as ro: its own binary
 * and WebKit's helper processes, which no other program on the runner uses.
 */
export function readPackets(text, { appNames }) {
  const packets = [];
  for (const line of text.split('\n')) {
    const packet = parsePacket(line);
    if (packet) packets.push(packet);
  }
  const pending = new Map();
  const names = new Map();
  const queries = [];
  for (const packet of packets) {
    if (packet.dst.port === 53) {
      const query = parseQuery(packet.rest);
      if (!query) continue;
      pending.set(`${packet.src.ip}|${packet.src.port}|${query.id}`, query.name);
      const byApp = isApp(packet.proc, appNames) || isApp(packet.eproc, appNames);
      if (byApp) queries.push({ time: packet.time, name: query.name, type: query.type, proc: packet.proc, eproc: packet.eproc });
    } else if (packet.src.port === 53) {
      const answer = parseAnswer(packet.rest);
      if (!answer) continue;
      const asked = pending.get(`${packet.dst.ip}|${packet.dst.port}|${answer.id}`);
      if (!asked) continue;
      for (const address of answer.addresses) {
        if (!names.has(address)) names.set(address, new Set());
        names.get(address).add(asked);
      }
    }
  }
  return { packets, names, queries };
}

/** The app's outbound connection attempts: first SYNs and UDP flows, loopback and DNS left out. */
export function appAttempts(packets, { appNames }) {
  const seen = new Map();
  for (const packet of packets) {
    if (packet.dir === 'in') continue;
    if (!(isApp(packet.proc, appNames) || isApp(packet.eproc, appNames))) continue;
    if (LOOPBACK.test(packet.dst.ip) || packet.dst.port === 53) continue;
    if (packet.proto === 'tcp' && !packet.syn) continue;
    const key = `${packet.proto}|${packet.dst.ip}|${packet.dst.port}`;
    const entry = seen.get(key);
    if (entry) entry.count += 1;
    else seen.set(key, { proto: packet.proto, ip: packet.dst.ip, port: packet.dst.port, first: packet.time, count: 1, process: (packet.eproc && isApp(packet.eproc, appNames) ? packet.eproc : packet.proc).name });
  }
  return [...seen.values()];
}

export function parseProxyLog(text) {
  const events = [];
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    const event = JSON.parse(line);
    if (typeof event.host !== 'string' || !Number.isInteger(event.port)) throw new Error(`not a proxy event: ${line}`);
    events.push(event);
  }
  return events;
}

export function parseAllowList(text) {
  const list = JSON.parse(text);
  if (!Array.isArray(list.hosts) || list.hosts.length === 0) throw new Error('the allow-list has no hosts');
  const hosts = new Map();
  for (const entry of list.hosts) {
    if (typeof entry.host !== 'string' || !Array.isArray(entry.ports) || entry.ports.length === 0 || !String(entry.reason ?? '').trim()) {
      throw new Error(`allow-list entry needs host, ports and reason: ${JSON.stringify(entry)}`);
    }
    hosts.set(entry.host.toLowerCase(), new Set(entry.ports));
  }
  return hosts;
}

const allowedName = (allow, name, port) => allow.has(name) && (port === null || allow.get(name).has(port));

/**
 * The verdict. `problems` fail the run: a host off the list, seen even once
 * by any witness. `broken` means a witness could not vouch for the run, which
 * is no pass either. Timing never decides anything.
 */
export function judge({ allow, proxyEvents, packetsText, appNames, proxyPid, proxyPort, manualProxy = false }) {
  const { packets, names, queries } = readPackets(packetsText, { appNames });
  const contacted = new Map();
  const note = (key, item) => {
    const entry = contacted.get(key);
    if (entry) {
      entry.count += item.count ?? 1;
      entry.around ||= Boolean(item.around);
      for (const witness of item.witnesses) if (!entry.witnesses.includes(witness)) entry.witnesses.push(witness);
    } else contacted.set(key, { ...item, count: item.count ?? 1 });
  };
  for (const event of proxyEvents) {
    const host = event.host.toLowerCase();
    note(`${host}|${event.port}|tcp`, { host, port: event.port, protocol: event.kind === 'http' ? 'http via proxy' : 'tls via proxy', witnesses: ['proxy'], allowed: allowedName(allow, host, event.port) });
  }
  for (const attempt of appAttempts(packets, { appNames })) {
    const resolved = [...(names.get(attempt.ip.toLowerCase()) ?? [])].sort();
    const allowed = resolved.some((name) => allowedName(allow, name, attempt.port));
    const host = resolved.length ? resolved.join(' | ') : attempt.ip;
    const protocol = attempt.proto === 'udp' && attempt.port === 443 ? 'udp (QUIC)' : attempt.proto;
    // With a proxy set in ro, nothing of ro's may leave except through it.
    note(`${host}|${attempt.port}|${attempt.proto}`, { host, ip: attempt.ip, port: attempt.port, protocol, witnesses: [`packets (${attempt.process})`], allowed, count: attempt.count, around: manualProxy });
  }
  for (const query of queries) {
    note(`${query.name}|dns`, { host: query.name, port: null, protocol: `dns ${query.type}`, witnesses: ['dns'], allowed: allowedName(allow, query.name, null), around: manualProxy });
  }
  const list = [...contacted.values()].sort((a, b) => a.host.localeCompare(b.host) || (a.port ?? 0) - (b.port ?? 0));
  const problems = list
    .filter((item) => item.around || !item.allowed)
    .map((item) => `${item.host}${item.port === null ? '' : `:${item.port}`} (${item.protocol}; seen by ${item.witnesses.join(', ')}) ${item.around ? 'went around the proxy set in ro' : 'is not on the allow-list'}`);
  const broken = [];
  const withMetadata = packets.filter((packet) => packet.proc);
  if (withMetadata.length === 0) broken.push('the packet log holds no packet with a process name, so it cannot say which program sent what');
  if (proxyEvents.length > 0) {
    if (proxyPid && !packets.some((packet) => packet.proc?.pid === proxyPid && packet.syn && !LOOPBACK.test(packet.dst.ip))) {
      broken.push('the packet log does not show the proxy\'s own outbound connections, so it saw only part of the traffic');
    }
    if (proxyPort && !packets.some((packet) => isApp(packet.proc, appNames) && packet.syn && packet.dst.port === proxyPort && LOOPBACK.test(packet.dst.ip))) {
      broken.push('the packet log does not show ro connecting to the proxy, so it cannot tell ro\'s sockets apart');
    }
  }
  return { ok: problems.length === 0 && broken.length === 0, problems, broken, contacted: list };
}

/** The short summary the job prints and the docs can quote. */
export function summary({ verdict, date, commit, runner, minutes, appStatus, manualProxy = false }) {
  const lines = [];
  lines.push('# ro at rest: outbound connections');
  lines.push('');
  lines.push(`- Date: ${date}`);
  lines.push(`- Commit: ${commit || 'unknown'}`);
  lines.push(`- Runner: ${runner || 'unknown'}`);
  lines.push(`- Run: a fresh profile, one blank window, ${manualProxy ? 'an HTTP proxy set in ro, ' : ''}${minutes} minutes at rest, then quit. ${appStatus}`);
  const pass = manualProxy ? 'pass: every connection went to the proxy set in ro, and every host is on the allow-list' : 'pass: every host ro contacted is on the allow-list';
  const fail = manualProxy ? 'FAIL: ro went around the proxy set in ro, or contacted a host that is not on the allow-list' : 'FAIL: ro contacted a host that is not on the allow-list';
  lines.push(`- Verdict: ${verdict.ok ? pass : verdict.problems.length ? fail : 'NOT VERIFIED: a witness could not vouch for this run'}`);
  lines.push('');
  if (verdict.contacted.length === 0) {
    lines.push('ro contacted no host.');
  } else {
    lines.push('| Host | Port | Protocol | Seen by | Times | On the list |');
    lines.push('| --- | --- | --- | --- | --- | --- |');
    for (const item of verdict.contacted) {
      lines.push(`| ${item.host} | ${item.port ?? ''} | ${item.protocol} | ${item.witnesses.join(', ')} | ${item.count} | ${item.allowed ? 'yes' : 'NO'} |`);
    }
  }
  for (const problem of verdict.problems) lines.push(`\n- Not allowed: ${problem}`);
  for (const reason of verdict.broken) lines.push(`\n- Witness problem: ${reason}`);
  lines.push('');
  return lines.join('\n');
}
