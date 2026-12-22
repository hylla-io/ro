import { describe, expect, it } from "vitest";
import { copy } from "../copy";
import type { LibraryState, ProtectionOption, Settings } from "../ipc";
import { askWording } from "../model/spaces";
import { appDefaults, changedChoices, heldWording, isOn, privacyRows } from "../model/protection";

// Privacy per room as the chrome reads it: rows only for what the Mac takes,
// the first choice naming the app setting, strict's rows, and what this
// device keeps once the Mac stops sending it.

const ALL: ProtectionOption[] = [
  "round_page_size",
  "strict",
  "tracking_codes",
  "cookie_banners",
  "https_warning",
];

const library = (protectionOptions?: ProtectionOption[]): LibraryState => ({
  spaces: [
    { id: "w", name: "Work", look: {}, essentials: [], pinned: [], tabCount: 1 },
    {
      id: "b",
      name: "Bank",
      look: {},
      essentials: [],
      pinned: [],
      tabCount: 0,
      protection: { strict: "on", round_page_size: "off" },
      held: ["strict", "round_page_size"],
    },
  ],
  currentSpaceId: "w",
  tabSpaces: {},
  tabItems: {},
  devices: [],
  carefulDeletes: false,
  trash: [],
  sync: { pendingEdits: 0 },
  ...(protectionOptions ? { protectionOptions } : {}),
});

const settings = (over: Partial<Settings> = {}): Settings => ({
  searchEngine: "duckduckgo",
  contentBlocking: true,
  pageLayout: "whole",
  globalPrivacyControl: true,
  removeTrackingCodes: false,
  copyCleanLinks: true,
  ...over,
});

describe("privacy per room", () => {
  it("shows rows only for the options the Mac takes, in its order", () => {
    expect(privacyRows(library(), settings(), {})).toEqual([]);
    expect(privacyRows(library([]), settings(), {})).toEqual([]);
    const rows = privacyRows(library(["strict", "round_page_size"]), settings(), {});
    expect(rows.map((row) => row.option)).toEqual(["strict", "round_page_size"]);
    expect(rows.map((row) => row.label)).toEqual(["Strict", "Round page size"]);
    expect(rows.every((row) => row.choice === "inherit")).toBe(true);
  });

  it("names the app setting each row uses", () => {
    // (settings, option, the app setting)
    const cases: [Partial<Settings>, ProtectionOption, boolean][] = [
      [{}, "round_page_size", false],
      [{ roundPageSize: true }, "round_page_size", true],
      [{ strictRooms: true }, "strict", true],
      [{ removeTrackingCodes: true }, "tracking_codes", true],
      [{ blockCookieBanners: true }, "cookie_banners", true],
      [{ blockCookieBanners: false }, "cookie_banners", false],
      [{ httpsWarning: true }, "https_warning", true],
      [{}, "https_warning", false],
    ];
    for (const [over, option, on] of cases) {
      const row = privacyRows(library(ALL), settings(over), {}).find((r) => r.option === option);
      expect(row?.appDefault, `${option} ${JSON.stringify(over)}`).toBe(on);
    }
    expect(appDefaults(settings())).toEqual({
      round_page_size: false,
      strict: false,
      tracking_codes: false,
      cookie_banners: false,
      https_warning: false,
      forget_on_quit: false,
    });
    expect(copy.protectionAppSetting(true)).toBe("Use app setting (On)");
    expect(copy.protectionAppSetting(false)).toBe("Use app setting (Off)");
  });

  it("turns on the rows strict covers, from the room's pick or the app setting", () => {
    // (the room's strict pick, the app's strict setting, rows forced)
    const cases: ["on" | "off" | "inherit" | undefined, boolean, ProtectionOption[]][] = [
      [undefined, false, []],
      ["on", false, ["tracking_codes", "cookie_banners", "https_warning"]],
      ["inherit", true, ["tracking_codes", "cookie_banners", "https_warning"]],
      ["off", true, []],
    ];
    for (const [strict, appStrict, forced] of cases) {
      const rows = privacyRows(
        library(ALL),
        settings({ strictRooms: appStrict }),
        strict ? { strict } : {},
      );
      expect(
        rows.filter((row) => row.forced).map((row) => row.option),
        `${strict} ${appStrict}`,
      ).toEqual(forced);
    }
    expect(isOn("inherit", true)).toBe(true);
    expect(isOn("off", true)).toBe(false);
    expect(isOn(undefined, false)).toBe(false);
  });

  it("sends only the choices the editor changed", () => {
    const state = library(["strict", "round_page_size", "cookie_banners"]);
    expect(changedChoices(state, {}, {})).toEqual([]);
    expect(
      changedChoices(
        state,
        { strict: "on", round_page_size: "off" },
        { strict: "inherit", round_page_size: "off", cookie_banners: "on", tracking_codes: "on" },
      ),
      // tracking_codes is not a row the Mac takes: it is never sent.
    ).toEqual([
      ["strict", "inherit"],
      ["cookie_banners", "on"],
    ]);
  });
});

describe("a Mac that stops sending a room's privacy", () => {
  it("says what this device keeps, and asks before letting it go", () => {
    const bank = library().spaces[1]!;
    expect(heldWording(bank)).toBe(
      "Your Mac no longer sends this room's privacy settings, so this device keeps them: Strict on, Round page size off.",
    );
    expect(heldWording(library().spaces[0]!)).toBeNull();
    expect(askWording({ kind: "appProtection", id: "b", name: "Bank" })).toEqual({
      title: "Use app settings in Bank?",
      lines: [
        "This room's pages lose the privacy settings this device kept. Open pages do not reload.",
      ],
      confirm: "Use app settings",
      danger: false,
    });
  });
});
