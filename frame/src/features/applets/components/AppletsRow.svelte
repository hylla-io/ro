<script lang="ts">
  import { tick } from "svelte";
  import { PencilEdit02Icon } from "@hugeicons/core-free-icons";
  import { IS_MAC } from "$shared/platform";
  import Icon from "$shared/ui/Icon";
  import * as stage from "../lib/stage.svelte";
  import { appletCopy } from "../lib/copy";
  import AppletMark from "./AppletMark.svelte";
  // The "where to open" choice and the icon picker load the first time
  // they are asked for.
  const loadChoice = () => import("./AppletChoice.svelte");
  const loadEditor = () => import("./AppletLookEditor.svelte");

  /*
   * The applets, a section of their own under the spaces: each opens over
   * the whole window, like a space that takes the screen. Each wears a mark
   * as a space does, and its pencil (or a secondary click) opens the space
   * picker for it. While applets stand beside the page,
   * another one asks where to open: beside the page too (when the window
   * has room for one more pane) or over the whole window. Nothing shows
   * until one is added in Settings › Applets.
   */
  const applets = $derived(IS_MAC ? stage.list() : []);
  /** The applet whose "where to open" choice is out. */
  let choosing = $state<string | null>(null);
  let asker: HTMLElement | null = null;

  /** The applet whose icon picker is out. */
  let editing = $state<string | null>(null);
  let list = $state<HTMLElement>();

  const choiceId = (name: string) => `applet-choice-${name}`;
  const editorId = (name: string) => `applet-look-${name}`;
  const headingId = "applets-heading";

  $effect(() => {
    // The picker goes with its applet.
    if (editing !== null && !applets.some((applet) => applet.name === editing)) editing = null;
  });

  function edit(name: string) {
    choosing = null;
    editing = editing === name ? null : name;
  }

  async function edited(name: string) {
    editing = null;
    void stage.refresh();
    await tick();
    list?.querySelector<HTMLElement>(`[data-applet-edit="${name}"]`)?.focus();
  }
  const asks = (name: string) => stage.besidePages() && !stage.isShown(name);

  $effect(() => {
    // The choice goes when its question does: the panes closed, or it opened.
    if (choosing !== null && !asks(choosing)) choosing = null;
  });

  function pick(name: string, from: HTMLElement) {
    if (stage.besidePages() && stage.isShown(name)) return;
    if (!asks(name)) {
      void stage.open(name, { from });
      return;
    }
    asker = from;
    editing = null;
    choosing = choosing === name ? null : name;
  }

  function dismiss() {
    choosing = null;
    asker?.focus();
  }

  function openAs(name: string, beside: boolean) {
    const from = asker ?? undefined;
    const edge = beside ? (stage.offers()[0] ?? null) : null;
    choosing = null;
    void stage.open(name, { from, beside: edge });
  }
</script>

{#if applets.length > 0}
  <nav class="applets" aria-labelledby={headingId}>
    <h2 class="applets-head" id={headingId}>{appletCopy.group}</h2>
    <ul role="list" bind:this={list}>
      {#each applets as applet (applet.name)}
        <li>
          <div class="applet-row">
            <button
              type="button"
              class="applet"
              aria-label={appletCopy.open(applet.name)}
              aria-current={stage.isShown(applet.name) ? "page" : undefined}
              aria-expanded={asks(applet.name) ? choosing === applet.name : undefined}
              aria-controls={choosing === applet.name ? choiceId(applet.name) : undefined}
              title={applet.ready ? undefined : appletCopy.notReady(applet.name)}
              onclick={(event) => pick(applet.name, event.currentTarget)}
              oncontextmenu={(event) => {
                event.preventDefault();
                edit(applet.name);
              }}
            >
              <AppletMark name={applet.name} look={applet.look} />
              <span class="applet-label">{applet.name}</span>
            </button>
            <button
              type="button"
              class="applet-edit"
              data-applet-edit={applet.name}
              title={appletCopy.edit(applet.name)}
              aria-label={appletCopy.edit(applet.name)}
              aria-expanded={editing === applet.name}
              aria-controls={editing === applet.name ? editorId(applet.name) : undefined}
              onclick={() => edit(applet.name)}
            >
              <Icon icon={PencilEdit02Icon} size={13} />
            </button>
          </div>
          {#if choosing === applet.name}
            {#await loadChoice() then { default: AppletChoice }}
              <AppletChoice
                id={choiceId(applet.name)}
                name={applet.name}
                beside={stage.offers().length > 0}
                onpick={(beside) => openAs(applet.name, beside)}
                ondismiss={dismiss}
              />
            {/await}
          {/if}
          {#if editing === applet.name}
            {#await loadEditor() then { default: AppletLookEditor }}
              <AppletLookEditor
                id={editorId(applet.name)}
                name={applet.name}
                look={applet.look}
                onsaved={() => void stage.refresh()}
                onclose={() => void edited(applet.name)}
              />
            {/await}
          {/if}
        </li>
      {/each}
    </ul>
    <p class="applet-notice" role="status">{stage.lastNotice()}</p>
  </nav>
{/if}

<style>
  .applets {
    flex: none;
    padding-inline: var(--sidebar-inset);
    padding-block: 2px 4px;
  }

  .applets-head {
    margin: 0;
    padding: 6px 8px 2px;
    color: var(--color-faint);
    font-size: var(--text-caption);
    font-weight: 550;
    letter-spacing: 0.01em;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: var(--sidebar-row-gap);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .applet {
    display: flex;
    align-items: center;
    gap: 10px;
    inline-size: 100%;
    min-inline-size: 0;
    block-size: var(--row-sidebar);
    padding-inline: 8px 32px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-label-secondary);
    font: inherit;
    font-size: var(--sidebar-row-text);
    font-weight: var(--sidebar-row-weight);
    text-align: start;
    cursor: default;
    outline: none;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out);
  }

  .applet:hover,
  .applet:focus-visible {
    background: var(--row-hover);
    color: var(--color-text);
  }

  .applet:focus-visible {
    box-shadow: var(--row-rim);
  }

  .applet-row {
    position: relative;
  }

  /* The pencil comes on approach, as a space's does in the switcher. */
  .applet-edit {
    position: absolute;
    inset-block: 0;
    inset-inline-end: 4px;
    margin-block: auto;
    display: grid;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-control-compact);
    background: transparent;
    color: var(--color-muted);
    opacity: 0;
    place-items: center;
    transition:
      opacity var(--motion-fast) var(--ease-out),
      background-color var(--motion-instant) var(--ease-out);
  }

  .applet-edit:hover,
  .applet-edit:focus-visible {
    outline: none;
    background: var(--row-pressed);
    color: var(--color-text);
  }

  .applet-row:is(:hover, :focus-within) .applet-edit,
  .applet-edit[aria-expanded="true"] {
    opacity: 1;
  }

  .applet-label {
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .applet-notice {
    margin: 0;
    padding-inline: 8px;
    color: var(--color-muted);
    font-size: 12px;
  }

  .applet-notice:empty {
    display: none;
  }

  @media (forced-colors: active) {
    .applet:focus-visible,
    .applet-edit:focus-visible {
      outline: 2px solid Highlight;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .applet,
    .applet-edit {
      transition: none;
    }
  }
</style>
