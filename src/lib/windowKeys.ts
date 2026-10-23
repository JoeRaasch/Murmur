import { invoke } from "./api";

/**
 * While Murmur's own window has focus, its webview keeps the keyboard to itself and the
 * global shortcut hook sees nothing. So the page reports key presses to the backend, which
 * runs them through the same shortcut handling (hotkey::window_key). Only key codes are sent.
 */

/** `KeyboardEvent.code` → Windows virtual-key code, side-specific for modifiers like the hook reports them. */
const NAMED: Record<string, number> = {
  ShiftLeft: 0xa0,
  ShiftRight: 0xa1,
  ControlLeft: 0xa2,
  ControlRight: 0xa3,
  AltLeft: 0xa4,
  AltRight: 0xa5,
  MetaLeft: 0x5b,
  MetaRight: 0x5c,
  OSLeft: 0x5b,
  OSRight: 0x5c,
  ContextMenu: 0x5d,
  Backspace: 0x08,
  Tab: 0x09,
  Enter: 0x0d,
  Pause: 0x13,
  CapsLock: 0x14,
  Escape: 0x1b,
  Space: 0x20,
  PageUp: 0x21,
  PageDown: 0x22,
  End: 0x23,
  Home: 0x24,
  ArrowLeft: 0x25,
  ArrowUp: 0x26,
  ArrowRight: 0x27,
  ArrowDown: 0x28,
  PrintScreen: 0x2c,
  Insert: 0x2d,
  Delete: 0x2e,
  NumpadMultiply: 0x6a,
  NumpadAdd: 0x6b,
  NumpadSubtract: 0x6d,
  NumpadDecimal: 0x6e,
  NumpadDivide: 0x6f,
  NumLock: 0x90,
  ScrollLock: 0x91,
  Semicolon: 0xba,
  Equal: 0xbb,
  Comma: 0xbc,
  Minus: 0xbd,
  Period: 0xbe,
  Slash: 0xbf,
  Backquote: 0xc0,
  BracketLeft: 0xdb,
  Backslash: 0xdc,
  BracketRight: 0xdd,
  Quote: 0xde,
  IntlBackslash: 0xe2,
};

export function virtualKey(code: string): number | null {
  if (code in NAMED) return NAMED[code];
  let m = /^Key([A-Z])$/.exec(code);
  if (m) return m[1].charCodeAt(0);
  m = /^Digit([0-9])$/.exec(code);
  if (m) return 0x30 + Number(m[1]);
  m = /^Numpad([0-9])$/.exec(code);
  if (m) return 0x60 + Number(m[1]);
  m = /^F([0-9]{1,2})$/.exec(code);
  if (m && Number(m[1]) >= 1 && Number(m[1]) <= 24) return 0x6f + Number(m[1]);
  return null;
}

/** Starts reporting this window's key presses. Returns a function that stops it. */
export function reportWindowKeys(): () => void {
  const held = new Set<number>();
  const send = (vk: number, down: boolean) => invoke("window_key", { vk, down }).catch(() => {});

  const onDown = (e: KeyboardEvent) => {
    const vk = virtualKey(e.code);
    if (vk === null) return;
    held.add(vk);
    send(vk, true);
  };
  const onUp = (e: KeyboardEvent) => {
    const vk = virtualKey(e.code);
    if (vk === null) return;
    held.delete(vk);
    send(vk, false);
  };
  // Keys still down when the window loses focus will be released elsewhere,
  // where the hook sees it; let go of them here so none stays "held".
  const onBlur = () => {
    held.forEach((vk) => send(vk, false));
    held.clear();
  };

  window.addEventListener("keydown", onDown, true);
  window.addEventListener("keyup", onUp, true);
  window.addEventListener("blur", onBlur);
  return () => {
    window.removeEventListener("keydown", onDown, true);
    window.removeEventListener("keyup", onUp, true);
    window.removeEventListener("blur", onBlur);
  };
}
