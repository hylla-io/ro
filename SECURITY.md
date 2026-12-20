# Security policy

ro renders hostile code by design. Please tell us about a problem privately
before anyone else hears of it.

## Reporting a vulnerability

Do not open a public issue.

Open a private security advisory on this repository:
**Security → Advisories → Report a vulnerability**
(https://github.com/hylla-io/ro/security/advisories/new).

Include:

- what the problem is and what it lets an attacker do;
- steps to reproduce it (a proof of concept helps);
- the version or commit, and your device and system version.

We will reply in the advisory and credit you in the release notes unless you
would rather stay anonymous. Please give us reasonable time to fix it before
you disclose it. We will not take legal action against good-faith research.

## Supported versions

Only the latest release gets security fixes.

## Local secrets and browser data

ro keeps provider API keys and connection secrets in the macOS or iOS
Keychain, not in plain settings files. ro has no password vault of its own;
system password autofill and passkeys stay with the system. On the Mac, ro
opens the system Passwords panel only when you ask: from the key in a
sign-in field, from its own "Fill from Passwords…" chip, or from Edit >
AutoFill Password. ro never sees the password, and cannot list or save
logins.

WebKit owns website cookies and site data. Folders ro owns use owner-only
permissions. ro adds no encryption layer of its own to WebKit data. History,
notes, downloads and connection settings are ordinary local data, not a
secret vault. Disk encryption and your user account protect them; nothing
here protects against malware already running as you.

The detailed model is in [docs/security-model.md](docs/security-model.md).
