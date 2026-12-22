/**
 * Tutorial: links without tracking codes, on the Mac. The two settings in Settings › Privacy & security › Tracking
 * (ro's real page, on the stage's fake native side), what ro takes out of a link and what it leaves, and Copy Link in
 * a tab's menu (a drawing: macOS draws that menu). The facts follow crates/ro-core/src/link_privacy.rs: 32 names on
 * the list (TRACKING_PARAMETERS), mkt_tok (kept on unsubscribe pages), and every name that starts with utm_; a link
 * is cleaned only when it takes you to another site; Copy Link is on from the start (privacy.copy-clean-links); the
 * menus are desktop/src/lib.rs's tab menu and the Edit menu's Copy Link (Shift-Command-C, crates/ro-core/src/commands.rs).
 */
import { tutorial } from "./kit/format.ts";
import { SOURCES } from "./pictures.ts";
import { mac, openStage, pictureDesk, preload, showMac, showPicture } from "./scenes.ts";

export default tutorial({
  id: "links-without-tracking-codes",
  title: "Links without tracking codes",
  summary: "ro can take the codes that only say who clicked out of the links you open and the links you copy. The rest of the link stays.",
  device: "desk",
  where: "Settings › Privacy & security › Tracking on the Mac, and Copy Link",
  checkedOn: "2026-12-22",
  poster: 4,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true });
    await showMac(page, { screen: "settings", section: "privacy" });
  },
  steps: [
    {
      beats: [
        { say: "Many links carry codes that only say who clicked, such as utm_source or fbclid." },
        { say: "In Settings, under Privacy and security, find Tracking.", do: async (page, kit) => kit.see(mac(page).getByRole("switch", { name: "Copy links without tracking codes" })) },
        {
          say: "Copy links without tracking codes is on from the start.",
          do: async (page, kit) => kit.check((await mac(page).getByRole("switch", { name: "Copy links without tracking codes" }).getAttribute("aria-checked")) === "true", "Copy links without tracking codes is not on"),
        },
      ],
    },
    {
      beats: [
        { say: "Remove tracking codes from links is off until you turn it on.", do: async (page, kit) => kit.see(mac(page).getByRole("switch", { name: "Remove tracking codes from links" })) },
        {
          say: "Turn it on, and a link that takes you to another site loses those codes before the page loads.",
          do: async (page, kit) => {
            const sw = mac(page).getByRole("switch", { name: "Remove tracking codes from links" });
            await kit.tap(sw);
            await kit.until("the switch is on", async () => (await sw.getAttribute("aria-checked")) === "true");
          },
        },
        { say: "Links within one site keep their codes, and so do sites where you paused protection." },
        { say: "Each room can choose for itself, and a strict room always removes them." },
      ],
    },
    {
      beats: [
        { say: "ro's list holds 33 names, such as gclid, fbclid and mkt_tok, and every name that starts with utm_." },
        { say: "A name that is not on the list, such as id, stays, and so does the rest of the link." },
      ],
    },
    {
      pictures: ["ro-tab-menu"],
      sources: [SOURCES.RO_COPY],
      beats: [
        {
          say: "To copy a link without its codes, right-click a tab, and choose Copy Link.",
          do: async (page, kit) => {
            await showPicture(page, "ro-tab-menu");
            const tab = pictureDesk(page).getByText("news.example", { exact: true }).first();
            await kit.see(tab);
            await tab.click({ button: "right" });
            await kit.tap(pictureDesk(page).getByRole("menuitem", { name: "Copy Link", exact: true }));
          },
        },
        { say: "The copy keeps id=7, and leaves out utm_source and fbclid.", do: async (page, kit) => kit.see(pictureDesk(page).getByRole("status"), "story?id=7") },
        { say: "When codes were left out, the same menu also offers Copy Link with Tracking Codes, which keeps them." },
        { say: "Copy Link in the Edit menu, Shift-Command-C, also leaves them out." },
        { say: "Copy Link in a page's own right-click menu belongs to WebKit, and keeps the codes." },
      ],
    },
  ],
});
