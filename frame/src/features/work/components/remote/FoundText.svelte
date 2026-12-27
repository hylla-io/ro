<script lang="ts">
  import { agentRuns, notSentText } from "$domain/agent-runs";
  import type { RunReason } from "$shared/ipc/bindings";
  import Button from "$shared/ui/Button";
  import * as m from "$shared/i18n/messages";

  /*
   * What the other computer found. It comes from web pages and a model, so it is
   * one text node and nothing else: no markup, no link, no picture, and no way
   * from here into a request.
   */
  let { run, name }: { run: string; name: string } = $props();

  let text = $state.raw<string | null>(null);
  let problem = $state.raw<RunReason | "unknown" | null>(null);
  let copied = $state(false);

  $effect(() => {
    let gone = false;
    text = null;
    problem = null;
    copied = false;
    void agentRuns.result(run).then((result) => {
      if (gone) return;
      text = result?.text ?? null;
      if (text === null) problem = result?.problem ?? "unknown";
    });
    return () => {
      gone = true;
    };
  });

  async function copy() {
    if (text === null) return;
    copied = await navigator.clipboard.writeText(text).then(
      () => true,
      () => false,
    );
  }
</script>

{#if text !== null}
  <p class="note">{m.agent_run_found_note()}</p>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (a long text scrolls by the keys) -->
  <div
    class="found"
    dir="auto"
    tabindex="0"
    role="region"
    aria-label={m.agent_run_result_label({ name })}
  >
    {text}
  </div>
  <div class="copy">
    <Button size="compact" variant="primary" onclick={() => void copy()}>
      {m.work_answer_copy()}
    </Button>
    <span role="status">{copied ? m.work_answer_copied() : ""}</span>
  </div>
{:else if problem}
  <p class="note">
    {problem === "unknown" ? m.surface_render_failed() : notSentText(problem, name, true)}
  </p>
{:else}
  <p class="note">{m.surface_loading()}</p>
{/if}

<style>
  .note {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .found {
    box-sizing: border-box;
    max-block-size: 320px;
    padding: 12px 14px;
    overflow: auto;
    border-radius: var(--radius-control);
    background: var(--color-fill);
    color: var(--color-text);
    font-size: var(--text-body);
    line-height: 1.55;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    user-select: text;
  }

  .found:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .copy {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  @media (forced-colors: active) {
    .found {
      border: 1px solid CanvasText;
    }
  }
</style>
