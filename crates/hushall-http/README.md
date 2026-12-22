# hushall-http

The devices of one household (see the `hushall` crate) over plain HTTP/1.1.
In prose the name is hushåll; the crate id is plain ASCII.

## What it is

- `HttpTransport`: hushåll's `Transport`. Each call opens one connection, sends one signed `POST` and reads one answer.
  It checks the answer's signature before it believes it.
  - `Unreachable`: no address, or no address took the request. The other device did not act.
  - `TimedOut`: the request went out and no whole answer came. The other device may have acted.
  - `Refused`: the other device said no, or something answered that the other device did not sign.
- `Listener`: the other end. It reads nothing past the head until the sender names a device it shares a secret with.
  It hands the device, the path and the body to the application's `Handler` only after the signature checks out, the time is inside the window, and the request was not seen before.
  The answer, or the refusal, travels signed.
- `PeerRule`: tailnet addresses only, or also this computer's loopback addresses for tests.
  A peer the rule does not allow is closed before a byte is read.
- `Limits`: every body, every wait and the number of connections is bounded.
- A device whose clock is off: when a request is signed right but stamped too far from the listener's clock, the listener answers with its own time, signed.
  The transport learns the difference for that device and sends once more.
  So a computer with its clock ten minutes off is still heard, and a captured request still cannot run twice.

Signing comes from `hushall-auth`, with the application's `Scheme`: its header names are part of its wire format.
Plain blocking sockets and one thread per connection, as in the rest of the household code. No async runtime.
The listener builds and runs on every target.

## What it must not know

Any application: no documents, storage, platform or VPN client.
It depends on `hushall`, `hushall-auth`, `serde_json` and `zeroize`, each pinned exactly.
The workspace check `cargo xtask check-hushall-boundary` holds that list.

## How to test it alone

```sh
cargo test --manifest-path crates/hushall-http/Cargo.toml
```

Every test runs a real listener and a real transport on loopback: a signed call answered; unsigned, unknown, forged, replayed and wrongly stamped requests refused before the application sees them; a clock ten minutes off heard after one clock answer; a refusal signed; an answer it did not sign not believed; a closed port, a silent peer and a peer off the rule; bounds; two members keeping one household.

## Licence

MPL-2.0, as the repository.
