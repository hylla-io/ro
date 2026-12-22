<!--
  The Mac's report sheet, opened from Help, its key or the launcher. It reads, on this device, what
  may be added (the device facts, the crash note) each time it opens, and
  keeps nothing when it closes. ro sends nothing: "Open GitHub" opens a tab
  at the address the person has just read.
-->
<script lang="ts">
  import { holdChromeModal } from "$domain/surface";
  import { commands } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import type { DeviceFacts } from "../lib/report";
  import type { ReportWords } from "../lib/words";
  import * as request from "../lib/request.svelte";
  import ReportForm from "./ReportForm.svelte";

  let kind = $derived(request.pending());
  let dialog = $state<HTMLDialogElement>();
  let opener: HTMLElement | null = null;
  let device = $state<DeviceFacts | null | undefined>(undefined);
  let crash = $state<string | null>(null);
  const uid = $props.id();

  /** The form's words, from the Mac's translated catalog. */
  const words: ReportWords = {
    questions: {
      fault: [m.report_fault_happened(), m.report_fault_expected(), m.report_fault_again()],
      feature: [m.report_feature_want(), m.report_feature_why()],
    },
    titleLabel: m.report_title_label(),
    titleHint: m.report_title_hint(),
    titleMissing: m.report_title_missing(),
    evidence: m.report_evidence(),
    addDevice: m.report_add_device(),
    deviceText: m.report_device_text(),
    deviceReading: m.report_device_reading(),
    deviceUnavailable: m.report_device_unavailable(),
    addCrash: m.report_add_crash(),
    crashText: m.report_crash_text(),
    picture: m.report_picture(),
    pictureAdd: m.report_picture_add(),
    pictureHint: m.report_picture_hint(),
    pictureAlt: m.report_picture_alt(),
    pictureRemove: m.report_picture_remove(),
    pictureAdded: m.report_picture_added(),
    pictureRemoved: m.report_picture_removed(),
    pictureNote: m.report_picture_note(),
    pictureUnreadable: m.report_picture_unreadable(),
    pictureTooBig: m.report_picture_too_big(),
    preview: m.report_preview(),
    previewTitle: m.report_preview_title(),
    previewBody: m.report_preview_body(),
    crashShortened: m.report_crash_shortened(),
    tooLong: m.report_too_long(),
    githubNote: m.report_github_note(),
    cancel: m.action_cancel(),
    open: m.report_open(),
    pasteTitle: m.report_paste_title(),
    pastePicture: m.report_paste_picture(),
    pasteWords: m.report_paste_words(),
    pasteBoth: m.report_paste_both(),
    copyFailed: m.report_copy_failed(),
    copyPicture: m.report_copy_picture(),
    copyWords: m.report_copy_words(),
    copied: m.report_copied(),
    done: m.report_done(),
  };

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
        if (live) device = facts ?? null;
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

  /** Opens GitHub; the sheet stays when it has something to say about pasting there. */
  function open(url: string, stay: boolean) {
    if (!stay) request.close();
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
      <ReportForm {kind} {words} {device} {crash} onopen={open} oncancel={request.close} />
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
