/**
 * Tutorial: rooms, to keep parts of your life apart. Shown on the iPhone, on ro's real chrome over its stand-in for
 * the native side, linked to a Mac (a room's privacy choices and sign-ins show only on a linked device). The words
 * follow frame/src/app/mobile/copy.ts (rooms, strict rooms, sign-ins) and the README's "Privacy choices for each room".
 */
import { tutorial } from "./kit/format.ts";
import { openStage, phone, showPhone } from "./scenes.ts";

export default tutorial({
  id: "rooms",
  title: "Rooms: keep parts of your life apart",
  summary: "A room holds its own tabs, Essentials and kept pages. A room can be strict, and it can keep its own sign-ins.",
  device: "phone",
  where: "The tab grid and the room editor, on iPhone; the Mac has rooms too",
  checkedOn: "2026-12-22",
  world: { phonePaired: true },
  poster: 3,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await showPhone(page, true);
  },
  steps: [
    {
      beats: [
        { say: "A room keeps one part of your life apart, such as work or home." },
        {
          say: "Each room has its own tabs, its own Essentials and its own kept pages.",
          do: async (page, kit) => {
            await kit.tap(phone(page).getByRole("button", { name: /^Show \d+ tabs?$/ }));
            await kit.see(phone(page).getByRole("navigation", { name: "Rooms" }));
          },
        },
        { say: "Your rooms sync between your Mac and your iPhone or iPad." },
      ],
    },
    {
      beats: [
        { say: "To make a room, open your tabs and tap New room.", do: async (page, kit) => kit.tap(phone(page).getByRole("button", { name: "New room", exact: true })) },
        {
          say: "Give it a name, such as Trips, and tap Create.",
          do: async (page, kit) => {
            const editor = phone(page).getByRole("dialog", { name: "New room" });
            await kit.type(editor.getByRole("textbox", { name: "Name" }), "Trips");
            await kit.tap(editor.getByRole("button", { name: "Create" }));
          },
        },
        { say: "The new room starts empty, and its tabs stay apart from your other rooms.", do: async (page, kit) => kit.see(phone(page).getByRole("button", { name: "Edit room Trips" })) },
      ],
    },
    {
      beats: [
        { say: "A room can be strict: tap the room's name to edit it.", do: async (page, kit) => kit.tap(phone(page).getByRole("button", { name: "Edit room Trips" })) },
        {
          say: "Set Strict to On.",
          do: async (page, kit) => kit.choose(phone(page).getByRole("dialog", { name: "Edit room" }).getByRole("combobox", { name: "Strict" }), "On"),
        },
        {
          say: "Strict also turns on Remove tracking codes, Block cookie banners and Warn before pages without https.",
          do: async (page, kit) => kit.see(phone(page).getByRole("dialog", { name: "Edit room" }).getByRole("combobox", { name: "Remove tracking codes" })),
        },
        { say: "On iOS 27 or later, links from a strict room do not tell other sites where you came from." },
        { say: "Some sign-ins, payments and embedded videos may not work in a strict room." },
      ],
    },
    {
      beats: [
        { say: "A room can also keep its own sign-ins, apart from your other rooms." },
        {
          say: "Under Sign-ins, pick New sign-ins, type a name, and press Return.",
          do: async (page, kit) => {
            const editor = phone(page).getByRole("dialog", { name: "Edit room" });
            await kit.choose(editor.getByRole("combobox", { name: "Sign-ins" }), "New sign-ins…");
            await kit.type(editor.getByRole("textbox", { name: "Name for the new sign-ins" }), "Trips");
            await kit.key("Enter", "Return");
          },
        },
        {
          say: "Tap Save, and sites in this room keep their own sign-ins.",
          do: async (page, kit) => {
            await kit.tap(phone(page).getByRole("dialog", { name: "Edit room" }).getByRole("button", { name: "Save" }));
            await kit.see(phone(page).getByRole("navigation", { name: "Rooms" }));
          },
        },
        { say: "Only the names of sign-ins sync, so you sign in to a site once on each device." },
      ],
    },
  ],
});
