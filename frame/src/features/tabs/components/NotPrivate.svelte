<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type { TabFailure, TabView } from "$shared/ipc/bindings";
  import { commands } from "$shared/ipc/bindings";
  import { settle } from "$domain/operations";
  import Button from "$shared/ui/Button";

  /*
   * ro's own notice in place of a page without https, where the tab's room
   * warns first. It says why in one sentence. "Go back" has the focus when
   * the notice opens, so Return or Space leaves; "Open anyway" allows the
   * host in this room until ro quits. The address shown is sent back, so
   * only this notice can be lifted. Focus moves once, with no motion.
   */
  let { tab, failure }: { tab: TabView; failure: TabFailure } = $props();
  const uid = $props.id();
  let back = $state<HTMLButtonElement>();
  let acting = $state(false);
  let actionFailed = $state(false);

  let host = $derived.by(() => {
    try {
      return new URL(failure.url).host || failure.url;
    } catch {
      return failure.url;
    }
  });

  $effect(() => {
    back?.focus();
  });

  async function act(admission: () => ReturnType<typeof commands.tabsLeaveBlockedPage>) {
    if (acting) return;
    acting = true;
    actionFailed = false;
    const result = await settle(admission()).catch(() => null);
    acting = false;
    actionFailed = result === null || result.outcome === "rejected" || result.outcome === "failed";
  }

  const goBack = () => act(() => commands.tabsLeaveBlockedPage(tab.id));
  const openAnyway = () => act(() => commands.tabsContinuePastBlock(tab.id, failure.url));
</script>

<section
  class="not-private"
  aria-labelledby={`${uid}-title`}
  data-ro-not-private-tab={tab.id}
  data-ro-not-private-url={failure.url}
>
  <h1 id={`${uid}-title`}>{m.navigation_not_private_title()}</h1>
  <p id={`${uid}-body`}>{m.navigation_not_private_body()}</p>
  <p class="host">{host}</p>
  <div class="actions">
    <Button
      bind:ref={back}
      variant="primary"
      pending={acting}
      aria-describedby={`${uid}-body`}
      onclick={goBack}
    >
      {m.navigation_blocked_go_back()}
    </Button>
    <Button variant="ghost" disabled={acting} aria-describedby={`${uid}-open`} onclick={openAnyway}>
      {m.navigation_not_private_open()}
    </Button>
  </div>
  <p id={`${uid}-open`} class="help">{m.navigation_not_private_open_help({ host })}</p>
  {#if actionFailed}<p class="action-failed" role="alert">
      {m.navigation_blocked_action_failed()}
    </p>{/if}
</section>

<style>
  .not-private {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: 12px;
    block-size: 100%;
    padding: 24px;
    text-align: center;
  }

  h1 {
    margin: 0;
    max-inline-size: 48ch;
    color: var(--color-text);
    font-size: var(--text-title);
    font-weight: 500;
  }

  p {
    margin: 0;
    max-inline-size: 40ch;
    color: var(--color-muted);
    font-size: var(--text-body);
  }

  .host {
    overflow-wrap: anywhere;
    color: var(--color-text);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }

  .help {
    font-size: var(--text-caption);
  }

  .action-failed {
    color: var(--color-danger);
  }
</style>
