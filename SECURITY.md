# Security policy

## Supported versions

Security fixes go into the [latest release](https://github.com/waelabdrabbo/DustBunny/releases/latest). Older versions are not patched, so update before reporting.

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use [private vulnerability reporting](https://github.com/waelabdrabbo/DustBunny/security/advisories/new) on GitHub, and include:

- the DustBunny version, operating system, and architecture
- the steps to reproduce the problem, or a proof of concept
- what an attacker could do with it

Remove personal file names, paths, and credentials from logs and screenshots.

## What to report

Examples of security problems in DustBunny:

- deleting, moving, or changing files outside the reviewed plan, or bypassing the protected-path checks
- running commands or gaining elevated privileges without the user's approval
- installing an update that fails signature verification
- exposing SSH credentials, or sending local data anywhere the user did not choose
- crafted file names, scans, or remote servers that lead to code execution

Report ordinary bugs in [issues](https://github.com/waelabdrabbo/DustBunny/issues). Report a vulnerability in a third-party dependency to that project, unless the way DustBunny uses it causes the problem.
