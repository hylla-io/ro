/**
 * The Mac's main window, on the native side, for the tutorial stage: the rooms and their privacy rows, the settings
 * ro keeps, the linked devices, the report sheet's facts and the page a tab shows. Each command here answers as the
 * Rust core does for the case a tutorial walks (frame/src/shared/ipc/bindings.ts names them), and each change is sent
 * back the way native sends it: a whole items snapshot on the "ro:items" window event. Made-up names only. Runs in the
 * browser; mac-bindings.ts hands these to the frame.
 */
import type {
  BlockerStatusView,
  BrowserCredentialCapabilityView,
  ItemsState,
  LoginSetView,
  OperationAdmission,
  ProtectionChoiceView,
  ProtectionOptionView,
  ReportDevice,
  RoomProtectionRowView,
  ShownName,
  SitePermissionsView,
  SpaceIconView,
  SpaceLoginInputV1,
  SpaceLookInputV1,
  SpaceThemeView,
  SpaceView,
  StoreAskView,
  SyncDevicesView,
} from "../../frame/src/shared/ipc/bindings.ts";
import { NAMES } from "./bus.ts";

/** Native took the request and it applied: settle() reads this as applied at once. */
export const OK: OperationAdmission = { operation_id: null, accepted: true };

export const PROFILE = { id: "profile-personal", name: "Personal", kind: "default" as const };

// ---- Settings ro keeps (setting_get, setting_set) ----

const stored = new Map<string, string>();

export const settingGet = async (key: string): Promise<string | null> => stored.get(key) ?? null;

export async function settingSet(key: string, value: string): Promise<OperationAdmission> {
  stored.set(key, value);
  // An app privacy setting changes what each room inherits, so native sends the rooms again.
  if (key.startsWith("privacy.")) sendItems();
  return OK;
}

/** Sets a setting before the screens read it (a tutorial's starting world). */
export function seedSetting(key: string, value: string): void {
  stored.set(key, value);
}

// ---- Rooms (the items projection) ----

type Option = ProtectionOptionView;

interface Room {
  readonly id: string;
  name: string;
  icon: SpaceIconView | null;
  color: number;
  theme: SpaceThemeView | null;
  readonly tabs: number;
  /** The sign-in set it uses, or null for the profile's own sign-ins. */
  login: string | null;
  readonly choices: Partial<Record<Option, ProtectionChoiceView>>;
}

/** The rows in native's order (crates/ro-core/src/protection.rs). */
const OPTIONS: readonly Option[] = ["round_page_size", "strict", "tracking_codes", "cookie_banners", "https_warning", "forget_on_quit"];
/** Each row's app setting; forget on quit has none. */
const APP_SETTING: Partial<Record<Option, string>> = {
  round_page_size: "privacy.round-page-size",
  strict: "privacy.strict",
  tracking_codes: "privacy.remove-tracking-codes",
  cookie_banners: "privacy.block-cookie-banners",
  https_warning: "privacy.https-warning",
};
/** What strict turns on (ro-app shell protection.rs): it does not round the page size. */
const STRICT_COVERS: readonly Option[] = ["tracking_codes", "cookie_banners", "https_warning"];

const rooms: Room[] = [
  { id: "room-personal", name: "Personal", icon: null, color: 1, theme: null, tabs: 4, login: null, choices: {} },
  { id: "room-work", name: "Work", icon: { kind: "symbol", index: 3 }, color: 4, theme: null, tabs: 3, login: null, choices: {} },
  { id: "room-bank", name: "Bank", icon: { kind: "symbol", index: 5 }, color: 6, theme: null, tabs: 1, login: null, choices: {} },
  { id: "room-shopping", name: "Shopping", icon: { kind: "symbol", index: 7 }, color: 8, theme: null, tabs: 2, login: null, choices: {} },
];
const sets: { id: string; name: string }[] = [];
let active = "room-personal";
let ask: StoreAskView | null = null;
/** The sign-ins a room waits to change to, while native asks first. */
let waiting: { readonly room: string; readonly login: string | null } | null = null;
let revision = 0;
let asks = 0;

const appOn = (option: Option): boolean => {
  const key = APP_SETTING[option];
  return key !== undefined && stored.get(key) === "true";
};
const chosenOn = (room: Room, option: Option): boolean => {
  const choice = room.choices[option] ?? "inherit";
  return choice === "inherit" ? appOn(option) : choice === "on";
};

function rowsOf(room: Room): RoomProtectionRowView[] {
  const strict = chosenOn(room, "strict");
  return OPTIONS.map((option) => {
    const choice = room.choices[option] ?? "inherit";
    if (option === "forget_on_quit") {
      // One store forgets for every room on it.
      const on = rooms.some((other) => other.login === room.login && other.choices.forget_on_quit === "on");
      return { option, choice, app_default: false, on, forced_by_strict: false };
    }
    const forced = strict && STRICT_COVERS.includes(option);
    return { option, choice, app_default: appOn(option), on: forced || chosenOn(room, option), forced_by_strict: forced };
  });
}

const viewOf = (room: Room): SpaceView => ({
  id: room.id,
  name: room.name,
  icon: room.icon,
  color: room.color,
  theme: room.theme,
  tabs: room.tabs,
  previews: [],
  login: room.login,
  protection: rowsOf(room),
});

export function items(): ItemsState {
  revision += 1;
  const login_sets: LoginSetView[] = sets.map((set) => ({ ...set, spaces: rooms.filter((room) => room.login === set.id).map((room) => room.id) }));
  return {
    projection_revision: revision.toString(16).padStart(32, "0"),
    profile: PROFILE,
    spaces: rooms.map(viewOf),
    active_space_id: active,
    nodes: [],
    tabs: [],
    active: null,
    split_group: null,
    login_sets,
    login_sets_available: true,
    protection_available: true,
    store_ask: ask,
  };
}

/** Native's snapshot of the rooms, as the shell sends it after every change. */
export function sendItems(): void {
  window.dispatchEvent(new CustomEvent("ro:items", { detail: items() }));
}

const roomById = (id: string): Room | undefined => rooms.find((room) => room.id === id);

/** The set a sign-ins choice names, made when it is new. */
function loginOf(input: SpaceLoginInputV1): string | null {
  if (input.kind === "main") return null;
  if (input.kind === "set") return input.id;
  const id = "set-" + (sets.length + 1);
  sets.push({ id, name: input.name });
  return id;
}

export async function spacesUpdate(id: string, name: string, look: SpaceLookInputV1, login?: SpaceLoginInputV1): Promise<OperationAdmission> {
  const room = roomById(id);
  if (room === undefined) return { operation_id: null, accepted: false };
  room.name = name;
  room.icon = look.icon;
  room.color = look.color;
  room.theme = look.theme;
  if (login !== undefined) {
    const next = loginOf(login);
    if (next !== room.login) {
      // A room with open pages asks first (ro-app shell spaces.rs): its pages reload in the other sign-ins.
      if (room.tabs > 0) {
        asks += 1;
        waiting = { room: room.id, login: next };
        ask = { ask: "ask-" + asks, kind: "change", tab: null, pages: room.tabs, space: room.id, space_name: room.name };
      } else room.login = next;
    }
  }
  sendItems();
  return OK;
}

export async function spacesAnswer(question: string, accept: boolean): Promise<OperationAdmission> {
  if (ask === null || ask.ask !== question) return { operation_id: null, accepted: false };
  const room = waiting === null ? undefined : roomById(waiting.room);
  if (accept && room !== undefined && waiting !== null) room.login = waiting.login;
  ask = null;
  waiting = null;
  sendItems();
  return OK;
}

export async function spacesSetProtection(id: string, option: Option, choice: ProtectionChoiceView): Promise<OperationAdmission> {
  const room = roomById(id);
  if (room === undefined) return { operation_id: null, accepted: false };
  if (choice === "inherit") delete room.choices[option];
  else room.choices[option] = choice;
  sendItems();
  return OK;
}

export async function spacesSwitch(id: string): Promise<OperationAdmission> {
  if (roomById(id) === undefined) return { operation_id: null, accepted: false };
  active = id;
  sendItems();
  return OK;
}

/** Native's first snapshot comes after the frame asks for it, as at launch. */
export async function tabsBootstrap(): Promise<void> {
  setTimeout(sendItems, 0);
}

// ---- Linked devices ----

/** A name the stage's Mac gave itself: shown with no claim (desktop/src/sync_household.rs, ShownName). */
export const given = (raw: string): ShownName => ({ raw, vouched: true });

/** The Mac starts linked to my-iphone when the stage opens it with ?linked (a tutorial whose phone is paired). */
const linked = new URLSearchParams(location.search).has("linked");
export const isLinked = (): boolean => linked;

export const syncDevices = async (): Promise<SyncDevicesView> => ({
  devices: linked ? [{ id: "dev-iphone", name: given(NAMES.phone), kind: "iphone", last_seen: Math.floor(Date.now() / 1000) - 60, tabs: [] }] : [],
  careful: false,
  profile: PROFILE.id,
  undo: null,
});

// ---- Settings › Privacy & security ----

export const blockerStatus = async (): Promise<{ status: "ok"; data: BlockerStatusView }> => ({
  status: "ok",
  data: {
    site: null,
    projection_revision: "0000000000000000000000000000000a",
    protection: "active",
    phase: "ready",
    preference: "authoritative",
    config_revision: null,
    desired_enabled: true,
    applied_enabled: true,
    desired_generation: null,
    retained_generation: null,
    failure: null,
    retryable: false,
    retries_remaining: 0,
    applied_coverage: null,
    runtime_diagnostics: null,
    source_phase: "not_configured",
    source_failure: null,
    source_package_revision: null,
    source_installed_revision: null,
    source_package_provenance: null,
    source_installed_provenance: null,
    source_identities: null,
    source_package_created_unix: null,
    source_package_expires_unix: null,
    source_package_stale: null,
    source_refresh_due: false,
    source_count: null,
    source_bytes: null,
    source_activation_pending: false,
    source_material_repair_pending: false,
    source_material_repair_retry_pending: false,
    source_repair_retry_pending: false,
    source_last_refresh_attempt_unix: null,
    source_refresh_operation: null,
    can_enable: true,
    can_refresh_sources: false,
  },
});

export const sitePermissions = async (): Promise<{ status: "ok"; data: SitePermissionsView }> => ({
  status: "ok",
  data: { private: false, complete: true, kinds: ["camera", "microphone", "geolocation", "notifications"], entries: [] },
});

export const browserCredentialCapability = async (): Promise<BrowserCredentialCapabilityView> => ({
  system_password_autofill: true,
  passkey_authorization: "authorized",
  can_request_passkey_authorization: false,
});

// ---- The report sheet ----

export const reportDevice = async (): Promise<ReportDevice> => ({ version: "0.0.1", system: "macOS 27.2.1", model: null });

/** What the report sheet opened, for the stage to show GitHub's page. */
export const opened: string[] = [];
export async function browserOpenUrl(url: string): Promise<OperationAdmission> {
  opened.push(url);
  window.dispatchEvent(new CustomEvent("tut:opened", { detail: url }));
  return OK;
}

// ---- The page a tab shows: a page without https, and its two ways out ----

export async function tabsLeaveBlockedPage(): Promise<OperationAdmission> {
  window.dispatchEvent(new CustomEvent("tut:page", { detail: "back" }));
  return OK;
}

export async function tabsContinuePastBlock(): Promise<OperationAdmission> {
  window.dispatchEvent(new CustomEvent("tut:page", { detail: "anyway" }));
  return OK;
}
