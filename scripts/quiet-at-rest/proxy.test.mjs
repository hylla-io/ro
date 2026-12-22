import assert from 'node:assert/strict';
import http from 'node:http';
import net from 'node:net';
import { test } from 'node:test';
import { splitAuthority, startRecordingProxy } from './proxy.mjs';

// Every upstream connection goes to a server on 127.0.0.1, whatever host the
// client asked for: the test reaches no network.
async function localServer(handler) {
  const server = handler;
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { port: server.address().port, close: () => new Promise((resolve) => server.close(resolve)) };
}

test('authorities split into host and port', () => {
  assert.deepEqual(splitAuthority('EasyList.to:443'), { host: 'easylist.to', port: 443 });
  assert.deepEqual(splitAuthority('[2001:db8::1]:8443'), { host: '2001:db8::1', port: 8443 });
  for (const bad of ['easylist.to', 'easylist.to:0', 'easylist.to:70000', 'a b:1', '', undefined]) {
    assert.equal(splitAuthority(bad), null, String(bad));
  }
});

test('a CONNECT tunnel is recorded by host and port, then relayed', async () => {
  const echo = await localServer(net.createServer((socket) => socket.pipe(socket)));
  const events = [];
  const proxy = await startRecordingProxy((event) => events.push(event), { connect: () => net.connect(echo.port, '127.0.0.1') });
  const reply = await new Promise((resolve, reject) => {
    const socket = net.connect(proxy.port, '127.0.0.1', () => socket.write('CONNECT lists.example.test:443 HTTP/1.1\r\nHost: lists.example.test:443\r\n\r\n'));
    let text = '';
    socket.on('data', (data) => {
      text += data.toString();
      if (text.includes('\r\n\r\n') && !text.includes('ping')) socket.write('ping');
      if (text.endsWith('ping')) {
        socket.end();
        resolve(text);
      }
    });
    socket.on('error', reject);
  });
  assert.match(reply, /^HTTP\/1\.1 200 Connection Established/);
  assert.deepEqual(events.map(({ kind, host, port }) => ({ kind, host, port })), [{ kind: 'connect', host: 'lists.example.test', port: 443 }]);
  await proxy.close();
  await echo.close();
});

test('a plain HTTP request is recorded without its path', async () => {
  const site = await localServer(http.createServer((request, response) => response.end(`seen ${request.url}`)));
  const events = [];
  const proxy = await startRecordingProxy((event) => events.push(event), { connect: () => net.connect(site.port, '127.0.0.1') });
  const body = await new Promise((resolve, reject) => {
    http
      .get({ host: '127.0.0.1', port: proxy.port, path: 'http://plain.example.test:8080/secret/path?q=1', headers: { host: 'plain.example.test:8080' } }, (response) => {
        let text = '';
        response.on('data', (data) => (text += data));
        response.on('end', () => resolve(text));
      })
      .on('error', reject);
  });
  assert.equal(body, 'seen /secret/path?q=1');
  assert.deepEqual(events.map(({ kind, host, port }) => ({ kind, host, port })), [{ kind: 'http', host: 'plain.example.test', port: 8080 }]);
  assert.ok(!JSON.stringify(events).includes('secret'));
  await proxy.close();
  await site.close();
});
