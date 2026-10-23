// Drives a WebView2 page over the DevTools protocol, for development only.
// It only works with a dev build started with the debugging port turned on:
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223
// A normal Murmur install opens no such port, so this can't reach it.
// Usage:
//   node cdp.mjs <port> <titleOrUrlSubstring> shot <out.png>
//   node cdp.mjs <port> <titleOrUrlSubstring> eval "<js expression>"
const [port, match, cmd, arg] = process.argv.slice(2);
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const pages = targets.filter((t) => t.type === "page");
const target = match.startsWith("url=")
  ? pages.find((t) => t.url === match.slice(4))
  : (pages.find((t) => t.title === match) ?? pages.find((t) => t.title.includes(match) || t.url.includes(match)));
if (!target) {
  console.error("no target; have:", targets.map((t) => `${t.title} ${t.url}`).join(" | "));
  process.exit(1);
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
};
await new Promise((r) => (ws.onopen = r));
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const n = ++id;
    pending.set(n, resolve);
    ws.send(JSON.stringify({ id: n, method, params }));
  });

if (cmd === "shot") {
  const res = await send("Page.captureScreenshot", { format: "png" });
  const { writeFileSync } = await import("node:fs");
  writeFileSync(arg, Buffer.from(res.result.data, "base64"));
  console.log("saved", arg);
} else if (cmd === "eval") {
  const res = await send("Runtime.evaluate", { expression: arg, awaitPromise: true, returnByValue: true });
  console.log(JSON.stringify(res.result?.result?.value ?? res.result));
}
ws.close();
