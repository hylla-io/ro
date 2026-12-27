/**
 * A group of devices on the Mac's native side, for the tutorial stage: who is the first computer, and the recovery code.
 * Each answer is the Rust core's (desktop/src/sync_first.rs over crates/ro-sync/src/household/first.rs, and
 * desktop/src/sync_settings.rs status_now). The page's address says which Mac this is: ?group=first is my-mac, the
 * first computer, with my-iphone and my-laptop linked and its code not saved yet; ?group=member is my-laptop in the same
 * group, with my-mac away, or awake with &awake. &studio on both: my-studio is in the group too. ?group=studio is my-studio
 * later on: it goes by my-laptop, and heard that my-mac says it is first too, since the old code was used there as well
 * (crates/ro-sync/src/household/branch.rs). my-laptop itself never says so: its person typed the code there, which
 * settles it (first.rs, settled). Without it the Mac is my-mac alone, or with my-iphone linked and its code saved long ago
 * (?linked). Made-up names and codes only. Runs in the browser.
 */
import type {
  AgentComputer,
  ShownName,
  SyncCode,
  SyncCodeCopy,
  SyncCodeNew,
  SyncCodeNext,
  SyncCodeRefusal,
  SyncDevice,
  SyncFirstCheck,
  SyncFirstDone,
  SyncFirstNext,
  SyncMovePlan,
  SyncRooms,
  SyncSplit,
  SyncSplitDone,
  SyncStatus,
} from "../../frame/src/shared/ipc/bindings.ts";
import { NAMES, NEW_RECOVERY_CODE, RECOVERY_CODE } from "./bus.ts";
import { given, isLinked } from "./mac-world.ts";

const query = new URLSearchParams(location.search);
const role = query.get("group");
const member = role === "member";
/** This Mac is my-studio, which goes by my-laptop. */
const isStudio = role === "studio";
/** my-studio is in the group too. */
const withStudio = query.has("studio");
/** my-mac is awake for my-laptop (?awake): it does work for it (mac-work.ts). Without it my-mac is away. */
const awake = query.has("awake");
/** my-mac, the first computer of a group, is the one that does work for the others. */
export const isFirstOfGroup = (): boolean => role === "first";

/** A name another device gave itself: shown as its claim, as on every computer that is not the first (household.rs, vouched). */
const claimed = (raw: string): ShownName => ({ raw, vouched: false });

const now = () => Math.floor(Date.now() / 1000);
const OPENED = now();
const PHONE = "o-iphone";
const STUDIO = "o-studio";
const TWO_DAYS = 2 * 24 * 60 * 60;

export const ME = member
  ? { name: NAMES.laptop, host: NAMES.laptopHost }
  : isStudio
    ? { name: NAMES.studio, host: NAMES.studioHost }
    : { name: NAMES.mac, host: NAMES.macHost };

/** The devices linked to this Mac as the stage opens. */
export const linkedAtFirst: SyncDevice[] = [
  ...(isLinked() || role === "first" ? [{ id: "dev-iphone", name: given(NAMES.phone), kind: "iphone", last_seen: now() - 60, local_only: false }] : []),
  ...(role === "first" ? [{ id: "dev-laptop", name: given(NAMES.laptop), kind: "mac", last_seen: now() - 60, local_only: false }] : []),
  ...(role === "first" && withStudio ? [{ id: "dev-studio", name: given(NAMES.studio), kind: "mac", last_seen: now() - 60, local_only: false }] : []),
];

/** This Mac is the first computer: my-mac from the start, my-laptop once it moved. */
let first = !member && !isStudio;
/** When my-laptop became the first computer. */
let movedAt: number | null = null;
/** The devices that stay in the group that my-laptop is first of, by id. */
let stays: readonly string[] = [];
/** The new code of this number: the first replaces RECOVERY_CODE. */
const newCode = (n: number) => NEW_RECOVERY_CODE.replaceAll("NEW1", `NEW${n}`);
/** The group's code of now, the ones before it, and whether this Mac still holds it. my-laptop made two by the time my-studio shows. */
let code = isStudio ? newCode(2) : RECOVERY_CODE;
const before: string[] = isStudio ? [RECOVERY_CODE, newCode(1)] : [];
let held = role === "first" || (role === null && !isLinked());
/** The code to come, while its person looks at it (sync_first.rs, Upcoming). Nothing is signed with it yet. */
let upcoming: { id: string; code: string } | null = null;

/** The code to come: the one its person saw already, else a new one, which differs from all before it. */
function toCome(): { kind: "code"; id: string; groups: string[] } {
  const n = before.length + 1;
  upcoming ??= { id: `next-${n}`, code: newCode(n) };
  return { kind: "code", id: upcoming.id, groups: upcoming.code.split(" ") };
}

/** Its person saved the code to come: it is the group's, and this Mac holds no copy (first.rs). */
function renew(to: string): void {
  before.push(code);
  code = to;
  held = false;
  upcoming = null;
}

/** The two computers that say they are first, until the code is typed: the one this Mac goes by, and the other. */
let split: SyncSplit | null = isStudio ? { followed: claimed(NAMES.laptop), other: claimed(NAMES.mac) } : null;

export async function syncSplitChoose(typed: string): Promise<SyncSplitDone> {
  const reason = refusalOf(typed);
  if (reason !== null) return { kind: "refused", reason };
  split = null;
  // The typed code is of the computer this one goes by: it stays (branch.rs, Kept).
  return { kind: "kept" };
}

/** What the group adds to this Mac's status, over the devices linked here. */
export function groupStatus(devices: readonly SyncDevice[]): Pick<SyncStatus, "keeper" | "others" | "first" | "first_name" | "gone" | "code_unsaved" | "may_be_first" | "out" | "split"> {
  const oldMac = { id: "o-mac", name: claimed(NAMES.mac), kind: "mac" };
  // Known through my-mac while that is the first computer. Once this Mac is, my-iphone's name is this Mac's own word
  // for it (first.rs, become_first), and it has not been heard from here until it connects.
  const phone = { id: PHONE, kind: "iphone", state: "through" as const, last_seen: null, first: false };
  // A computer names itself, so its name stays its claim.
  const studio = { id: STUDIO, name: claimed(NAMES.studio), kind: "mac", state: "through" as const, last_seen: null, first: false };
  if (isStudio) {
    const byLaptop = claimed(NAMES.laptop);
    return {
      keeper: byLaptop,
      others: [
        { id: "o-laptop", name: byLaptop, kind: "mac", state: "awake", last_seen: now() - 60, via: null, first: true },
        { ...phone, name: claimed(NAMES.phone), via: byLaptop },
      ],
      first: false,
      first_name: byLaptop,
      gone: [{ ...oldMac, left: false, at: OPENED - 60 * 60 }],
      code_unsaved: false,
      may_be_first: true,
      out: null,
      split,
    };
  }
  const others: SyncStatus["others"] = !member
    ? []
    : first
      ? [{ ...phone, name: given(NAMES.phone), via: null }, { ...studio, via: null }].filter((device) => stays.includes(device.id))
      : [
          { ...oldMac, state: "away", last_seen: now() - TWO_DAYS, via: null, first: true },
          { ...phone, name: claimed(NAMES.phone), via: claimed(NAMES.mac) },
          ...(withStudio ? [{ ...studio, via: claimed(NAMES.mac) }] : []),
        ];
  const alone = devices.length === 0 && others.length === 0;
  return {
    // The computer that keeps the rooms: a Mac with devices linked and no other computer first gives its own name.
    keeper: member ? (first ? given(NAMES.laptop) : claimed(NAMES.mac)) : devices.length > 0 ? given(NAMES.mac) : null,
    others,
    first,
    first_name: first ? null : claimed(NAMES.mac),
    gone: movedAt === null ? [] : [oldMac, ...plan().devices.filter((device) => !stays.includes(device.id))].map(({ id, name, kind }) => ({ id, name, kind, left: false, at: movedAt! })),
    code_unsaved: first && !alone && held,
    may_be_first: !first,
    out: null,
    split,
  };
}

const LETTERS = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const plain = (text: string) => text.toUpperCase().replace(/[\s\-\u2010-\u2015\u2212]/g, "").replace(/[IL]/g, "1").replace(/O/g, "0");

/**
 * Why a typed text is not the group's code, or null when it is. Read as crates/hushall-auth/src/code.rs reads it; its
 * last letters are a check, so any other text of the right length is a slip here.
 */
function refusalOf(typed: string): SyncCodeRefusal | null {
  const text = plain(typed);
  if ([...text].some((c) => !LETTERS.includes(c))) return "character";
  if (text.length !== 56) return "length";
  if (text === plain(code)) return null;
  return before.some((old) => plain(old) === text) ? "replaced" : "slip";
}

export const syncCodeShow = async (): Promise<SyncCode> => (first && held ? { kind: "code", groups: code.split(" ") } : { kind: "none" });

/** The Mac's own clipboard, cleared after two minutes (desktop/src/secret_clipboard.rs): nothing is copied here. */
export const syncCodeCopy = async (next: string | null): Promise<SyncCodeCopy> =>
  (next === null ? first && held : upcoming?.id === next) ? { kind: "copied", clears_in_secs: 120 } : { kind: "failed" };

export async function syncCodeSaved(): Promise<boolean> {
  held = false;
  return true;
}

function mayNotRenew(typed: string | null): SyncCodeRefusal | null {
  if (!first) return "not_first";
  return typed === null ? (held ? null : "wrong") : refusalOf(typed);
}

export async function syncCodeNext(typed: string | null): Promise<SyncCodeNext> {
  upcoming = null;
  const reason = mayNotRenew(typed);
  return reason === null ? toCome() : { kind: "refused", reason };
}

export async function syncCodeNew(typed: string | null, next: string): Promise<SyncCodeNew> {
  const reason = mayNotRenew(typed);
  if (reason !== null) return { kind: "refused", reason };
  if (upcoming?.id !== next) return { kind: "failed" };
  renew(upcoming.code);
  return { kind: "done" };
}

export async function syncNextForget(): Promise<void> {
  upcoming = null;
}

/** Known for longer than a week, so neither is new. */
const KNOWN = { known_since: now() - 60 * 24 * 60 * 60, new: false, same_name: false, local_only: false };
const plan = (): SyncMovePlan => ({
  // This Mac never synced with these itself: it knows them from the group's list.
  devices: [
    { id: PHONE, name: claimed(NAMES.phone), kind: "iphone", last_synced: null, ...KNOWN },
    ...(withStudio ? [{ id: STUDIO, name: claimed(NAMES.studio), kind: "mac", last_synced: null, ...KNOWN }] : []),
  ],
  old_first: { id: "o-mac", name: claimed(NAMES.mac), kind: "mac", last_synced: now() - TWO_DAYS, ...KNOWN },
  has_its_rooms: true,
});

function mayNot(typed: string): SyncCodeRefusal | null {
  return refusalOf(typed) ?? (first ? "already_first" : null);
}

export async function syncFirstCheck(typed: string): Promise<SyncFirstCheck> {
  upcoming = null;
  const reason = mayNot(typed);
  return reason === null ? { kind: "ready", plan: plan() } : { kind: "refused", reason };
}

const asShown = (keep: string[], shown: string[]) => {
  const ids = plan().devices.map((device) => device.id);
  return shown.length === ids.length && ids.every((id) => shown.includes(id)) && keep.every((id) => ids.includes(id));
};

export async function syncFirstNext(typed: string, keep: string[], shown: string[]): Promise<SyncFirstNext> {
  const reason = mayNot(typed);
  if (reason !== null) return { kind: "refused", reason };
  return asShown(keep, shown) ? toCome() : { kind: "changed", plan: plan() };
}

export async function syncFirstConfirm(typed: string, keep: string[], shown: string[], next: string): Promise<SyncFirstDone> {
  const reason = mayNot(typed);
  if (reason !== null) return { kind: "refused", reason };
  if (!asShown(keep, shown)) return { kind: "changed", plan: plan() };
  if (upcoming?.id !== next) return { kind: "failed" };
  first = true;
  movedAt = now();
  stays = keep;
  // The typed code is used up: the one its person saved is the group's now.
  renew(upcoming.code);
  return { kind: "done" };
}

/** Rooms on this computer: my-laptop shows my-mac's rooms until it is first; then they are its own, and my-studio shows them (desktop/src/sync_rooms.rs). */
export async function syncRooms(): Promise<SyncRooms> {
  const none: SyncRooms = { offered: false, keeper: null, on: false, pending: 0, reach: null, last_ok: null, own: [], claimed: false, claimed_by: null, pages_only_here: 0, phones: 0 };
  if (isStudio) return { ...none, offered: true, keeper: claimed(NAMES.laptop), on: true, reach: "ok", last_ok: now() - 60 };
  return first ? none : { ...none, offered: true, keeper: claimed(NAMES.mac), on: true, reach: "unreachable", last_ok: now() - TWO_DAYS };
}

/** The group's computers, as agent work lists them (desktop/src/sync_agent_work.rs): this one, and the other while it belongs. */
export function agentComputers(): AgentComputer[] {
  const me: AgentComputer = { id: ME.name, name: given(ME.name), kind: "mac", state: "this_computer", allowed: false, first };
  const laptop: AgentComputer = { id: "o-laptop", name: claimed(NAMES.laptop), kind: "mac", state: "awake", allowed: false, first: isStudio };
  const studio: AgentComputer = { id: STUDIO, name: claimed(NAMES.studio), kind: "mac", state: "awake", allowed: false, first: false };
  if (isStudio) return [me, laptop];
  if (role === "first") return withStudio ? [me, laptop, studio] : [me, laptop];
  // my-laptop heard of my-studio through my-mac alone.
  const third: AgentComputer[] = withStudio && (!first || stays.includes(STUDIO)) ? [{ ...studio, state: "not_heard" }] : [];
  if (member && !first) return [me, { id: "o-mac", name: claimed(NAMES.mac), kind: "mac", state: awake ? "awake" : "off", allowed: false, first: true }, ...third];
  return [me, ...third];
}
