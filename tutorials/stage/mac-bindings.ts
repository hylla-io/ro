/**
 * The Mac's native side for the tutorial stage: everything the frame's bindings export, with commands and events
 * answered here instead of by the Rust core. Settings › Your devices works as it does on a Mac with Tailscale connected, under
 * made-up names; a phone that asks to link (over the stage's bus) shows up to approve. The main window's rooms,
 * Settings › Privacy & security, the report sheet and a page without https answer from mac-world.ts. A command no tutorial needs
 * answers nothing (null), as the frame's look benches do, and is noted in window.__tutUnknown for the suite to see.
 * The world (tutorials/world.ts) swaps this module in for every import of the real one.
 */
export * from "../../frame/src/shared/ipc/bindings.ts";
import type { AgentComputer, commands as RealCommands, events as RealEvents, SyncDevice, SyncLinkCode, SyncLinkRequest, SyncLinkState, SyncStatus } from "../../frame/src/shared/ipc/bindings.ts";
import { CODE, LINK, listen, NAMES, send } from "./bus.ts";
import * as world from "./mac-world.ts";
import { given } from "./mac-world.ts";

const now = () => Math.floor(Date.now() / 1000);

let enabled = true;
let devices: SyncDevice[] = world.isLinked() ? [{ id: "dev-iphone", name: given(NAMES.phone), kind: "iphone", last_seen: Math.floor(Date.now() / 1000) - 60, local_only: false }] : [];
let requests: SyncLinkRequest[] = [];
let link: { readonly id: string; readonly name: string; state: SyncLinkState["state"] } | null = null;

const status = (): SyncStatus => ({
  available: true,
  computer: { name: NAMES.mac, chosen: true, kind: "mac" },
  enabled,
  tailscale: "connected",
  mac_name: NAMES.macHost,
  devices: devices.map((d) => ({ ...d })),
  requests: requests.map((r) => ({ ...r })),
  suggested_name: "iPhone",
  full: false,
  careful_deletes: false,
  // A Mac takes devices; with a device linked and no other computer, it keeps the rooms, as the core says
  // (desktop/src/sync_household.rs, view_of).
  hosts: true,
  // The keeper is the stage's Mac itself, so this computer gave its name: no claim (sync_household.rs, view_of).
  keeper: devices.length > 0 ? given(NAMES.mac) : null,
  no_first: false, first_answer: "settled",
  own_rooms: false,
  others: [],
  // A Mac that joined no other computer is the group's first: it adds and removes devices (sync_household.rs, view_of).
  first: true,
  first_name: null,
  leaving: false,
  group_full: false,
  gone: [],
  clock_off_minutes: null,
});

/** A picture that looks like a QR code and is not one: finder squares and made-up modules. It opens nothing. */
export function lookAlikeCode(size = 25): string {
  const parts: string[] = [];
  const finder = (x: number, y: number) => parts.push("M" + x + " " + y + "h7v7h-7z M" + (x + 1) + " " + (y + 1) + "v5h5v-5z M" + (x + 2) + " " + (y + 2) + "h3v3h-3z");
  finder(0, 0);
  finder(size - 7, 0);
  finder(0, size - 7);
  let seed = 20261222;
  const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
  for (let y = 0; y < size; y++)
    for (let x = 0; x < size; x++) {
      const inFinder = (x < 8 && y < 8) || (x >= size - 8 && y < 8) || (x < 8 && y >= size - 8);
      if (!inFinder && next() < 0.48) parts.push("M" + x + " " + y + "h1v1h-1z");
    }
  return parts.join(" ");
}

const oneComputer = (): AgentComputer => ({ id: "my-mac", name: given(NAMES.mac), kind: "mac", state: "this_computer", allowed: false });

const request = (name: string): SyncLinkRequest => ({ id: "dev-iphone", name, code: CODE, model: "iPhone", contested: false, expires_at: now() + 600 });

listen((message) => {
  if (message.kind === "phone-asks" && link !== null && link.state === "waiting") {
    link.state = "asking";
    requests = [request(link.name)];
  }
  if (message.kind === "phone-synced") devices = devices.map((d) => ({ ...d, last_seen: now() }));
});

const unknown: string[] = [];
(window as unknown as { __tutUnknown: string[] }).__tutUnknown = unknown;

const known: Partial<Record<keyof typeof RealCommands, (...args: never[]) => Promise<unknown>>> = {
  syncStatus: async () => status(),
  syncSetEnabled: async (on: boolean) => {
    enabled = on;
    return status();
  },
  syncSetCarefulDeletes: async () => status(),
  syncRemoved: async () => [],
  syncLinkStart: async (name: string) => {
    link = { id: "dev-iphone", name, state: "waiting" };
    const code: SyncLinkCode = { device_id: link.id, name, link: LINK, qr_size: 25, qr_path: lookAlikeCode(25), expires_at: now() + 600 };
    return { kind: "code", code };
  },
  syncLinkState: async (): Promise<SyncLinkState> => {
    if (link === null) return { state: "gone" };
    if (link.state === "asking") return { state: "asking", request: request(link.name) };
    return { state: link.state } as SyncLinkState;
  },
  syncLinkApprove: async (id: string) => {
    if (link === null || link.id !== id || link.state !== "asking") return "gone";
    link.state = "linked";
    devices = [...devices, { id, name: given(link.name), kind: "iphone", last_seen: null, local_only: false }];
    requests = [];
    send({ kind: "mac-approved" });
    return "approved";
  },
  syncLinkCancel: async (id: string) => {
    if (link === null || link.id !== id || link.state === "linked") return false;
    link = null;
    requests = [];
    return true;
  },
  chromeModal: async () => undefined,
  // One computer, as the stage's Mac is: agent work by room shows nothing, in the room editor or in Settings
  // (desktop/src/sync_agent_work.rs).
  agentWorkStatus: async () => ({ computers: [oneComputer()], failed: false, full: false }),
  roomAgentWork: async () => ({ computers: [oneComputer()], runner: null, fallback: { kind: "usual" }, now: { kind: "here" }, suggestion: null, failed: false, full: false, key_set: null, keys_ended: null, keys_suggestion: null, key_sets: [], rooms_full: null }),
  // The stage's Mac keeps its own rooms and joined no computer: Rooms on this computer shows nothing
  // (desktop/src/sync_rooms.rs).
  syncRooms: async () => ({ offered: false, keeper: null, on: false, pending: 0, reach: null, last_ok: null, own: [], claimed: false, claimed_by: null, pages_only_here: 0, phones: 0 }),
  // Key sets show only with more than one computer (desktop/src/sync_key_sets.rs).
  keySetsStatus: async () => ({ shows: false, alone: true, can_keep: true, sets: [], removed_here: [], fault: null }),
  // The main window: rooms, settings, linked devices, the report sheet, a page without https (mac-world.ts).
  tabsBootstrap: world.tabsBootstrap,
  spacesUpdate: world.spacesUpdate,
  spacesAnswer: world.spacesAnswer,
  spacesSetProtection: world.spacesSetProtection,
  spacesReloadPages: async () => world.OK,
  spacesSwitch: world.spacesSwitch,
  settingGet: world.settingGet,
  settingSet: world.settingSet,
  searchShortcutDefaults: async () => [],
  syncDevices: world.syncDevices,
  blockerStatus: world.blockerStatus,
  sitePermissions: world.sitePermissions,
  browserCredentialCapability: world.browserCredentialCapability,
  addressesContactsMissing: async () => [],
  reportDevice: world.reportDevice,
  reportCrashNote: async () => null,
  browserOpenUrl: world.browserOpenUrl,
  tabsLeaveBlockedPage: world.tabsLeaveBlockedPage,
  tabsContinuePastBlock: world.tabsContinuePastBlock,
};

export const commands = new Proxy(known, {
  get(target, key) {
    if (typeof key !== "string" || key === "then") return undefined;
    const fake = (target as Record<string, unknown>)[key];
    if (fake !== undefined) return fake;
    if (!unknown.includes(key)) unknown.push(key);
    return async () => null;
  },
}) as unknown as typeof RealCommands;

/** Every native event: listening works and nothing ever arrives. */
const quiet = Object.assign(() => quiet, { listen: async () => () => undefined, once: async () => () => undefined, emit: async () => undefined });
export const events = new Proxy({}, { get: (_target, key) => (key === "then" ? undefined : quiet) }) as unknown as typeof RealEvents;
