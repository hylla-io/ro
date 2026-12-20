import { tick } from "svelte";
import {
  commands,
  type AppletEdge,
  type AppletStageView,
  type AppletSummary,
} from "$shared/ipc/bindings";
import { IS_MAC } from "$shared/platform";
import { appletCopy } from "./copy";
import { wholeRect } from "./rect";
import * as icons from "./icons.svelte";

/*
 * Which applets show, as the chrome draws them. Native owns the truth: the
 * applet views, the stage that takes pages off the screen or splits it, and
 * the stage kept for the next launch. The chrome asks to open, move and
 * close, and draws a band or bars only once native says the applets show.
 *
 * One applet can hold the whole window. Or up to three stand in panes at
 * the left, right or bottom edge around the pages; native says where each
 * pane, its divider and the pages stand after each layout that moves one
 * (`SIDE_EVENT`), and which edges have room for one more.
 */

/** How often the list is read again while nothing else asks for it. */
const REFRESH_MS = 30_000;
/** The UI command native sends whenever the last applet leaves the window. */
export const LEFT = "applet.left";
/** The UI command native sends when an applet is added or removed. */
export const CHANGED = "applet.changed";
/** The event native sends when the applets beside the pages move. */
export const SIDE_EVENT = "zephium:applet-side";
/** Applets beside the pages at once, at most (native's `MAX_PANES`). */
const MAX_PANES = 3;
/** The edges in the order an applet moves through them. */
const EDGES: readonly AppletEdge[] = ["left", "right", "bottom"];

type Mode = "whole" | "panes";

let applets = $state.raw<AppletSummary[]>([]);
/** The applets that show, in the order they came. */
let shown = $state.raw<string[]>([]);
let opening = $state<string | null>(null);
let notice = $state("");
/** How the applets that show stand; null while none shows. */
let mode = $state<Mode | null>(null);
/** The mode the applet being opened asks for. */
let openingMode = $state<Mode | null>(null);
/** Where native last laid the applets beside the pages out. */
let side = $state.raw<AppletStageView | null>(null);
let band: HTMLElement | null = null;
let returnTo: HTMLElement | null = null;
let fromPage = false;
/** What was in front when the applet opened: a change means the person wants pages. */
let front: { page: string | null; tab: string | null } | null = null;
let resumed = false;
let generation = 0;

export const list = () => applets;
/** The applets that show. */
export const shownApplets = () => shown;
/** The applet that holds the whole window, or the first that shows. */
export const shownApplet = () => shown[0] ?? null;
export const isShown = (name: string) => shown.includes(name);
export const openingApplet = () => opening;
/** An applet holds the window, or is about to: the rest of the chrome is inert. */
export const holdsWindow = () =>
  (opening !== null ? openingMode : shown.length > 0 ? mode : null) === "whole";
/** Applets stand beside the pages. */
export const besidePages = () =>
  shown.length > 0 && mode === "panes" && !(opening !== null && openingMode === "whole");
/** Where the applets beside the pages, their bars and dividers stand. */
export const sideView = () => (besidePages() ? side : null);
/**
 * The edges one more applet may stand at beside the pages now: none past
 * three, and none where native found no room.
 */
export const offers = (): AppletEdge[] => {
  const view = sideView();
  if (view === null || shown.length >= MAX_PANES) return [];
  return view.offers;
};
/** A short line for a live region: why the last open did not happen. */
export const lastNotice = () => notice;

/**
 * The edge after `edge` when an applet moves, among `allowed`: the edges
 * native found every pane still fits at. Null when there is none.
 */
export const nextEdge = (edge: AppletEdge, allowed: readonly AppletEdge[]): AppletEdge | null => {
  const from = EDGES.indexOf(edge);
  for (let step = 1; step < EDGES.length; step += 1) {
    const next = EDGES[(from + step) % EDGES.length]!;
    if (allowed.includes(next)) return next;
  }
  return null;
};

export async function refresh(): Promise<void> {
  if (!IS_MAC) return;
  const at = generation;
  let next: AppletSummary[];
  try {
    next = await commands.appletsList();
  } catch {
    return;
  }
  if (at !== generation) return;
  applets = next;
  void icons.follow(next);
  const again = next
    .filter((applet) => applet.resume)
    .sort((a, b) => (a.resume_at ?? 0) - (b.resume_at ?? 0));
  const startOver = !resumed && again.length > 0 && shown.length === 0 && opening === null;
  resumed = true;
  if (startOver) void resume(again);
}

/**
 * Opens the applets kept open at the last launch, the outermost pane first.
 * One that does not fit is passed over, and native keeps the stage as it
 * was, so it comes back in a larger window.
 */
async function resume(again: AppletSummary[]): Promise<void> {
  for (const applet of again) {
    await open(applet.name, { restoring: true, beside: applet.beside ?? null });
  }
}

/** The band tells where the applet starts: the bottom of the band. */
export function attachBand(element: HTMLElement | null): void {
  band = element;
}

function rect() {
  return wholeRect(
    band?.getBoundingClientRect().bottom ?? 0,
    window.innerWidth,
    window.innerHeight,
  );
}

const FALLBACK = { x: 0, y: 0, width: 1, height: 1 };

/**
 * Opens applet `name`: over the whole window under the band with no
 * `beside`, else in a pane at that edge of the pages. Focus goes into the
 * applet; where it was is kept for the way back. `from` is the control
 * that asked: WebKit leaves a clicked button unfocused, so the way back
 * lands on it when the keyboard was nowhere in particular. An applet that
 * shows already only moves, or stays where it is when no edge changes.
 */
export async function open(
  name: string,
  options: { restoring?: boolean; from?: HTMLElement; beside?: AppletEdge | null } = {},
): Promise<boolean> {
  if (opening !== null) return false;
  const edge = options.beside ?? null;
  const wanted: Mode = edge === null ? "whole" : "panes";
  if (shown.includes(name)) {
    if (wanted === "whole" ? mode === "whole" : edgeOf(name) === edge) return true;
  }
  // An applet not fetched yet still opens: native fetches its files with
  // the first page, or shows a page that says why it could not.
  if (shown.length === 0) {
    const active = document.activeElement;
    const somewhere = active instanceof HTMLElement && active !== document.body ? active : null;
    returnTo = options.restoring ? null : (somewhere ?? options.from ?? null);
    fromPage = !options.restoring && !document.hasFocus();
  }
  notice = "";
  opening = name;
  openingMode = wanted;
  // The band is drawn first so the applet can start right under it.
  await tick();
  const place = wanted === "whole" ? rect() : (rect() ?? FALLBACK);
  let done = false;
  try {
    const answer = place
      ? await commands.appletOpen(name, place, fromPage, edge, options.restoring === true)
      : { kind: "refused" as const, message: "there is no room in the window" };
    if (answer.kind === "done") {
      done = true;
      if (wanted === "whole") shown = [name];
      else if (mode !== "panes") shown = [name];
      else if (!shown.includes(name)) shown = [...shown, name];
      mode = wanted;
      if (wanted === "whole") side = null;
    } else {
      notice = appletCopy.refused(name, answer.message);
    }
  } catch {
    notice = appletCopy.refused(name, "try again");
  } finally {
    opening = null;
    openingMode = null;
  }
  if (!done && shown.length === 0) giveBackFocus();
  return done;
}

/** The edge applet `name` stands at beside the pages, as native last said. */
function edgeOf(name: string): AppletEdge | null {
  return side?.panes.find((pane) => pane.name === name)?.edge ?? null;
}

/** Moves applet `name` that shows to a pane at `edge` of the pages. */
export function showBeside(name: string, edge: AppletEdge): Promise<boolean> {
  return open(name, { beside: edge });
}

/** Gives applet `name` the whole window; the others leave. */
export function showWhole(name: string): Promise<boolean> {
  return open(name, { beside: null });
}

/**
 * Asks for the divider of applet `name`'s pane to stand with its middle
 * at `x`, `y`: native holds the share within bounds and lays every part out.
 */
export async function moveDivider(name: string, x: number, y: number): Promise<void> {
  if (!besidePages() || !Number.isFinite(x) || !Number.isFinite(y)) return;
  try {
    const answer = await commands.appletSetRect({ x, y, width: 0, height: 0 }, name);
    if (answer.kind === "beside" && answer.view !== null) side = answer.view;
  } catch {
    // Native's next place still comes as an event.
  }
}

/** Native says where the applets beside the pages stand, or that none does. */
function placed(view: AppletStageView | null): void {
  side = view;
}

/** What is in front now; a page or tab coming to the front leaves the applet. */
export function frontChanged(page: string | null, tab: string | null): void {
  if (shown.length === 0) {
    front = null;
    return;
  }
  if (mode === "panes") {
    // Beside the pages, tabs come and go beside the applets; a browser page
    // the chrome draws over the whole window still sends them away.
    front = { page, tab };
    if (page !== null) void leave();
    return;
  }
  if (front === null) {
    front = { page, tab };
    return;
  }
  if (front.page !== page || front.tab !== tab) {
    front = null;
    void leave();
  }
}

/** Back to the browser: native hides every applet and puts the pages back. */
export async function leave(): Promise<void> {
  if (shown.length === 0) return;
  try {
    await commands.appletLeave(null);
  } catch {
    // Native's `applet.left` still says when they are gone.
    return;
  }
  left();
}

/**
 * Closes applet `name` beside the pages; the others stay. The keyboard
 * goes to the next applet's bar, or back where it was when the last goes.
 */
export async function close(name: string): Promise<void> {
  if (!shown.includes(name)) return;
  if (shown.length === 1) {
    await leave();
    return;
  }
  let done: boolean;
  try {
    done = await commands.appletLeave(name);
  } catch {
    return;
  }
  if (!done) return;
  shown = shown.filter((other) => other !== name);
  if (side !== null) {
    side = {
      ...side,
      panes: side.panes.filter((pane) => pane.name !== name),
      order: side.order.filter((stop) => stop !== name),
    };
  }
}

/** Native says every applet left the window, by the band, the menu or a removal. */
export function left(): void {
  if (shown.length === 0 && opening === null) return;
  shown = [];
  mode = null;
  front = null;
  side = null;
  void tick().then(giveBackFocus);
}

function giveBackFocus() {
  const target = returnTo;
  returnTo = null;
  // A page takes the keyboard back natively; the chrome's own control here.
  if (!fromPage && target?.isConnected) target.focus();
}

/** Reads the list now, again every `REFRESH_MS`, and when the window comes back. */
export function watch(): () => void {
  void refresh();
  const timer = window.setInterval(() => void refresh(), REFRESH_MS);
  const again = () => void refresh();
  const moved = (event: Event) => placed((event as CustomEvent<AppletStageView | null>).detail);
  window.addEventListener("focus", again);
  window.addEventListener(SIDE_EVENT, moved);
  return () => {
    window.clearInterval(timer);
    window.removeEventListener("focus", again);
    window.removeEventListener(SIDE_EVENT, moved);
  };
}

/** Forgets everything: for a chrome that starts again, and tests. */
export function reset(): void {
  generation += 1;
  icons.reset();
  applets = [];
  shown = [];
  opening = null;
  openingMode = null;
  notice = "";
  band = null;
  returnTo = null;
  fromPage = false;
  front = null;
  resumed = false;
  mode = null;
  side = null;
}
