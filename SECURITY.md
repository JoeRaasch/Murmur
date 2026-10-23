# Security

Murmur hooks the keyboard, reads text back from other apps for a minute after a paste, records
the microphone and computer audio in meetings, and downloads and runs speech and language
engines. Problems in any of these matter, so please report them privately.

## Reporting a problem

Use this repository's **Security** tab → **Report a vulnerability**. Only the maintainer sees the
report. Please don't open a public issue for a security problem.

Include what you found, how to repeat it, and the Murmur version (shown at the bottom of the Help page). Leave out real
transcripts, keys and personal data.

## What's in place

- Nothing goes to the cloud unless the user switches a feature to a cloud model or approves one
  request. API keys and the calendar link are encrypted with Windows DPAPI.
- Keystrokes are never stored or logged. Text is never read back from password fields,
  terminals or password managers.
- Every downloaded engine and model is checked against a pinned SHA-256 before it's used.
  Engines run only from a private, permission-protected folder.
- The local speech and language servers listen on 127.0.0.1 only, with a new random secret each
  launch.
- Release builds ignore synthesized key presses and remote-debugging switches.

Details: `docs/PRIVACY.md` and the "Rules that keep Murmur safe" in `AGENTS.md`.
