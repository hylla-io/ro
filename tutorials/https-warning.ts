/**
 * Tutorial: a warning before pages without https, on the Mac. The app setting in Settings › Privacy & security, then
 * ro's own notice in place of the page (NotPrivate.svelte), both ro's real screens on the stage's fake native side.
 * The facts follow crates/ro-core/src/https_warning.rs (https is tried first; your own network is exempt; Open anyway
 * holds until ro quits, and is not stored or synced), the help text privacy_https_warning_help, and
 * docs/protection.html#https-warning.
 */
import { tutorial } from "./kit/format.ts";
import { mac, openStage, preload, showMac } from "./scenes.ts";

export default tutorial({
  id: "https-warning",
  title: "A warning before pages without https",
  summary: "Turn it on, and ro tries https first, then warns you before a page that has none. You can still open it.",
  device: "desk",
  where: "Settings › Privacy & security › Tracking on the Mac, and the page itself",
  checkedOn: "2026-12-22",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true });
    await showMac(page, { screen: "settings", section: "privacy" });
  },
  steps: [
    {
      beats: [
        { say: "A page without https travels in the clear, so others on the network can read it and change it." },
        {
          say: "In Settings, under Privacy and security, turn on Warn before pages without https.",
          do: async (page, kit) => {
            const sw = mac(page).getByRole("switch", { name: "Warn before pages without https" });
            await kit.tap(sw);
            await kit.until("the switch is on", async () => (await sw.getAttribute("aria-checked")) === "true");
          },
        },
        { say: "Each room can choose for itself, and a strict room always warns." },
      ],
    },
    {
      beats: [
        { say: "When you open a plain http address, ro first tries the same address with https." },
        { say: "An address with an IP number, or with its own port, is not tried first." },
        {
          say: "If the site has no https, ro shows This page is not private in place of the page.",
          do: async (page, kit) => {
            await showMac(page, { screen: "browser", page: "not-private" });
            await kit.see(mac(page).getByRole("heading", { name: "This page is not private" }));
          },
        },
      ],
    },
    {
      beats: [
        { say: "Go back is chosen first, so Return takes you back.", do: async (page, kit) => kit.see(mac(page).getByRole("button", { name: "Go back" })) },
        {
          say: "Open anyway opens that site in this room until you quit ro.",
          do: async (page, kit) => {
            await kit.tap(mac(page).getByRole("button", { name: "Open anyway" }));
            await kit.see(mac(page).getByText("old-forum.example", { exact: true }));
          },
        },
        { say: "ro does not store or sync that choice." },
      ],
    },
    {
      beats: [
        { say: "Your own network gets no warning: localhost, names such as nas.local, and your tailnet." },
        { say: "The warning is for whole pages: a picture inside a page follows WebKit's own rules." },
        { say: "To stop the warnings, turn the setting off, or set a room's own choice to Off." },
      ],
    },
  ],
});
