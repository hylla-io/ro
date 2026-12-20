export { default as SidebarBody } from "./components/SidebarBody.svelte";
export { default as TabList } from "./components/TabList.svelte";
export { default as TabRail } from "./components/TabRail.svelte";
export const loadTabCapacityState = () => import("./components/TabCapacityState.svelte");
export const loadNavigationError = () => import("./components/NavigationError.svelte");
/** The question before a page reloads in other sign-ins. */
export const loadStoreAsk = () => import("./components/StoreAskDialog.svelte");
export { sidebarTree } from "./lib/sidebar-model";
export * as selectionGlide from "./lib/selection-glide";
export { applySpaceTheme, spaceThemeValues } from "./lib/space-theme";
// Applets wear a space's marks and are edited with the space picker.
export { default as SpaceGlyph } from "./components/SpaceGlyph.svelte";
export const loadSpaceLookFields = () => import("./components/SpaceLookFields.svelte");
export { firstGrapheme } from "./lib/space-look";
