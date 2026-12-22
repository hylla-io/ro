/**
 * Tutorial: forget on quit, for one room, on the Mac. Shown in ro's real Edit Room on the stage's fake native side,
 * with the Mac linked to my-iphone. The words follow RoomPrivacy.svelte and frame/messages/en.json
 * (room_privacy_forget_*), docs/protection.html#forget-on-quit, and the code that wipes: crates/ro-app/src/shell/forget.rs
 * and crates/ro-core/src/forget.rs (rooms on one store forget together; the next start wipes what a quit did not
 * finish), and crates/ro-engine/src/platform/macos/browsing_data.rs (what WebKit removes).
 */
import { tutorial } from "./kit/format.ts";
import { openStage, preload, showMac } from "./scenes.ts";
import { editor, openEditRoom } from "./strict-rooms.ts";

export default tutorial({
  id: "forget-on-quit",
  title: "Forget on quit, per room",
  summary: "A room can forget its sign-ins and site data each time ro quits. Its tabs, your history, bookmarks and passwords stay.",
  device: "desk",
  where: "Edit Room on the Mac, under Privacy",
  checkedOn: "2026-12-22",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, linked: true });
    await showMac(page, { screen: "browser", page: "plain" });
  },
  steps: [
    {
      beats: [
        { say: "Forget on quit makes one room forget its sign-ins and site data each time ro quits." },
        { say: "Open Edit Room for the room, such as Shopping.", do: async (page, kit) => openEditRoom(page, kit, "Shopping") },
        { say: "Forget on quit is under Privacy, and it is off at first.", do: async (page, kit) => kit.see(editor(page).getByRole("switch", { name: "Forget on quit" })) },
      ],
    },
    {
      beats: [
        {
          say: "Turn it on, and ro asks first.",
          do: async (page, kit) => {
            await kit.tap(editor(page).getByRole("switch", { name: "Forget on quit" }));
            await kit.see(editor(page).getByRole("alertdialog", { name: "Forget this room on quit?" }));
          },
        },
        {
          say: "It names the rooms that use the same sign-ins: they forget too.",
          do: async (page, kit) => kit.see(editor(page).getByText("These rooms use the same sign-ins and forget too: Personal, Work, Bank.")),
        },
        { say: "Your linked devices with this version of ro forget this room too.", do: async (page, kit) => kit.see(editor(page).getByText("Your linked devices with this version of ro forget this room too.")) },
        {
          say: "Click Turn on.",
          do: async (page, kit) => {
            await kit.tap(editor(page).getByRole("button", { name: "Turn on" }));
            await kit.until("the switch is on", async () => (await editor(page).getByRole("switch", { name: "Forget on quit" }).getAttribute("aria-checked")) === "true");
          },
        },
      ],
    },
    {
      beats: [
        { say: "When ro quits, the room's cookies, local storage, caches and other site data are wiped." },
        { say: "You are signed out of its sites, but its tabs stay open." },
        { say: "History, bookmarks, the list of downloads, passwords and passkeys stay." },
      ],
    },
    {
      beats: [
        { say: "If ro stops before the wipe ends, the next start wipes first." },
        { say: "To make one room forget alone, give it its own sign-ins first." },
        { say: "Turn it off to stop: nothing more is wiped, and what was wiped does not come back." },
      ],
    },
  ],
});
