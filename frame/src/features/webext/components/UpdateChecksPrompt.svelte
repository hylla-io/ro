<script lang="ts">
  import { onMount } from "svelte";
  import { preferences } from "$domain/preferences";
  import { updateChecks, webext } from "$domain/webext";
  import Button from "$shared/ui/Button";
  import * as m from "$shared/i18n/messages";
  import PromptSheet from "./PromptSheet.svelte";

  let notNow = $state<HTMLButtonElement>();

  // The quiet answer has the focus, as in every prompt here: Enter on
  // arrival sends nothing to anyone.
  onMount(() => queueMicrotask(() => notNow?.focus()));

  // Asked once: either answer is kept, and the switch on the Extensions
  // page changes it later.
  function answer(allowed: boolean) {
    webext.settleUpdateAsk();
    void preferences.set(updateChecks.UPDATE_CHECKS, updateChecks.updateChecksAnswer(allowed));
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      answer(false);
    }
  }
</script>

<svelte:window {onkeydown} />

<PromptSheet labelledby="web-extension-updates-title" describedby="web-extension-updates-body">
  <h1 id="web-extension-updates-title">{m.webext_updates_ask_title()}</h1>
  <p id="web-extension-updates-body">{m.webext_updates_ask_body()}</p>
  <div class="actions">
    <Button bind:ref={notNow} variant="secondary" onclick={() => answer(false)}
      >{m.webext_updates_not_now()}</Button
    >
    <Button variant="primary" onclick={() => answer(true)}>{m.webext_updates_allow()}</Button>
  </div>
</PromptSheet>

<style>
  h1 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    line-height: 20px;
    color: var(--color-text);
  }

  p {
    margin: 8px 0 0;
    font-size: var(--text-label);
    line-height: 1.45;
    color: var(--color-label-secondary);
  }

  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-block-start: 16px;
  }
</style>
