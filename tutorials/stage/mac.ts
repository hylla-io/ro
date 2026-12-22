/**
 * ro's Settings window on the Mac, as the frame's own look bench lays it out (SettingsLookStage): the real navigation
 * and the real Settings, opened at Sync, on the fake native side in mac-bindings.ts. Runs in the browser.
 */
import "$styles/global.css";
import { flushSync, mount } from "svelte";
import Settings from "$features/settings/components/Settings.svelte";
import SettingsNavigation from "$features/settings/components/SettingsNavigation.svelte";
import * as settings from "$features/settings/lib/settings-state.svelte";

const root = document.documentElement;
root.dataset.theme = "light";
settings.select("sync");
mount(SettingsNavigation, { target: document.getElementById("side")! });
mount(Settings, { target: document.getElementById("page")! });
flushSync();
root.dataset.ready = "1";
