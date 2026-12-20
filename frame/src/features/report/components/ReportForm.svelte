<!--
  The words of a fault report or a feature suggestion, what may be added to
  them, and the exact text that will be sent. Nothing here is kept: the
  answers live in this form and go when it closes. Nothing is sent either:
  "Open GitHub" hands the finished address to the sheet that holds the form.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import TextArea from "$shared/ui/TextArea";
  import { buildReport, deriveTitle, HEADINGS, type ReportKind } from "../lib/report";

  let {
    kind,
    device,
    crash = null,
    touch = false,
    autofocus = false,
    onopen,
    oncancel,
  }: {
    kind: ReportKind;
    /** The device facts' exact text; undefined while it is read, null when
     *  the system gave none. */
    device: string | null | undefined;
    /** The crash note's exact text; null when there is none to add. */
    crash?: string | null;
    /** iPhone and iPad: 44 point targets, and no dragging. */
    touch?: boolean;
    /** Puts the caret in the first answer once the form is there. */
    autofocus?: boolean;
    /** Opens the finished address; the form has done its part. */
    onopen: (url: string) => void;
    oncancel: () => void;
  } = $props();

  const uid = $props.id();
  let questions = $derived(
    kind === "fault"
      ? [m.report_fault_happened(), m.report_fault_expected(), m.report_fault_again()]
      : [m.report_feature_want(), m.report_feature_why()],
  );
  /** Room for the longer kind's answers; the body takes as many as its kind asks. */
  let answers = $state<string[]>(
    Array.from({ length: Math.max(HEADINGS.fault.length, HEADINGS.feature.length) }, () => ""),
  );
  /** A title the person wrote; until then it follows the first answer. */
  let custom = $state<string | null>(null);
  let title = $derived(custom ?? deriveTitle(answers[0] ?? ""));
  let addDevice = $state(false);
  let addCrash = $state(false);
  let missingTitle = $state(false);
  let form = $state<HTMLFormElement>();

  let built = $derived(
    buildReport({
      kind,
      title,
      answers,
      device: addDevice ? device : null,
      crash: addCrash ? crash : null,
    }),
  );

  onMount(() => {
    if (autofocus)
      form?.querySelector<HTMLElement>("[data-autofocus]")?.focus({ preventScroll: true });
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (built.title === "") {
      missingTitle = true;
      form?.querySelector<HTMLElement>("input[name='title']")?.focus();
      return;
    }
    if (built.tooLong) return;
    onopen(built.url);
  }
</script>

<form class="report" data-touch={touch} bind:this={form} onsubmit={submit} novalidate>
  {#each questions as question, at (at)}
    <TextArea
      label={question}
      bind:value={answers[at]}
      rows={at === 0 ? 4 : 3}
      data-autofocus={at === 0 ? "" : undefined}
    />
  {/each}

  <Field
    label={m.report_title_label()}
    name="title"
    autocomplete="off"
    hint={m.report_title_hint()}
    error={missingTitle && title.trim() === "" ? m.report_title_missing() : undefined}
    bind:value={
      () => title,
      (value) => {
        custom = value;
        missingTitle = false;
      }
    }
  />

  <fieldset class="evidence">
    <legend>{m.report_evidence()}</legend>
    <div class="choice">
      <label class="tick">
        <input type="checkbox" bind:checked={addDevice} disabled={!device} />
        <span>{m.report_add_device()}</span>
      </label>
      {#if device}
        <label class="sr-only" for={`${uid}-device`}>{m.report_device_text()}</label>
        <textarea
          id={`${uid}-device`}
          class="shown"
          readonly
          rows={device.split("\n").length}
          value={device}></textarea>
      {:else}
        <p class="note">
          {device === undefined ? m.report_device_reading() : m.report_device_unavailable()}
        </p>
      {/if}
    </div>
    {#if crash}
      <div class="choice">
        <label class="tick">
          <input type="checkbox" bind:checked={addCrash} />
          <span>{m.report_add_crash()}</span>
        </label>
        <label class="sr-only" for={`${uid}-crash`}>{m.report_crash_text()}</label>
        <textarea id={`${uid}-crash`} class="shown crash" readonly rows="6" value={crash}
        ></textarea>
      </div>
    {/if}
    <p class="note">{touch ? m.report_pictures_touch() : m.report_pictures()}</p>
  </fieldset>

  <section class="preview" aria-labelledby={`${uid}-preview`}>
    <h3 id={`${uid}-preview`}>{m.report_preview()}</h3>
    <label class="caption" for={`${uid}-sent-title`}>{m.report_preview_title()}</label>
    <input id={`${uid}-sent-title`} class="shown" readonly value={built.title} />
    <label class="caption" for={`${uid}-sent-body`}>{m.report_preview_body()}</label>
    <textarea id={`${uid}-sent-body`} class="shown body" readonly rows="8" value={built.body}
    ></textarea>
    {#if built.shortened}<p class="note" role="status">{m.report_crash_shortened()}</p>{/if}
    {#if built.tooLong}<p class="error" role="alert">{m.report_too_long()}</p>{/if}
  </section>

  <p class="note github">{m.report_github_note()}</p>

  <footer>
    <Button onclick={oncancel}>{m.action_cancel()}</Button>
    <Button type="submit" variant="primary">{m.report_open()}</Button>
  </footer>
</form>

<style>
  .report {
    display: grid;
    gap: 16px;
    min-width: 0;
  }

  .evidence {
    display: grid;
    gap: 12px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-block-end: 8px;
    padding: 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    font-weight: 500;
  }

  .choice {
    display: grid;
    gap: 6px;
    min-width: 0;
  }

  .tick {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: var(--text-body);
  }

  .tick input {
    flex: none;
    inline-size: 16px;
    block-size: 16px;
    margin: 0;
    accent-color: var(--color-lit);
  }

  .tick input:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 3px;
  }

  .tick:has(input:disabled) {
    color: var(--color-muted);
  }

  /* Text shown as it will be sent: read, scrolled and selected, never edited. */
  .shown {
    box-sizing: border-box;
    inline-size: 100%;
    min-inline-size: 0;
    padding: 8px 12px;
    resize: none;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-control);
    background: transparent;
    color: var(--color-text);
    font-family: var(--font-mono);
    font-size: var(--text-label);
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .shown:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .crash,
  .body {
    max-block-size: 14rem;
    overflow-y: auto;
  }

  .preview {
    display: grid;
    gap: 6px;
    min-width: 0;
  }

  h3 {
    margin: 0 0 4px;
    font-size: var(--text-body);
    font-weight: 600;
  }

  .caption {
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .note,
  .error {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .error {
    color: var(--color-danger);
  }

  .github {
    color: var(--color-text);
  }

  footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }

  /* A finger needs 44 points to land on a box and its words. */
  .report[data-touch="true"] .tick {
    min-block-size: 44px;
  }

  .report[data-touch="true"] .tick input {
    inline-size: 22px;
    block-size: 22px;
  }

  @media (forced-colors: active) {
    .shown {
      border-color: CanvasText;
    }
  }
</style>
