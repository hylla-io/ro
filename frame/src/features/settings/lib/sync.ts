import type { SyncRemoved, SyncTailscale } from "$shared/ipc/bindings";
import { formatLocale } from "$shared/lib/format-locale";

/*
 * Settings › Your devices, in words. The devices, the requests and adding a
 * device are in the message catalogs (messages/*.json, keys sync_*), read by
 * the components: this module ships with the browser's startup code, so a
 * message read here would add a request at launch. The rows below are
 * English only for now and move there when they are translated.
 */
export const syncCopy = {
  macNote: "Sync runs over Tailscale, between your own devices. Nothing goes through a cloud.",
  tailscale: "Tailscale",
  checking: "Checking Tailscale…",
  tailscaleState: {
    connected: (name: string) => `Connected as ${name}`,
    signed_out: "Tailscale is not signed in. Open Tailscale and sign in, then check again.",
    off: "Tailscale is not connected. Open Tailscale and turn it on, then check again.",
    missing:
      "Tailscale is not installed. Get it from the Mac App Store or tailscale.com, sign in, then check again.",
  } satisfies Record<SyncTailscale, unknown>,
  checkAgain: "Check again",
  syncTitle: "Sync history",
  // The switch stops the listener and every exchange (ro-sync's server and
  // the household), so off means nothing syncs. Computers that joined each
  // other share the list of devices; one uses the other's rooms only when
  // its person chose that on it (Rooms on this computer).
  syncHelp:
    "While ro is open, the phones and tablets linked here sync history, rooms, Essentials and tabs with this computer. Your computers share the list of devices, and rooms only where you choose it. Off: nothing syncs, and devices stay linked.",
  carefulTitle: "Keep what other devices remove",
  carefulHelp:
    "Off: removing an Essential, a kept tab or a room on any device removes it on all of them, and any device can bring it back for 30 days from Recently removed. On: what another device removes stays here as an open tab, and a room goes only when it is empty. Every device uses this setting.",
  removedGroup: "Recently removed by sync",
  removedNote:
    "Essentials, kept tabs and rooms a delete removed on all your devices, made on this Mac or a linked device. Each stays here for 30 days. Restore puts it back on every device.",
  removedEmpty: "Nothing was removed in the last 30 days.",
  removedRow: (entry: SyncRemoved, when: string) =>
    entry.kind === "space"
      ? `Room with ${entry.pages === 1 ? "1 page" : `${entry.pages} pages`}, removed on ${entry.by} ${when}`
      : entry.space_name
        ? `From ${entry.space_name}, removed on ${entry.by} ${when}`
        : `Removed on ${entry.by} ${when}`,
  restore: "Restore",
  restoreLabel: (name: string) => `Restore ${name}`,
  restored: (name: string) => `Restored ${name}`,
  restoreFailed: "It was not restored. It may be back already, or its 30 days are over.",
} as const;

const MAX_NAME_CHARS = 64;

/** A C0 or C1 control character, which a device name may not hold. */
function isControl(char: string) {
  const code = char.codePointAt(0) ?? 0;
  return code < 0x20 || (code >= 0x7f && code <= 0x9f);
}

/** Why a device name cannot be used ("invalid": empty, too long or a
 *  control character; "taken": another device has it), or null when it can.
 *  Rust has the last word; this only saves a round trip while typing. */
export function nameProblem(name: string, taken: readonly string[]): "invalid" | "taken" | null {
  const chars = [...name.trim()];
  if (!chars.length || chars.length > MAX_NAME_CHARS || chars.some(isControl)) return "invalid";
  const lower = name.trim().toLowerCase();
  if (taken.some((other) => other.trim().toLowerCase() === lower)) return "taken";
  return null;
}

/** A device's kind ("iphone") as the person reads it. A product name, so
 *  the same in every language; a kind this build does not know shows as
 *  sent. */
export function kindLabel(kind: string): string {
  const labels: Record<string, string> = {
    mac: "Mac",
    windows: "Windows",
    linux: "Linux",
    iphone: "iPhone",
    ipad: "iPad",
  };
  return labels[kind] ?? kind;
}

/** Kinds that are computers: they join with a link, not a camera. */
const COMPUTERS = new Set(["mac", "windows", "linux"]);

/** Whether a kind ("mac") or a model ("Mac") is a computer. */
export function isComputer(kind: string | null | undefined): boolean {
  return !!kind && COMPUTERS.has(kind.toLowerCase());
}

/** A device heard from this recently reads as awake. */
export const AWAKE_SECONDS = 180;

/** `base`, or `base 2`, `base 3`… when a device already has it. */
export function freeName(base: string, taken: readonly string[]): string {
  for (let n = 1; ; n += 1) {
    const name = n === 1 ? base : `${base} ${n}`;
    if (!nameProblem(name, taken)) return name;
  }
}

/** How long ago `then` was, in Unix seconds, in the interface language. */
export function agoIn(then: number, now: number, locale: string = formatLocale()): string {
  const seconds = Math.max(0, now - then);
  const words = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  if (seconds < 3600) return words.format(-Math.max(1, Math.floor(seconds / 60)), "minute");
  if (seconds < 86_400) return words.format(-Math.floor(seconds / 3600), "hour");
  return words.format(-Math.floor(seconds / 86_400), "day");
}

/** Seconds as m:ss, never below zero. */
export function countdown(seconds: number): string {
  const left = Math.max(0, Math.ceil(seconds));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

/** How long ago `then` was, in Unix seconds, as short words. */
export function ago(then: number, now: number): string {
  const seconds = Math.max(0, now - then);
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)} h ago`;
  const days = Math.floor(seconds / 86_400);
  return days === 1 ? "yesterday" : `${days} days ago`;
}
