/**
 * Playwright's types, from the frame's own copy: the one Playwright this repository pins. The tutorials add no copy of
 * their own; the runner loads the same package from frame/node_modules, and tutorials/tsconfig.json points the
 * name there for the type check. A type-only import: node erases it, so nothing is loaded from here at run time.
 */
export type { Browser, BrowserContext, FrameLocator, Locator, Page } from "playwright";
