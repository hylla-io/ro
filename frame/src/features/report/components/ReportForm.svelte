<!--
  The words of a fault report or a feature request, what may be added to
  them, and the exact text that will be sent. Nothing here is kept: the
  answers and the picture live in this form and go when it closes. Nothing
  is sent either: "Open GitHub" hands the finished address to the sheet that
  holds the form. A picture, or words too long for a link, is copied in that
  same press, and the form then says what to paste on GitHub.
-->
<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import TextArea from "$shared/ui/TextArea";
  import { copyPicture, copyWords } from "../lib/clipboard";
  import { pictureIn, readPicture } from "../lib/picture";
  import {
    buildReport,
    deriveTitle,
    deviceText,
    HEADINGS,
    type DeviceFacts,
    type ReportKind,
  } from "../lib/report";
  import type { ReportWords } from "../lib/words";

  let {
    kind,
    words,
    device,
    crash = null,
    touch = false,
    autofocus = false,
    pictureFirst = false,
    onopen,
    oncancel,
  }: {
    kind: ReportKind;
    /** Every word shown, from the surface that holds the form. */
    words: ReportWords;
    /** The device facts; undefined while they are read, null when the
     *  system gave none. */
    device: DeviceFacts | null | undefined;
    /** The crash note's exact text; null when there is none to add. */
    crash?: string | null;
    /** iPhone and iPad: 44 point targets, and no dragging. */
    touch?: boolean;
    /** Puts the caret in the first answer once the form is there. */
    autofocus?: boolean;
    /** Asks for the picture first, as after a screenshot. */
    pictureFirst?: boolean;
    /** Opens the finished address. `stay` is true when the form stays to
     *  say what to paste; false when it has done its part. */
    onopen: (url: string, stay: boolean) => void;
    /** Cancel, Escape, or Done after the paste step. */
    oncancel: () => void;
  } = $props();

  /** GitHub takes a title of up to 256 characters. */
  const TITLE_MAX = 256;

  const uid = $props.id();
  let questions = $derived(words.questions[kind]);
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
  /** Device facts and the crash note have a place only in a fault's form. */
  let evidence = $derived(kind === "fault");
  let shownDevice = $derived(device ? deviceText(device) : device);

  /** The picture, in memory only, and the address its thumbnail is drawn from. */
  let picture = $state.raw<{ png: Blob; url: string } | null>(null);
  let pictureProblem = $state<string | null>(null);
  let chooser = $state<HTMLInputElement>();
  let addButton = $state<HTMLButtonElement>();
  let removeButton = $state<HTMLButtonElement>();

  /** "write" is the form; "paste" says what was copied for GitHub. */
  let stage = $state<"write" | "paste">("write");
  /** The words copied because they did not fit in the link, if any. */
  let sentWords = $state<string | null>(null);
  let copyFailed = $state(false);
  let pasteHeading = $state<HTMLHeadingElement>();
  /** What the screen reader is told, politely. */
  let said = $state("");

  let built = $derived(
    buildReport({
      kind,
      title,
      answers,
      device: evidence && addDevice ? device : null,
      crash: evidence && addCrash ? crash : null,
    }),
  );

  onMount(() => {
    if (autofocus)
      form?.querySelector<HTMLElement>("[data-autofocus]")?.focus({ preventScroll: true });
  });

  onDestroy(() => {
    if (picture) URL.revokeObjectURL(picture.url);
  });

  function say(text: string) {
    // Emptied first, so the same words said twice are said again.
    said = "";
    void tick().then(() => (said = text));
  }

  async function take(file: Blob) {
    pictureProblem = null;
    const read = await readPicture(file);
    if (!read.ok) {
      pictureProblem = read.reason === "tooBig" ? words.pictureTooBig : words.pictureUnreadable;
      return;
    }
    if (picture) URL.revokeObjectURL(picture.url);
    picture = { png: read.png, url: URL.createObjectURL(read.png) };
    say(words.pictureAdded);
    await tick();
    removeButton?.focus();
  }

  async function remove() {
    if (picture) URL.revokeObjectURL(picture.url);
    picture = null;
    pictureProblem = null;
    say(words.pictureRemoved);
    await tick();
    addButton?.focus();
  }

  function chosen(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    // Emptied, so choosing the same file again is heard as a change.
    input.value = "";
    if (file) void take(file);
  }

  function pasted(event: ClipboardEvent) {
    const file = pictureIn(event.clipboardData);
    if (!file) return;
    event.preventDefault();
    void take(file);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (built.title === "") {
      missingTitle = true;
      form?.querySelector<HTMLElement>("input[name='title']")?.focus();
      return;
    }
    // The copy starts inside the press, before anything waits: WebKit
    // allows a clipboard write only there.
    const overflow = built.copyWords;
    const copying =
      overflow !== null ? copyWords(overflow) : picture ? copyPicture(picture.png) : null;
    onopen(built.url, copying !== null);
    if (!copying) return;
    sentWords = overflow;
    copyFailed = false;
    stage = "paste";
    void copying.then((ok) => (copyFailed = !ok));
    void tick().then(() => pasteHeading?.focus());
  }

  function again() {
    const copying =
      sentWords !== null ? copyWords(sentWords) : picture ? copyPicture(picture.png) : null;
    if (!copying) return;
    void copying.then((ok) => {
      copyFailed = !ok;
      if (ok) say(words.copied);
    });
  }
</script>

{#snippet pictureGroup()}
  <fieldset class="picture">
    <legend>{words.picture}</legend>
    {#if picture}
      <img class="thumb" src={picture.url} alt={words.pictureAlt} />
      <p class="note">{words.pictureNote}</p>
      <div class="actions">
        <Button bind:ref={removeButton} onclick={() => void remove()}>{words.pictureRemove}</Button>
      </div>
    {:else}
      <div class="actions">
        <Button bind:ref={addButton} onclick={() => chooser?.click()}>{words.pictureAdd}</Button>
      </div>
      <p class="note">{words.pictureHint}</p>
    {/if}
    {#if pictureProblem}<p class="error" role="alert">{pictureProblem}</p>{/if}
    <!-- The system's own chooser: Photos on iPhone and iPad, a file panel
         on the Mac. The button above stands for it. -->
    <input
      bind:this={chooser}
      class="chooser"
      type="file"
      accept="image/*"
      tabindex="-1"
      aria-hidden="true"
      onchange={chosen}
    />
  </fieldset>
{/snippet}

<div class="report" data-touch={touch}>
  {#if stage === "paste"}
    <section class="paste" aria-labelledby={`${uid}-paste`}>
      <h3 id={`${uid}-paste`} tabindex="-1" bind:this={pasteHeading}>{words.pasteTitle}</h3>
      <p>
        {sentWords === null ? words.pastePicture : picture ? words.pasteBoth : words.pasteWords}
      </p>
      {#if copyFailed}<p class="error" role="alert">{words.copyFailed}</p>{/if}
      {#if picture}<img class="thumb" src={picture.url} alt={words.pictureAlt} />{/if}
      <footer>
        <Button onclick={again}>
          {sentWords === null ? words.copyPicture : words.copyWords}
        </Button>
        <Button variant="primary" onclick={oncancel}>{words.done}</Button>
      </footer>
    </section>
  {:else}
    <form bind:this={form} onsubmit={submit} onpaste={pasted} novalidate>
      {#if pictureFirst}{@render pictureGroup()}{/if}

      {#each questions as question, at (at)}
        <TextArea
          label={question}
          bind:value={answers[at]}
          rows={at === 0 ? 4 : 3}
          data-autofocus={at === 0 ? "" : undefined}
        />
      {/each}

      <Field
        label={words.titleLabel}
        name="title"
        autocomplete="off"
        maxlength={TITLE_MAX}
        hint={words.titleHint}
        error={missingTitle && title.trim() === "" ? words.titleMissing : undefined}
        bind:value={
          () => title,
          (value) => {
            custom = value;
            missingTitle = false;
          }
        }
      />

      {#if evidence}
        <fieldset class="evidence">
          <legend>{words.evidence}</legend>
          <div class="choice">
            <label class="tick">
              <input type="checkbox" bind:checked={addDevice} disabled={!shownDevice} />
              <span>{words.addDevice}</span>
            </label>
            {#if shownDevice}
              <label class="sr-only" for={`${uid}-device`}>{words.deviceText}</label>
              <textarea
                id={`${uid}-device`}
                class="shown"
                readonly
                rows={shownDevice.split("\n").length}
                value={shownDevice}></textarea>
            {:else}
              <p class="note">
                {shownDevice === undefined ? words.deviceReading : words.deviceUnavailable}
              </p>
            {/if}
          </div>
          {#if crash}
            <div class="choice">
              <label class="tick">
                <input type="checkbox" bind:checked={addCrash} />
                <span>{words.addCrash}</span>
              </label>
              <label class="sr-only" for={`${uid}-crash`}>{words.crashText}</label>
              <textarea id={`${uid}-crash`} class="shown crash" readonly rows="6" value={crash}
              ></textarea>
            </div>
          {/if}
        </fieldset>
      {/if}

      {#if !pictureFirst}{@render pictureGroup()}{/if}

      <section class="preview" aria-labelledby={`${uid}-preview`}>
        <h3 id={`${uid}-preview`}>{words.preview}</h3>
        <label class="caption" for={`${uid}-sent-title`}>{words.previewTitle}</label>
        <input id={`${uid}-sent-title`} class="shown" readonly value={built.title} />
        <label class="caption" for={`${uid}-sent-body`}>{words.previewBody}</label>
        <textarea id={`${uid}-sent-body`} class="shown body" readonly rows="8" value={built.body}
        ></textarea>
        {#if built.shortened}<p class="note" role="status">{words.crashShortened}</p>{/if}
        {#if built.copyWords !== null}<p class="note" role="status">{words.tooLong}</p>{/if}
      </section>

      <p class="note github">{words.githubNote}</p>

      <footer>
        <Button onclick={oncancel}>{words.cancel}</Button>
        <Button type="submit" variant="primary">{words.open}</Button>
      </footer>
    </form>
  {/if}
  <p class="sr-only" role="status">{said}</p>
</div>

<style>
  .report,
  form,
  .paste {
    display: grid;
    gap: 16px;
    min-width: 0;
  }

  .evidence,
  .picture {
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .thumb {
    display: block;
    max-inline-size: 100%;
    max-block-size: 12rem;
    inline-size: auto;
    block-size: auto;
    justify-self: start;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-control);
    object-fit: contain;
  }

  /* Out of sight and out of the tab order: its button stands for it. */
  .chooser {
    position: absolute;
    inline-size: 1px;
    block-size: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    opacity: 0;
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

  .paste h3:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .paste p {
    margin: 0;
    font-size: var(--text-body);
    line-height: 1.5;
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
    .shown,
    .thumb {
      border-color: CanvasText;
    }
  }
</style>
