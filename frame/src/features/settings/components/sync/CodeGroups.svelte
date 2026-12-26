<script lang="ts">
  import { onDestroy } from "svelte";
  import { commands, type SyncCodeCopy } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";

  let {
    groups,
    next = null,
  }: {
    groups: string[];
    /** The id of a code to come; without it, the code this computer holds. */
    next?: string | null;
  } = $props();

  let copied = $state.raw<SyncCodeCopy | null>(null);
  let gone = false;

  onDestroy(() => (gone = true));

  async function copy() {
    copied = null;
    // Rust copies it: the page's own copy would go to other devices too.
    const done = await commands.syncCodeCopy(next).catch((): SyncCodeCopy => ({ kind: "failed" }));
    if (!gone) copied = done;
  }
</script>

<!-- Safari takes a list without markers for no list: the role says it is one. -->
<ol class="groups" role="list" aria-label={m.sync_recovery_title()}>
  {#each groups as group, at (at)}
    <li
      aria-label={m.sync_recovery_group({
        number: at + 1,
        total: groups.length,
        characters: [...group].join(" "),
      })}
    >
      <span aria-hidden="true">{group}</span>
    </li>
  {/each}
</ol>
<div class="copy">
  <Button size="compact" onclick={() => void copy()}>{m.sync_recovery_copy()}</Button>
  <p role="status">
    {copied?.kind === "copied"
      ? m.sync_recovery_copied({ minutes: Math.round(copied.clears_in_secs / 60) })
      : copied
        ? m.sync_recovery_copy_failed()
        : ""}
  </p>
</div>

<style>
  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(5rem, 1fr));
    gap: 10px 12px;
    margin: 18px 0 14px;
    padding: 0;
    color: var(--color-text);
    font-family: var(--font-mono);
    font-size: 1.5rem;
    font-weight: 600;
    line-height: 1.3;
    letter-spacing: 0.06em;
    list-style: none;

    /* A copy by hand would go to other devices: Copy does not. */
    /* stylelint-disable-next-line property-no-vendor-prefix */
    -webkit-user-select: none;
    user-select: none;
  }

  .copy {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-block-end: 12px;
  }

  .copy p {
    margin: 0;
    font-size: var(--text-body);
    line-height: 1.5;
  }
</style>
