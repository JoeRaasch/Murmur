# Contributing to Murmur

Thanks for helping. Murmur is used mostly by people who aren't developers, so changes are judged on
whether they keep it simple, private and reliable for them.

## Build and run

Follow [Build from source](README.md#build-from-source) in the README: install Node 24, Rust (MSVC)
and the Visual C++ Redistributable, run `npm ci`, and stage the native DLLs once with
`scripts/stage-native.ps1`.

Debug builds share settings, history and keys with an installed Murmur. Before `npx tauri dev`, set
`MURMUR_PROFILE_DIR` to an empty folder so your own data stays untouched.

## Checks

All four must pass before a pull request is ready (CI runs the first three):

```sh
npx tsc --noEmit -p .
npm test
(cd src-tauri && cargo test --lib)
(cd src-tauri && cargo build)
```

## Rules

[AGENTS.md](AGENTS.md) is written for coding agents, but its rules apply to people too: nothing goes
to the cloud automatically, every network request is documented in `docs/PRIVACY.md` and Help →
Privacy, downloads are pinned to a publisher's SHA-256, new Tauri commands go in three places, and
Help topics change with the feature (then `npm run user-guide`). Read it before changing code.

**No personal data in commits.** No real transcripts, recordings, meeting titles, people's names,
calendar links, API keys or screenshots of someone's own data. Tests and examples use neutral labels
such as "Speaker One" or "Weekly sync".

If you add or update a dependency, run `node scripts/third-party-notices.mjs` to refresh
`THIRD_PARTY_NOTICES.md`.

## Issues

Use the issue forms (**Report a problem** or **Suggest a feature**, also linked from Murmur's Help
page). Report security problems privately, as described in [SECURITY.md](SECURITY.md).

## Cutting a release

1. Bump the version in all three places: `package.json`, `src-tauri/Cargo.toml` and
   `src-tauri/tauri.conf.json` (then `npm install --package-lock-only` and `cargo check` so the lock
   files follow). Move the `[Unreleased]` notes in `CHANGELOG.md` under the new version and
   date. Commit.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The **Release** workflow builds the installer and attaches it to a draft pre-release named
   "Murmur v0.2.0".
4. Edit the draft on GitHub: paste that version's `CHANGELOG.md` section into the notes, untick
   **pre-release** when it's ready, and publish.
