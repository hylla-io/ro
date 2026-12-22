/**
 * Tutorial: strict rooms, on the Mac. What strict turns on and what may break. Shown in ro's real Edit Room, on the
 * stage's fake native side. Every sentence follows the code and docs of today: the rows strict covers
 * (crates/ro-core/src/protection.rs, ro-app shell protection.rs), the help text privacy_strict_help and
 * site_info_strict_room_help in frame/messages/en.json (the macOS 27 limit), and docs/protection.html#strict (what
 * breaks, and the way back).
 */
import { tutorial } from "./kit/format.ts";
import type { Kit } from "./kit/kit.ts";
import type { Page } from "./kit/pw.ts";
import { mac, openStage, preload, showMac } from "./scenes.ts";

/** Opens Edit Room for a room: the room chip at the top of the column, then the pencil on the room's row. */
export async function openEditRoom(page: Page, kit: Kit, room: string): Promise<void> {
  await kit.tap(mac(page).getByRole("button", { name: /^Rooms — / }));
  const row = mac(page).getByRole("menuitemradio", { name: room });
  // The pencil takes the pointer on the row the pointer is over, as in the app.
  await row.hover();
  await kit.tap(mac(page).getByRole("button", { name: "Edit " + room, exact: true }));
  await kit.see(mac(page).getByRole("form", { name: "Edit Room" }));
}

export const editor = (page: Page) => mac(page).getByRole("form", { name: "Edit Room" });

export default tutorial({
  id: "strict-rooms",
  title: "Strict rooms: what strict turns on and what may break",
  summary: "Make one room strict, such as the room for your bank. Strict turns on three privacy choices, and some sites may not work in it.",
  device: "desk",
  where: "Edit Room on the Mac, under Privacy",
  checkedOn: "2026-12-22",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true });
    await showMac(page, { screen: "browser", page: "plain" });
  },
  steps: [
    {
      beats: [
        { say: "A strict room is for a part of your life you keep private, such as your bank." },
        { say: "Click the room's name at the top of the column, then the pencil next to Bank.", do: async (page, kit) => openEditRoom(page, kit, "Bank") },
        { say: "Edit Room shows the room's name, its look, its sign-ins and its privacy.", do: async (page, kit) => kit.see(editor(page).getByRole("group", { name: "Privacy" })) },
      ],
    },
    {
      beats: [
        { say: "Under Privacy, set Strict to On.", do: async (page, kit) => kit.choose(editor(page).getByRole("combobox", { name: "Strict", exact: true }), "On") },
        {
          say: "Three rows now say On (strict): Remove tracking codes, Block cookie banners, and Warn before pages without https.",
          do: async (page, kit) => {
            for (const name of ["Remove tracking codes", "Block cookie banners", "Warn before pages without https"]) await kit.check(await editor(page).getByRole("combobox", { name }).isDisabled(), name + " is not locked on");
            await kit.see(editor(page).getByText("Strict turns this on. To choose, turn Strict off."));
          },
        },
        { say: "On macOS 27 or later, links to other sites also do not say where you came from." },
        { say: "On macOS 27 or later, sites are also asked not to sell or share your data." },
        { say: "Strict does not round the page size: set that row yourself if you want it." },
      ],
    },
    {
      beats: [
        { say: "Nothing reloads: the choice applies as pages load.", do: async (page, kit) => kit.see(editor(page).getByText("Applies as pages load.")) },
        { say: "To use it now, click Reload this room's pages.", do: async (page, kit) => kit.tap(editor(page).getByRole("button", { name: "Reload this room's pages" })) },
      ],
    },
    {
      beats: [
        { say: "Some things may not work in a strict room." },
        { say: "Some card payment checks, and some sign-ins that pass between sites, can fail." },
        { say: "Embedded videos, and pictures a site shows only on its own pages, may not load." },
        { say: "If a site breaks, open its site information and choose Turn off strict for this room." },
        { say: "When you are done here, click Done.", do: async (page, kit) => kit.tap(editor(page).getByRole("button", { name: "Done" })) },
      ],
    },
  ],
});
