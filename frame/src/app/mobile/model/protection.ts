import { copy } from "../copy";
import type {
  LibraryState,
  ProtectionChoice,
  ProtectionOption,
  RoomProtection,
  Settings,
  SpaceView,
} from "../ipc";

/*
 * Privacy per room as the chrome reads it, as plain data: the rows a room
 * shows, what each row's first choice names, the rows strict turns on, and
 * what this device keeps after the Mac stopped sending it. Native owns every
 * rule (ro_core::protection::resolve); this only words its state and the
 * editor's unsaved picks.
 */

/** The options strict turns on, besides what the person can see in a row. */
export const STRICT_COVERS = ["tracking_codes", "cookie_banners", "https_warning"] as const;

/** Each option's app setting: what a room that uses the app setting gets. */
export function appDefaults(settings: Settings): Record<ProtectionOption, boolean> {
  return {
    round_page_size: settings.roundPageSize ?? false,
    strict: settings.strictRooms ?? false,
    tracking_codes: settings.removeTrackingCodes,
    cookie_banners: settings.blockCookieBanners ?? false,
    https_warning: settings.httpsWarning ?? false,
    // No app setting: a room that has not chosen it does not forget.
    forget_on_quit: false,
  };
}

/** A choice as a switch: the room's own, else the app setting. */
export function isOn(choice: ProtectionChoice | undefined, appDefault: boolean): boolean {
  return choice === "on" ? true : choice === "off" ? false : appDefault;
}

export type PrivacyRow = {
  option: ProtectionOption;
  label: string;
  /** The room's own choice; "inherit" uses the app setting. */
  choice: ProtectionChoice;
  /** The app setting, which the first choice names. */
  appDefault: boolean;
  /** Strict turns it on: the row reads "On (strict)" and cannot change. */
  forced: boolean;
};

/**
 * The rows a room's editor shows, one per option the Mac takes, in its
 * order, with the editor's unsaved `choices`. None before linking or with
 * an older Mac: the app settings apply.
 */
export function privacyRows(
  library: LibraryState,
  settings: Settings,
  choices: RoomProtection,
): PrivacyRow[] {
  const defaults = appDefaults(settings);
  const strict = isOn(choices.strict, defaults.strict);
  return (library.protectionOptions ?? []).map((option) => ({
    option,
    label: copy.protectionOption[option],
    choice: choices[option] ?? "inherit",
    appDefault: defaults[option],
    forced: strict && STRICT_COVERS.some((covered) => covered === option),
  }));
}

/** The words of what this device keeps of a room's choices, or null when it keeps none. */
export function heldWording(space: Pick<SpaceView, "protection" | "held">): string | null {
  const kept = (space.held ?? []).flatMap((option) => {
    const choice = space.protection?.[option];
    return choice === "on" || choice === "off"
      ? [copy.protectionKept(copy.protectionOption[option], choice === "on")]
      : [];
  });
  return kept.length ? copy.protectionHeld(kept) : null;
}

/** The options whose choice the editor changed, with the new choice, in row order. */
export function changedChoices(
  library: LibraryState,
  before: RoomProtection,
  after: RoomProtection,
): [ProtectionOption, ProtectionChoice][] {
  return (library.protectionOptions ?? []).flatMap((option) => {
    const was = before[option] ?? "inherit";
    const now = after[option] ?? "inherit";
    return was === now ? [] : [[option, now] as [ProtectionOption, ProtectionChoice]];
  });
}
