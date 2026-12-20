import type { Tab, TabPreview } from "../ipc";

/** Native's capture is a small JPEG; anything larger than this is refused. */
const MAX_PREVIEW_CHARS = 400_000;
const PREFIX = "data:image/jpeg;base64,";

/** Whether native's answer is a preview the chrome draws: a bounded JPEG `data:` URL. */
export function isPreviewUrl(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length <= MAX_PREVIEW_CHARS &&
    value.startsWith(PREFIX) &&
    /^[A-Za-z0-9+/]+={0,2}$/u.test(value.slice(PREFIX.length))
  );
}

/**
 * The previews held after native's word on one tab: its new picture, or none.
 * Never kept for a tab that is private or gone, whatever native sends.
 */
export function withPreview(
  held: Readonly<Record<string, string>>,
  preview: TabPreview,
  tabs: readonly Tab[],
): Record<string, string> {
  const next = { ...held };
  const tab = tabs.find((each) => each.id === preview.id);
  if (tab && !tab.private && isPreviewUrl(preview.image)) next[preview.id] = preview.image;
  else delete next[preview.id];
  return next;
}

/** The previews of the tabs still open and not private. */
export function keptPreviews(
  held: Readonly<Record<string, string>>,
  tabs: readonly Tab[],
): Record<string, string> {
  const next: Record<string, string> = {};
  for (const tab of tabs) {
    const image = held[tab.id];
    if (image && !tab.private) next[tab.id] = image;
  }
  return next;
}
