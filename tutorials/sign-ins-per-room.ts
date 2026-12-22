/**
 * Tutorial: sign-ins per room, on the Mac: two accounts on one site, one in each room. Shown in ro's real Edit Room and
 * its question before a room's sign-ins change (StoreAskDialog), on the stage's fake native side. The words follow
 * frame/messages/en.json (sign_ins_*, store_ask_change_*), the shell's question before open pages reload
 * (crates/ro-app/src/shell/spaces.rs), and what syncs (docs/sync.html: the names of sign-in sets, not the sign-ins).
 */
import { tutorial } from "./kit/format.ts";
import { mac, openStage, preload, showMac } from "./scenes.ts";
import { editor, openEditRoom } from "./strict-rooms.ts";

export default tutorial({
  id: "sign-ins-per-room",
  title: "Sign-ins per room: two accounts on one site",
  summary: "Give a room its own sign-ins. Then one site can have your own account in one room and your work account in another.",
  device: "desk",
  where: "Edit Room on the Mac, under Sign-ins",
  checkedOn: "2026-12-22",
  poster: 3,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true });
    await showMac(page, { screen: "browser", page: "plain" });
  },
  steps: [
    {
      beats: [
        { say: "At first, all your rooms share one set of sign-ins, called Main." },
        { say: "So a site knows you as the same person in every room." },
        { say: "Give a room its own sign-ins, and it can hold a second account on the same site." },
      ],
    },
    {
      beats: [
        { say: "Open Edit Room for your Work room.", do: async (page, kit) => openEditRoom(page, kit, "Work") },
        { say: "Under Sign-ins, choose New sign-ins.", do: async (page, kit) => kit.choose(editor(page).getByRole("combobox", { name: "Sign-ins" }), "New sign-ins…") },
        {
          say: "Type a name for them, such as Work, and click Add.",
          do: async (page, kit) => {
            await kit.type(editor(page).getByRole("textbox", { name: "Name for the new sign-ins" }), "Work");
            await kit.tap(editor(page).getByRole("button", { name: "Add", exact: true }));
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "The room has open pages, so ro asks first: they reload, and you may be signed out there.",
          do: async (page, kit) => kit.see(mac(page).getByRole("alertdialog", { name: "Use other sign-ins in Work?" })),
        },
        { say: "Click Change.", do: async (page, kit) => kit.tap(mac(page).getByRole("alertdialog", { name: "Use other sign-ins in Work?" }).getByRole("button", { name: "Change" })) },
        {
          say: "Open Edit Room for Work again: under Sign-ins, it now says Work.",
          do: async (page, kit) => {
            await openEditRoom(page, kit, "Work");
            const picker = editor(page).getByRole("combobox", { name: "Sign-ins" });
            await kit.until("the room uses the Work sign-ins", async () => (await picker.evaluate((e) => (e as HTMLSelectElement).selectedOptions[0]?.text ?? "")) === "Work");
            await kit.see(picker);
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "Sites in the Work room keep their own sign-ins, and extensions do not run in its tabs yet.",
          do: async (page, kit) => kit.see(editor(page).getByText("Sites in this room keep their own sign-ins. Extensions do not run in these tabs yet.")),
        },
        { say: "Now sign in to your work account in the Work room." },
        { say: "In your other rooms, the same site still knows your own account." },
        { say: "Your linked devices get the name of these sign-ins, not the sign-ins themselves." },
        { say: "Click Done to close Edit Room.", do: async (page, kit) => kit.tap(editor(page).getByRole("button", { name: "Done" })) },
      ],
    },
  ],
});
