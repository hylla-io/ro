# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- Tests: the household over HTTP uses signed records (hushall's `testkit`, a dev-only feature).

## 0.1.0

- First version: `HttpTransport` (hushåll's `Transport` over HTTP/1.1, signed with hushall-auth and an application's `Scheme`), `Listener` (proves the sender, then hands the body to the application), `PeerRule`, `Limits`, and the signed clock answer that lets a device whose clock is off still be heard.
