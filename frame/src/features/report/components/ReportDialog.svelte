<!--
  The Mac's report sheet, opened from Help. It reads, on this device, what
  may be added (the device facts, the crash note) each time it opens, and
  keeps nothing when it closes. ro sends nothing: "Open GitHub" opens a tab
  at the address the person has just read.
-->
<script lang="ts">
  import { holdChromeModal } from "$domain/surface";
  import { commands } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import { deviceText } from "../lib/report";
  import * as request from "../lib/request.svelte";
  import ReportForm from "./ReportForm.svelte";

  let kind = $derived(request.pending());
  let dialog = $state<HTMLDialogElement>();
  let opener: HTMLElement | null = null;
  let device = $state<string | null | undefined>(undefined);
  let crash = $state<string | null>(null);
  const uid = $props.id();

  // Pages leave the screen while it is open, or they would cover it.
  $effect(() => {
    if (kind) return holdChromeModal();
  });

  // Read fresh each time it opens, and let go when it closes.
  $effect(() => {
    if (!kind) return;
    let live = true;
    void commands.reportDevice().then(
      (facts) => {
        if (live) device = facts ? deviceText(facts) : null;
      },
      () => {
        if (live) device = null;
      },
    );
    void commands.reportCrashNote().then(
      (note) => {
        if (live) crash = note;
      },
      () => {},
    );
    return () => {
      live = false;
      device = undefined;
      crash = null;
    };
  });

  // The platform's own modal: the window behind goes inert, Tab stays inside,
  // Escape cancels. The caret starts in the first answer; focus goes back
  // to what had it.
  $effect(() => {
    if (!dialog) return;
    if (kind && !dialog.open) {
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      dialog.showModal();
      dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    } else if (!kind && dialog.open) dialog.close();
  });

  function closed() {
    // close() queues its event; the sheet may already be open again.
    if (!dialog?.isConnected || dialog.open) return;
    request.close();
    if (opener?.isConnected) opener.focus();
    opener = null;
  }

  function open(url: string) {
    request.close();
    void commands.browserOpenUrl(url, true).catch(() => null);
  }
</script>

<dialog
  bind:this={dialog}
  class="report-dialog"
  aria-labelledby={`${uid}-title`}
  onclose={closed}
  oncancel={(event) => {
    event.preventDefault();
    request.close();
  }}
>
  {#if kind}
    {#key kind}
      <h2 id={`${uid}-title`}>
        {kind === "fault" ? m.report_fault_title() : m.report_feature_title()}
      </h2>
      <ReportForm {kind} {device} {crash} onopen={open} oncancel={request.close} />
    {/key}
  {/if}
</dialog>

<style>
  .report-dialog {
    box-sizing: border-box;
    inline-size: min(560px, calc(100vw - 48px));
    max-block-size: calc(100vh - 48px);
    margin: auto;
    padding: 26px;
    overflow-y: auto;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-card);
    color: var(--color-text);
    background: var(--color-raised);
    box-shadow: var(--shadow-overlay);
  }

  .report-dialog[open] {
    animation: interface-fade var(--motion-base) var(--ease-out);
  }

  h2 {
    margin: 0 0 20px;
    font-size: 20px;
    font-weight: 550;
    line-height: 1.3;
    letter-spacing: -0.02em;
  }

  @media (prefers-reduced-motion: reduce) {
    .report-dialog[open] {
      animation: none;
    }
  }
</style>
