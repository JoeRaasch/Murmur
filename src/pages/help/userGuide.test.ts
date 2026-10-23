// docs/USER_GUIDE.md is the in-app Help and Privacy as one Markdown file, for people and their
// coding agents. It's generated; this fails when the Help changed and the guide wasn't rebuilt.
// Fix: `npm run user-guide`.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { test } from "node:test";

test("docs/USER_GUIDE.md matches the in-app Help", () => {
  const script = fileURLToPath(new URL("../../../scripts/user-guide.mjs", import.meta.url));
  const run = spawnSync(process.execPath, [script, "--check"], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr || run.stdout);
});
