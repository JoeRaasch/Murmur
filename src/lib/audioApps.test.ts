// Run with `npm test` (Node's own test runner; Node 24 runs TypeScript directly).
import assert from "node:assert/strict";
import { test } from "node:test";
import { isBrowserKey, listenToKey } from "./audioApps.ts";

const brave = { key: "brave", name: "Brave Browser" };
const teams = { key: "ms-teams", name: "Microsoft Teams" };

test("remembered app is preselected only while it is playing sound", () => {
  assert.equal(listenToKey(undefined, "brave", [teams, brave]), "brave");
  assert.equal(listenToKey(undefined, "brave", [teams]), "");
  assert.equal(listenToKey(undefined, "", [teams, brave]), "");
});

test("a pick this visit wins, even for an app that stopped playing", () => {
  assert.equal(listenToKey(teams, "brave", [brave]), "ms-teams");
  assert.equal(listenToKey(null, "brave", [brave]), "");
});

test("browsers are recognised by key", () => {
  for (const k of ["brave", "chrome", "msedge", "firefox", "opera", "vivaldi", "arc", "Brave"]) assert.ok(isBrowserKey(k), k);
  for (const k of ["ms-teams", "zoom", "spotify", ""]) assert.ok(!isBrowserKey(k), k);
});
