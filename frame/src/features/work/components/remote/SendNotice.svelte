<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { agentRuns, doubtText, fixesOf, notSentText, type Fix } from "$domain/agent-runs";
  import Button from "$shared/ui/Button";
  import * as m from "$shared/i18n/messages";
  import type { RemoteAsk } from "../../lib/remote-ask.svelte";

  let {
    remote,
    onhere,
    onsend,
    onshow,
    onsettings,
    onroom,
    onlost,
  }: {
    remote: RemoteAsk;
    /** Runs the request on this computer, this once. */
    onhere: () => void;
    onsend: () => void;
    /** Shows a run that is in the list. */
    onshow: (run: string) => void;
    onsettings: () => void;
    onroom: () => void;
    /** The button that had the focus went by itself: the focus needs a place. */
    onlost: () => void;
  } = $props();

  const reason = $derived(
    remote.failed ?? (remote.writing || remote.picked ? remote.blocked : null),
  );
  const line = $derived.by(() => {
    const name = remote.name;
    // Whichever computer is picked since: it is still being asked, or may have it.
    if (remote.asking) return m.agent_run_sending({ name });
    if (remote.failed === "unknown") return notSentText("unknown", name);
    if (!remote.away) return "";
    if (reason) return notSentText(reason, name, !remote.failed);
    if (!remote.writing) return "";
    const about = m.agent_run_about({ name });
    return remote.doubt ? `${about} ${doubtText(remote.doubt, name)}` : about;
  });
  /** The run that asked for the same, when the list still has it. */
  const same = $derived(
    reason && reason !== "unknown"
      ? agentRuns.runs.find((run) => run.run === reason.run)
      : undefined,
  );
  const DO: Record<Fix, { label: () => string; act: () => void }> = {
    retry: { label: m.surface_retry, act: () => onsend() },
    show: { label: m.agent_run_show_it, act: () => same && onshow(same.run) },
    settings: { label: m.settings_title, act: () => onsettings() },
    room: { label: m.native_edit_space_more, act: () => onroom() },
    here: { label: m.agent_run_run_here, act: () => onhere() },
  };
  const fixes = $derived.by(() => {
    if (!remote.away || remote.asking || !reason) return [];
    return fixesOf(reason).filter((fix) => {
      if (fix === "show") return !!same;
      // Before it was sent there is nothing to try again: Send does it.
      if (fix === "retry") return !!remote.failed;
      return fix !== "here" || remote.writing;
    });
  });

  // What stood in the way can clear by itself, and its button goes, or the whole
  // notice. WebKit then drops the focus without a word, so the button is kept here.
  let held: Element | null = null;
  function keepFocus() {
    const button = held;
    if (!button) return;
    void tick().then(() => {
      if (!button.isConnected && document.activeElement === document.body) onlost();
    });
  }
  $effect.pre(() => {
    void fixes;
    keepFocus();
  });
  onDestroy(keepFocus);
</script>

<div class={["send-notice", { quiet: !line }]}>
  <!-- Always here, so what comes is heard. -->
  <p role="status">{line}</p>
  {#if fixes.length}
    <div
      class="fixes"
      onfocusin={(event) => (held = event.target as Element)}
      onfocusout={() => (held = null)}
    >
      {#each fixes as fix (fix)}
        <Button size="compact" onclick={DO[fix].act}>{DO[fix].label()}</Button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .send-notice {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 14px 12px;
    border-radius: var(--radius-card);
    background: var(--color-surface);
    box-shadow:
      inset 0 0 0 1px var(--color-border),
      var(--shadow-card);
  }

  .quiet {
    padding: 0;
    box-shadow: none;
  }

  p {
    margin: 0;
    color: var(--color-text);
    font-size: var(--text-label);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  .fixes {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
