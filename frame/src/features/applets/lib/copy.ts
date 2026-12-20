import type { AppletEdge } from "$shared/ipc/bindings";

/*
 * Applets in the browser, in words. English only for now, like Settings ›
 * Applets: these move to the message catalogs when applets are translated.
 */
const sideWord = (edge: AppletEdge) => (edge === "bottom" ? "bottom" : `${edge} side`);

export const appletCopy = {
  group: "Applets",
  open: (name: string) => `Open ${name}`,
  opening: (name: string) => `Opening ${name}…`,
  notReady: (name: string) => `${name} is not on this Mac yet; opening it fetches it`,
  refused: (name: string, why: string) => `${name} did not open: ${why}`,
  band: (name: string) => `${name}, applet`,
  back: "Back to browser",
  backKeys: "Command Option B",
  beside: "Show beside the browser",
  besideLabel: (name: string) => `Show ${name} beside the browser`,
  sideBar: (name: string) => `${name}, applet beside the page`,
  whole: "Whole window",
  wholeLabel: (name: string) => `Show ${name} in the whole window`,
  moveText: (edge: AppletEdge) => (edge === "bottom" ? "Move down" : `Move ${edge}`),
  moveLabel: (name: string, edge: AppletEdge) => `Move ${name} to the ${sideWord(edge)}`,
  close: "Close",
  closeLabel: (name: string) => `Close ${name}`,
  switchKeys: "F6",
  switchHint: (name: string) =>
    `F6 moves the keyboard from ${name} to the next applet or the page; Shift F6 goes back`,
  divider: (name: string) => `Resize ${name} and page`,
  dividerValue: (name: string, share: number, edge: AppletEdge) =>
    edge === "left"
      ? `${name} ${share} percent, page ${100 - share} percent`
      : `page ${100 - share} percent, ${name} ${share} percent`,
  choose: (name: string) => `Where to open ${name}`,
  besidePage: "Beside the page",
  besidePageLabel: (name: string) => `Open ${name} beside the page`,
  wholeOpen: "Whole window",
  wholeOpenLabel: (name: string) => `Open ${name} in the whole window`,
  noRoom: "No room beside the page for another applet",
  cancel: "Cancel",
  edit: (name: string) => `Change the icon of ${name}`,
  look: (name: string) => `Icon of ${name}`,
  ownIcon: "Use the applet's own icon",
  lookFailed: (why: string) => `The icon was not kept: ${why}`,
  done: "Done",
};
