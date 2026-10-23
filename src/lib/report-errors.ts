import { invoke } from "@tauri-apps/api/core";

const report = (message: string) => invoke("log_error", { message }).catch(() => {});

window.addEventListener("error", (e) => report(`${e.message} at ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => report(`Unhandled rejection: ${String(e.reason)}`));
