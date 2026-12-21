# Security Policy

## Reporting a vulnerability

Please report security issues **privately** through GitHub Security Advisories:

https://github.com/bun-browser/bun/security/advisories/new

Do not open a public issue for a security problem. Include:

- affected version and platform (Windows / Linux);
- steps to reproduce, a proof of concept if possible;
- what an attacker could achieve and who is affected.

We will acknowledge the report as soon as possible and aim to ship a fix within 30 days
before any public disclosure. Please test only on your own installations and do not run
denial-of-service or volumetric attacks against the website or its infrastructure.

## Scope

In scope:

- the Bun browser and its Windows / Linux builds: sandbox and process model, Shield and
  filter lists, extensions engine, Tor mode, DoH router, ephemeral mode, Transfer & Backup
  snapshots and the in-browser updater;
- the official website and its first-party visit counter:
  https://bun-browser.bun-browser.workers.dev

Out of scope:

- vulnerabilities in third-party websites you visit with Bun;
- issues that require an already compromised device or a malicious local administrator;
- missing hardening that has no demonstrable security impact.

## Supported versions

Only the latest released version of Bun receives security fixes. Check for updates in
**Settings → About → Updates**.

## Safe harbour

Good-faith research on your own copy of Bun and on the official website is welcome. We will
not pursue action for accidental impact caused while following this policy, provided you
stop and report as soon as you identify a problem.
