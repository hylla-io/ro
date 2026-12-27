/**
 * Tutorial: send work to your first computer. Two Macs of one group: my-mac, the first computer, which does the work,
 * and my-laptop, which asks for it. On ro's real Settings › Your devices, Edit Room and Work; the stage answers as
 * desktop/src/sync_runs/screen.rs and for_others.rs do (stage/mac-work.ts). The words follow frame/messages/en.json
 * (agent_run_*, agent_for_others_*, agent_work_*) and docs/sync.html. The request and its answer are made up.
 */
import { tutorial } from "./kit/format.ts";
import type { Page } from "./kit/pw.ts";
import { firstMac, laptop, mac, openStage, preload, showLaptop, showMac } from "./scenes.ts";
import { openEditRoom } from "./strict-rooms.ts";

const FIRST = "On my-mac, your first computer";
const SYNC = { screen: "settings", section: "sync" } as const;
const REQUEST = "Find the opening hours of the three museums near the station";
const editRoom = (page: Page) => laptop(page).getByRole("form", { name: "Edit Room" });
const field = (page: Page) => laptop(page).getByRole("textbox", { name: "What do you want to do?" });
const sheet = (page: Page) => laptop(page).getByRole("dialog", { name: "Work on your first computer" });

export default tutorial({
  id: "work-on-first-computer",
  title: "Send work to your first computer",
  summary: "Let your first computer do a piece of agent work that you ask for on another Mac, then read the text it sends back.",
  device: "desk",
  where: "Settings › Your devices, Edit Room and Work, on your Macs",
  checkedOn: "2026-12-27",
  poster: 5,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, group: true, awake: true });
    await showMac(page, SYNC, FIRST);
  },
  steps: [
    {
      beats: [
        { say: "With two linked computers, one can ask your first computer to do a piece of agent work." },
        { say: "Your first computer must be a Mac that is awake, with ro open and an AI key of its own." },
        {
          say: "There, open Settings, then Your devices, and turn on Can start agent work here for the other computer.",
          do: async (page, kit) => kit.tap(mac(page).getByRole("switch", { name: /my-laptop.* can start agent work on this computer/ })),
        },
        {
          say: "This uses the AI keys of your first computer, which may cost money.",
          do: async (page, kit) => kit.see(mac(page).getByText(/^A computer you allow uses this computer's AI keys/)),
        },
      ],
    },
    {
      beats: [
        { say: "Go to the other computer, here my-laptop.", do: async (page) => showLaptop(page, { screen: "browser", page: "plain" }) },
        { say: "Open Edit Room for the room you work in.", do: async (page, kit) => openEditRoom(page, kit, "Work", laptop(page)) },
        {
          say: "Under Runs on, choose your first computer.",
          do: async (page, kit) => kit.tap(editRoom(page).getByRole("radio", { name: /my-mac.*, Mac, awake/ })),
        },
        { say: "Click Done to close the editor.", do: async (page, kit) => kit.tap(editRoom(page).getByRole("button", { name: "Done" })) },
      ],
    },
    {
      beats: [
        { say: "Open Work in that room, and write your request.", do: async (page, kit) => {
          await showLaptop(page, { screen: "work" });
          await kit.type(field(page), REQUEST);
        } },
        {
          say: "The list beside it says where the request runs, and you can change it each time.",
          do: async (page, kit) => kit.see(laptop(page).getByRole("combobox", { name: "Runs on" })),
        },
        {
          say: "The work can search and read public pages only.",
          do: async (page, kit) => kit.see(laptop(page).getByText(/It can search and read public pages only\.$/)),
        },
        { say: "Files, tabs, notes and selected cards cannot go with it: run such a request on this computer." },
        { say: "Click the arrow to send it.", do: async (page, kit) => kit.tap(laptop(page).getByRole("button", { name: /^Send to .*my-mac/ })) },
      ],
    },
    {
      beats: [
        {
          say: "A button at the top of Work shows where the request stands.",
          do: async (page, kit) => {
            await firstMac(page, "working");
            await kit.see(laptop(page).getByRole("button", { name: /my-mac.*: working$/ }));
          },
        },
        {
          say: "Click it to see more, or to stop the work.",
          do: async (page, kit) => {
            await kit.tap(laptop(page).getByRole("button", { name: /my-mac.*: working$/ }));
            await kit.see(sheet(page).getByRole("button", { name: "Stop" }));
          },
        },
        { say: "Keep both computers awake, with ro open, until the result is here." },
      ],
    },
    {
      beats: [
        {
          say: "When it is done, the text it found shows here.",
          do: async (page, kit) => {
            await firstMac(page, "found");
            await kit.see(sheet(page).getByRole("region", { name: /^Result from .*my-mac/ }));
          },
        },
        { say: "It comes from web pages and an AI model, so check it before you rely on it." },
        {
          say: "Click Copy to keep it, because ro deletes it a week after the request.",
          do: async (page, kit) => {
            await kit.tap(sheet(page).getByRole("button", { name: "Copy" }));
            await kit.see(sheet(page).getByText("Copied"));
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "To delete it sooner, click Let go, then Delete.",
          do: async (page, kit) => {
            await kit.tap(sheet(page).getByRole("button", { name: "Let go" }));
            await kit.tap(sheet(page).getByRole("button", { name: "Delete" }));
            await kit.see(sheet(page).getByText("Nothing is listed now."));
          },
        },
        {
          say: "Back on your first computer, Your devices shows what the work cost, and the limit for a day.",
          do: async (page, kit) => {
            await showMac(page, SYNC, FIRST);
            await kit.see(mac(page).getByText(/^Last 24 hours: \$0\.04 of \$3\.00\. Requests: 1 of 20\./));
          },
        },
        {
          say: "To end this, turn off Can start agent work here, and what still runs stops within seconds.",
          do: async (page, kit) => {
            const allow = mac(page).getByRole("switch", { name: /my-laptop.* can start agent work on this computer/ });
            await kit.tap(allow);
            kit.check(!(await allow.isChecked()), "the other computer may still start work");
          },
        },
      ],
    },
  ],
});
