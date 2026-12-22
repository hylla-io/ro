/**
 * ro on the iPhone, as its component tests mount it: the real chrome (MobileApp) on the in-memory stand-in for the
 * native side that the frame already has (frame/src/app/mobile/mock.ts), bars shown. Two things are added for the
 * stage, both outside the app: the Mac's names are the made-up ones, and the phone talks to the Mac's fake over the
 * stage's bus (a link opened, the six digits asked, the approval, a sync). Runs in the browser.
 */
import { mount } from "svelte";
import "$app/mobile/mobile.css";
import { MobileController } from "$app/mobile/controller.svelte";
import { createMockTransport } from "$app/mobile/mock";
import type { PageLayout, State, Transport } from "$app/mobile/ipc";

type SyncStatus = State["sync"];
import MobileApp from "$app/mobile/MobileApp.svelte";
import { LINK, listen, NAMES, send } from "./bus.ts";

/**
 * The stand-in calls the Mac "MacBook Pro" and gives the phone no name of its own; the tutorial's Mac is my-mac (a
 * pairing names it by its address), and the phone is my-iphone, the name the Mac lists it by.
 */
function renamedSync(sync: SyncStatus): SyncStatus {
  const out = { ...sync };
  if (out.macName === "MacBook Pro") out.macName = NAMES.mac;
  if (out.pairing) out.pairing = { ...out.pairing, macName: NAMES.macHost };
  return out;
}

/** A whole state, or the sync status a command such as sync_now answers with, under the tutorial's names. */
function renamed<T>(value: T): T {
  if (value === null || typeof value !== "object") return value;
  if ("sync" in value && typeof value.sync === "object" && value.sync !== null) {
    const state = value as unknown as State;
    return { ...state, sync: renamedSync(state.sync), deviceName: state.deviceName ?? NAMES.phone } as T;
  }
  if ("paired" in value) return renamedSync(value as unknown as SyncStatus) as T;
  return value;
}

/**
 * Where native would draw the page: a plain box with a made-up site name and grey lines, placed where the chrome says,
 * hidden while a sheet covers it (as the frame's own browser preview does).
 */
const stand = document.createElement("div");
stand.setAttribute("aria-hidden", "true");
Object.assign(stand.style, { position: "fixed", zIndex: "50", display: "none", padding: "24px 20px", overflow: "hidden", background: "#fff", color: "#1c1f24", font: "16px/1.5 -apple-system, system-ui, sans-serif" });
document.body.append(stand);
let layout: PageLayout | null = null;
let title: string | null = null;
function paint(): void {
  const shown = layout !== null && !layout.overlay && title !== null;
  stand.style.display = shown ? "block" : "none";
  if (!shown || layout === null) return;
  Object.assign(stand.style, { top: layout.top + "px", right: layout.right + "px", bottom: layout.bottom + "px", left: layout.left + "px" });
  const lines = Array.from({ length: 12 }, (_, at) => '<div style="height:12px;margin:14px 0;border-radius:6px;background:#e4e6ea;width:' + (92 - ((at * 37) % 45)) + '%"></div>').join("");
  stand.innerHTML = '<div style="font-weight:700;font-size:24px;line-height:1.2"></div>' + lines;
  // A made-up name stands for the page: the stand-in's own tabs carry real sites' titles.
  stand.firstElementChild!.textContent = "news.example";
}

const paired = new URLSearchParams(location.search).has("paired");
const mock = createMockTransport({
  paired,
  onLayout: (next) => {
    layout = next;
    paint();
  },
});
{
  const first = mock.snapshot();
  title = first.tabs.find((tab) => tab.id === first.activeId)?.title ?? null;
}
void mock.onState((state) => {
  title = state.tabs.find((tab) => tab.id === state.activeId)?.title ?? null;
  paint();
});
const transport: Transport = {
  ...mock,
  async invoke(command, args) {
    const reply = await mock.invoke(command, args);
    if (command === "sync_pair") send({ kind: "phone-asks" });
    if (command === "sync_now") send({ kind: "phone-synced" });
    return renamed(reply);
  },
  onState(handler) {
    return mock.onState((state) => handler(renamed(state)));
  },
} as Transport;

listen((message) => {
  if (message.kind === "open-link") void transport.invoke("sync_pair", { link: LINK });
  if (message.kind === "mac-approved") mock.approve();
});

const root = document.documentElement;
root.dataset.platform = "ios";
root.dataset.theme = "light";
const app = new MobileController(transport);
await app.start();
await app.setNavigation(true);
mount(MobileApp, { target: document.getElementById("root")!, props: { app, transport } });
(window as unknown as { __tutPhone: unknown }).__tutPhone = { app, transport: mock };
root.dataset.ready = "1";
