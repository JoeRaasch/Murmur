import type { Hotkey } from "./api";

const NAMES: Record<number, string> = {
  0x08: "Backspace",
  0x09: "Tab",
  0x0d: "Enter",
  0x10: "Shift",
  0x11: "Ctrl",
  0x12: "Alt",
  0x13: "Pause",
  0x14: "Caps Lock",
  0x1b: "Esc",
  0x20: "Space",
  0x21: "Page Up",
  0x22: "Page Down",
  0x23: "End",
  0x24: "Home",
  0x25: "Left",
  0x26: "Up",
  0x27: "Right",
  0x28: "Down",
  0x2c: "Print Screen",
  0x2d: "Insert",
  0x2e: "Delete",
  0x5b: "Win",
  0x5c: "Right Win",
  0x5d: "Menu",
  0x60: "Num 0",
  0x61: "Num 1",
  0x62: "Num 2",
  0x63: "Num 3",
  0x64: "Num 4",
  0x65: "Num 5",
  0x66: "Num 6",
  0x67: "Num 7",
  0x68: "Num 8",
  0x69: "Num 9",
  0x6a: "Num *",
  0x6b: "Num +",
  0x6d: "Num -",
  0x6e: "Num .",
  0x6f: "Num /",
  0x90: "Num Lock",
  0x91: "Scroll Lock",
  0xa0: "Left Shift",
  0xa1: "Right Shift",
  0xa2: "Left Ctrl",
  0xa3: "Right Ctrl",
  0xa4: "Left Alt",
  0xa5: "Right Alt",
  0xad: "Mute",
  0xae: "Volume Down",
  0xaf: "Volume Up",
  0xb0: "Next Track",
  0xb1: "Previous Track",
  0xb3: "Play/Pause",
  0xba: ";",
  0xbb: "=",
  0xbc: ",",
  0xbd: "-",
  0xbe: ".",
  0xbf: "/",
  0xc0: "`",
  0xdb: "[",
  0xdc: "\\",
  0xdd: "]",
  0xde: "'",
};

/** Modifiers come first, in the order Windows writes them: Ctrl, Win, Alt, Shift. */
const MODIFIER_ORDER = [0x11, 0xa2, 0xa3, 0x5b, 0x5c, 0x12, 0xa4, 0xa5, 0x10, 0xa0, 0xa1];

export function keyLabel(vk: number) {
  if (NAMES[vk]) return NAMES[vk];
  if ((vk >= 0x30 && vk <= 0x39) || (vk >= 0x41 && vk <= 0x5a)) return String.fromCharCode(vk);
  if (vk >= 0x70 && vk <= 0x87) return `F${vk - 0x6f}`;
  return `Key 0x${vk.toString(16).toUpperCase().padStart(2, "0")}`;
}

/** Keycap labels for a shortcut, modifiers first: [0x5B, 0x11] → ["Ctrl", "Win"]. */
export function hotkeyLabels(keys: Hotkey): string[] {
  const rank = (vk: number) => {
    const i = MODIFIER_ORDER.indexOf(vk);
    return i === -1 ? MODIFIER_ORDER.length : i;
  };
  return [...keys].sort((a, b) => rank(a) - rank(b)).map(keyLabel);
}

/** "Ctrl + Win" */
export function hotkeyText(keys: Hotkey) {
  return hotkeyLabels(keys).join(" + ");
}

export const DEFAULT_HOTKEY: Hotkey = [0x11, 0x5b];

export const HOTKEY_PRESETS: { label: string; keys: Hotkey }[] = [
  { label: "Ctrl + Win", keys: DEFAULT_HOTKEY },
  { label: "Right Alt", keys: [0xa5] },
  { label: "Right Ctrl", keys: [0xa3] },
];

export function sameHotkey(a: Hotkey, b: Hotkey) {
  const sorted = (keys: Hotkey) => [...keys].sort((x, y) => x - y);
  const bs = sorted(b);
  return a.length === b.length && sorted(a).every((k, i) => k === bs[i]);
}

/**
 * A single key that normally types something (a letter, digit, Space, punctuation…).
 * Murmur swallows it while running, so it can't be typed any more.
 */
export function typesCharacter(keys: Hotkey) {
  if (keys.length !== 1) return false;
  const vk = keys[0];
  return (
    vk === 0x20 ||
    vk === 0x09 ||
    vk === 0x0d ||
    vk === 0x08 ||
    (vk >= 0x30 && vk <= 0x39) ||
    (vk >= 0x41 && vk <= 0x5a) ||
    (vk >= 0x60 && vk <= 0x6f) ||
    (vk >= 0xba && vk <= 0xc0) ||
    (vk >= 0xdb && vk <= 0xde)
  );
}

/** Ctrl + Win + Alt: the dictation shortcut plus Alt. */
export const DEFAULT_COMMAND: Hotkey = [0x11, 0x5b, 0x12];

export const COMMAND_PRESETS: { label: string; keys: Hotkey }[] = [
  { label: "Ctrl + Win + Alt", keys: DEFAULT_COMMAND },
  { label: "Ctrl + Alt + Space", keys: [0x11, 0x12, 0x20] },
];

/** Either side of a modifier as the same key, without repeats. */
function genericKeys(keys: Hotkey) {
  const generic = keys.map((k) =>
    k === 0xa0 || k === 0xa1 ? 0x10 : k === 0xa2 || k === 0xa3 ? 0x11 : k === 0xa4 || k === 0xa5 ? 0x12 : k === 0x5c ? 0x5b : k,
  );
  return [...new Set(generic)];
}

/**
 * Why the Command Mode shortcut can't be used, or null if it can (mirrors `hotkey::command_clash`).
 * It may contain the whole dictation shortcut, but not be the same as it or part of it, nor overlap paste-last.
 */
export function commandClash(command: Hotkey, dictation: Hotkey, pasteLast: Hotkey): string | null {
  const c = genericKeys(command);
  if (!c.length) return null;
  const d = genericKeys(dictation.length ? dictation : DEFAULT_HOTKEY);
  const within = (a: number[], b: number[]) => a.every((k) => b.includes(k));
  if (within(c, d)) return "That's part of your dictation shortcut, so Command Mode is off until you pick another.";
  const p = genericKeys(pasteLast);
  if (p.length && (within(c, p) || within(p, c)))
    return "That overlaps your paste-last shortcut, so Command Mode is off until you pick another.";
  return null;
}

/** Alt + Shift + Z. */
export const DEFAULT_PASTE_LAST: Hotkey = [0x10, 0x12, 0x5a];

export const PASTE_LAST_PRESETS: { label: string; keys: Hotkey }[] = [
  { label: "Alt + Shift + Z", keys: DEFAULT_PASTE_LAST },
  { label: "Ctrl + Alt + V", keys: [0x11, 0x12, 0x56] },
];
