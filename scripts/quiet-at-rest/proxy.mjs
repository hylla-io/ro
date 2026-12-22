// A local forward proxy that records each connection it relays: the host and
// port of a CONNECT tunnel or of a plain-HTTP request, and nothing else (no
// path, no header, no body). It relays every connection, so the app behaves as
// it would without it; it listens on 127.0.0.1 only.

import http from 'node:http';
import net from 'node:net';

/** Splits "host:port" or "[v6]:port"; null when malformed. */
export function splitAuthority(authority) {
  const match = /^(?:\[([0-9a-fA-F:.]+)\]|([^\s:/\[\]]+)):(\d{1,5})$/.exec(authority ?? '');
  if (!match) return null;
  const port = Number(match[3]);
  if (port < 1 || port > 65535) return null;
  return { host: (match[1] ?? match[2]).toLowerCase(), port };
}

/**
 * Starts the proxy. `record(event)` gets {time, kind, host, port} for each
 * connection before it is relayed. Resolves {port, close}.
 */
export function startRecordingProxy(record, { connect = net.connect } = {}) {
  const server = http.createServer((request, response) => {
    let target;
    try {
      target = new URL(request.url);
    } catch {
      response.writeHead(400).end();
      return;
    }
    if (target.protocol !== 'http:') {
      response.writeHead(400).end();
      return;
    }
    const port = Number(target.port || 80);
    record({ time: new Date().toISOString(), kind: 'http', host: target.hostname.toLowerCase().replace(/^\[|\]$/g, ''), port });
    const upstream = http.request(
      { host: target.hostname.replace(/^\[|\]$/g, ''), port, method: request.method, path: target.pathname + target.search, headers: request.headers, createConnection: (options) => connect(options.port, options.host) },
      (reply) => {
        response.writeHead(reply.statusCode ?? 502, reply.headers);
        reply.pipe(response);
      },
    );
    upstream.on('error', () => {
      if (!response.headersSent) response.writeHead(502);
      response.end();
    });
    request.pipe(upstream);
  });
  const open = new Set();
  const track = (socket) => {
    open.add(socket);
    socket.on('close', () => open.delete(socket));
  };
  server.on('connection', track);
  server.on('connect', (request, client, head) => {
    const target = splitAuthority(request.url);
    if (!target) {
      client.end('HTTP/1.1 400 Bad Request\r\n\r\n');
      return;
    }
    record({ time: new Date().toISOString(), kind: 'connect', host: target.host, port: target.port });
    const upstream = connect(target.port, target.host);
    track(upstream);
    upstream.once('connect', () => {
      client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      if (head?.length) upstream.write(head);
      upstream.pipe(client);
      client.pipe(upstream);
    });
    const close = () => {
      upstream.destroy();
      client.destroy();
    };
    upstream.on('error', () => {
      if (client.writable) client.end('HTTP/1.1 502 Bad Gateway\r\n\r\n');
      close();
    });
    client.on('error', close);
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      resolve({
        port: server.address().port,
        close: () => new Promise((done) => {
          for (const socket of open) socket.destroy();
          server.close(() => done());
        }),
      });
    });
  });
}
