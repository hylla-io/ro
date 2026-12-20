import { describe, expect, it } from "vitest";
import type { Tab } from "../ipc";
import { isPreviewUrl, keptPreviews, withPreview } from "../model/previews";

const tab = (id: string, extra: Partial<Tab> = {}): Tab => ({
  id,
  url: "https://example.com/",
  title: "Example",
  loading: false,
  progress: 1,
  canGoBack: false,
  canGoForward: false,
  private: false,
  ...extra,
});

const JPEG = "data:image/jpeg;base64,/9j/4AAQ";

describe("tab previews", () => {
  it.each([
    ["a JPEG data URL", JPEG, true],
    ["another image type", "data:image/svg+xml;base64,PHN2Zz4=", false],
    ["a remote address", "https://example.com/shot.jpg", false],
    ["text after the data", `${JPEG}"><script>`, false],
    ["far too large", `data:image/jpeg;base64,${"A".repeat(400_000)}`, false],
    ["no value", null, false],
  ])("%s is drawn: %s", (_name, value, drawn) => {
    expect(isPreviewUrl(value)).toBe(drawn);
  });

  it("keeps a new picture for an open tab and drops it when native says none", () => {
    const tabs = [tab("t1"), tab("t2")];
    const shown = withPreview({}, { id: "t1", image: JPEG }, tabs);
    expect(shown).toEqual({ t1: JPEG });
    expect(withPreview(shown, { id: "t1" }, tabs)).toEqual({});
  });

  it("never keeps a picture for a private tab or a tab that is gone", () => {
    const tabs = [tab("t1", { private: true })];
    expect(withPreview({}, { id: "t1", image: JPEG }, tabs)).toEqual({});
    expect(withPreview({}, { id: "gone", image: JPEG }, tabs)).toEqual({});
    expect(withPreview({}, { id: "t1", image: "https://x/y.jpg" }, [tab("t1")])).toEqual({});
  });

  it("forgets the pictures of tabs that closed or turned private", () => {
    const held = { t1: JPEG, t2: JPEG, t3: JPEG };
    expect(keptPreviews(held, [tab("t1"), tab("t3", { private: true })])).toEqual({ t1: JPEG });
  });
});
