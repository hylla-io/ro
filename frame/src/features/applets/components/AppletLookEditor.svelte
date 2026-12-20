<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { commands, type AppletLook, type SpaceIconView } from "$shared/ipc/bindings";
  import { loadSpaceLookFields } from "$features/tabs";
  import { appletCopy } from "../lib/copy";
  import { lookOf } from "../lib/look";
  import * as stage from "../lib/stage.svelte";

  /*
   * The icon of an applet on this Mac, picked with the space picker. Each
   * pick is kept at once; native says whether it was. The empty choice
   * goes back to the applet's own icon. Escape puts back what was there
   * when the editor opened.
   */
  let {
    id,
    name,
    look,
    onsaved,
    onclose,
  }: {
    id: string;
    name: string;
    look: AppletLook | null | undefined;
    /** A pick was kept: the list is read again. */
    onsaved: () => void;
    /** `done` when the person finished here rather than stepping back. */
    onclose: (done: boolean) => void;
  } = $props();

  const original = untrack(() => ({ icon: look?.icon ?? null, color: look?.color ?? 0 }));
  let icon = $state<SpaceIconView | null>(original.icon);
  let color = $state(original.color);
  let failure = $state<string | null>(null);
  let element = $state<HTMLElement>();
  let dirty = false;
  let sending = false;
  let again = false;
  let disposed = false;

  async function commit() {
    if (sending) {
      again = true;
      return;
    }
    sending = true;
    do {
      again = false;
      try {
        const answer = await commands.appletSetLook(name, lookOf(icon, color));
        failure = answer.kind === "done" ? null : answer.message;
      } catch {
        failure = appletCopy.refused(name, "try again");
      }
      if (!disposed && failure === null) onsaved();
    } while (again);
    sending = false;
    // Closed while a pick was still going (Escape or Done): the list is read
    // again here, as nothing else will, so the sidebar shows what was kept.
    if (disposed) void stage.refresh();
  }

  function change(apply: () => void) {
    apply();
    dirty = true;
    void commit();
  }

  function restore() {
    if (dirty) {
      icon = original.icon;
      color = original.color;
      void commit();
    }
    onclose(false);
  }

  /**
   * Whether a key is the editor's: pressed in it, or with nothing in focus
   * (WebKit does not focus a pressed button). A key in another layer, such
   * as the address bar or a dialog, is left to it.
   */
  function ours(target: EventTarget | null): boolean {
    if (target instanceof Node && element?.contains(target)) return true;
    return target === null || target === document.body || target === document.documentElement;
  }

  // Heard window-wide and first, since WebKit does not focus a pressed button.
  $effect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      if (!ours(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      restore();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  });

  onMount(() => {
    // The keyboard goes to the choice that holds now, once the picker is drawn.
    void loadSpaceLookFields()
      .then(() => tick())
      .then(() => {
        if (disposed) return;
        element?.querySelector<HTMLElement>('[role="radio"][aria-checked="true"]')?.focus();
      });
    return () => {
      disposed = true;
    };
  });
</script>

<div bind:this={element} {id} class="applet-look" role="group" aria-label={appletCopy.look(name)}>
  {#await loadSpaceLookFields() then { default: SpaceLookFields }}
    <SpaceLookFields
      {icon}
      {color}
      noneLabel={appletCopy.ownIcon}
      onicon={(next) => change(() => (icon = next))}
      oncolor={(hue) => change(() => (color = hue))}
    />
  {/await}
  {#if failure !== null}<p class="applet-look-error" role="alert">
      {appletCopy.lookFailed(failure)}
    </p>{/if}
  <div class="applet-look-actions">
    <button type="button" class="applet-look-done" onclick={() => onclose(true)}>
      {appletCopy.done}
    </button>
  </div>
</div>

<style>
  .applet-look {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-block: 4px;
    padding: 10px;
    border-radius: var(--radius-inset);
    background: var(--row-hover);
  }

  .applet-look-error {
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-label);
  }

  .applet-look-actions {
    display: flex;
    justify-content: flex-end;
  }

  .applet-look-done {
    min-block-size: 28px;
    padding-inline: 12px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-label);
    cursor: default;
  }

  .applet-look-done:hover,
  .applet-look-done:focus-visible {
    background: var(--row-active);
  }

  .applet-look-done:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
  }
</style>
