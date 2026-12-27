<script lang="ts">
  import { ClipboardIcon } from "@hugeicons/core-free-icons";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import SegmentedControl from "$shared/ui/SegmentedControl";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import LiveText from "$shared/ui/LiveText";
  import Switch from "$shared/ui/Switch";
  import { tick } from "svelte";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { PageLayoutMode, SearchEngine, Transport } from "../ipc";
  import { relativeTime } from "../model/format";
  import { spokenName } from "../model/names";
  import { isPairingLink } from "../model/pairing";
  import AppletsGroup from "./AppletsGroup.svelte";
  import ChooseFirst from "./ChooseFirst.svelte";
  import DeviceName from "./DeviceName.svelte";
  import HouseholdList from "./HouseholdList.svelte";
  import LoginSets from "./LoginSets.svelte";
  import Sheet from "./Sheet.svelte";
  import SpacesSync from "./SpacesSync.svelte";

  let { app, transport, wide }: { app: MobileController; transport: Transport; wide: boolean } =
    $props();

  const uid = $props.id();
  let link = $state("");
  let pairing = $state(false);
  let confirming = $state(false);
  let startingOver = $state(false);
  /** What Start over did, said politely once it is done. */
  let startedOver = $state("");
  let startOverConfirm = $state<HTMLButtonElement>();
  let startOverButton = $state<HTMLButtonElement>();
  let scanButton = $state<HTMLButtonElement>();
  const sync = $derived(app.state.sync);
  const asking = $derived(sync.pairing ?? null);
  /** The Mac lists this device in the group: its row holds Leave. */
  const ownRow = $derived(!!sync.household?.some((device) => device.thisDevice));
  const blocker = $derived(app.state.blocker ?? "ready");
  /** Where blocking stands, while it is switched on and not ready. */
  const blockerNote = $derived(
    app.state.settings.contentBlocking &&
      (blocker === "preparing" || blocker === "late" || blocker === "failed")
      ? copy.blockerStatus[blocker]
      : null,
  );
  const engines = (Object.keys(copy.engines) as SearchEngine[]).map((value) => ({
    value,
    label: copy.engines[value],
  }));
  const layouts = (Object.keys(copy.pageLayouts) as PageLayoutMode[]).map((value) => ({
    value,
    label: copy.pageLayouts[value],
  }));
  /** What this device is, in a word. */
  const kind = $derived(app.state.device === "iPad" ? "iPad" : "iPhone");
  /**
   * Another first computer, or a Mac now in another group: said in words
   * before any other state.
   */
  const problem = $derived(
    sync.moved
      ? sync.moved.out
      : !!sync.movedByOlder ||
          (!sync.split && !!sync.groupChanged) ||
          !!sync.unproven ||
          !!sync.lastError,
  );
  const status = $derived.by(() => {
    if (sync.moved) {
      const first = sync.moved.name ? spokenName(sync.moved.name, sync.household) : null;
      return sync.moved.out ? copy.outOfGroup(kind, first) : copy.firstMoved(kind, first);
    }
    if (sync.movedByOlder) return copy.movedByOlder;
    // Two first computers say more, in their own row.
    if (sync.groupChanged && !sync.split) return copy.groupChanged;
    if (!sync.enabled) return copy.syncOff;
    if (sync.unproven)
      return copy.unproven(kind, sync.macName ? spokenName(sync.macName, sync.household) : null);
    if (sync.lastError) return sync.lastError;
    if (sync.lastSyncAt)
      return copy.lastSynced(relativeTime(sync.lastSyncAt, Math.floor(Date.now() / 1000)));
    return copy.neverSynced;
  });

  async function paste() {
    try {
      link = (await navigator.clipboard.readText()).trim();
    } catch {
      // The person declined the paste; the field stays as it was.
    }
  }

  async function askStartOver() {
    startingOver = true;
    startedOver = "";
    await tick();
    startOverConfirm?.focus();
  }

  async function cancelStartOver() {
    startingOver = false;
    await tick();
    startOverButton?.focus();
  }

  /** Start over on a phone is an unpair: it leaves the group it was in. */
  async function startOver() {
    startingOver = false;
    await app.unpair();
    if (app.state.sync.paired) return;
    startedOver = copy.startedOver;
    await tick();
    scanButton?.focus();
  }

  async function pair() {
    startedOver = "";
    pairing = true;
    try {
      if (await app.pair(link)) link = "";
    } finally {
      pairing = false;
    }
  }
</script>

<Sheet title={copy.settings} {wide} onclose={() => app.close()}>
  <div class="settings">
    <SettingsGroup title={copy.searchEngine} description={copy.searchEngineHelp}>
      <div class="row">
        <SegmentedControl
          label={copy.searchEngine}
          options={engines}
          value={app.state.settings.searchEngine}
          full
          onchange={(value) => void app.setSearchEngine(value as SearchEngine)}
        />
      </div>
    </SettingsGroup>

    <SettingsGroup title={copy.pageLayout} description={copy.pageLayoutHelp}>
      <div class="row">
        <SegmentedControl
          label={copy.pageLayout}
          options={layouts}
          value={app.state.settings.pageLayout}
          full
          onchange={(value) => void app.setPageLayout(value as PageLayoutMode)}
        />
      </div>
    </SettingsGroup>

    <SettingsGroup title={copy.privacy}>
      <div class="row">
        <Switch
          label={copy.contentBlocking}
          description={copy.contentBlockingHelp}
          checked={app.state.settings.contentBlocking}
          onchange={(on) => void app.setContentBlocking(on)}
        />
      </div>
      {#if blockerNote}
        <div class="row status">
          <span class={{ error: blocker === "failed" }} role="status">
            <LiveText text={blockerNote} />
          </span>
          {#if blocker === "failed" || blocker === "late"}
            <div class="buttons">
              <Button variant="secondary" onclick={() => void app.retryBlocker()}>
                {copy.retry}
              </Button>
            </div>
          {/if}
        </div>
      {/if}
      <div class="row">
        <Switch
          label={copy.globalPrivacyControl}
          description={copy.globalPrivacyControlHelp}
          checked={app.state.settings.globalPrivacyControl}
          onchange={(on) => void app.setGlobalPrivacyControl(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.removeTrackingCodes}
          description={copy.removeTrackingCodesHelp}
          checked={app.state.settings.removeTrackingCodes}
          onchange={(on) => void app.setRemoveTrackingCodes(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.copyCleanLinks}
          description={copy.copyCleanLinksHelp}
          checked={app.state.settings.copyCleanLinks}
          onchange={(on) => void app.setCopyCleanLinks(on)}
        />
      </div>
      <!-- App settings for privacy per room: rooms that use the app setting get these. -->
      <div class="row">
        <Switch
          label={copy.roundPageSize}
          description={copy.roundPageSizeHelp}
          checked={app.state.settings.roundPageSize ?? false}
          onchange={(on) => void app.setRoundPageSize(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.strictRooms}
          description={copy.strictRoomsHelp}
          checked={app.state.settings.strictRooms ?? false}
          onchange={(on) => void app.setStrictRooms(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.blockCookieBanners}
          description={copy.blockCookieBannersHelp}
          checked={app.state.settings.blockCookieBanners ?? false}
          onchange={(on) => void app.setBlockCookieBanners(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.httpsWarning}
          description={copy.httpsWarningHelp}
          checked={app.state.settings.httpsWarning ?? false}
          onchange={(on) => void app.setHttpsWarning(on)}
        />
      </div>
      <div class="row">
        <Switch
          label={copy.fraudWarnings}
          description={copy.fraudWarningsHelp}
          checked={app.state.settings.fraudWarnings ?? true}
          onchange={(on) => void app.setFraudWarnings(on)}
        />
      </div>
    </SettingsGroup>

    <SettingsGroup title={copy.sync} description={copy.syncHelp}>
      <DeviceName {app} />
      {#if asking}
        <!-- Not paired while this shows: the Mac approves first. -->
        <div class="row pairing" data-stage={asking.stage}>
          <strong>{copy.pairingWith(asking.macName)}</strong>
          {#if asking.code}
            <p class="digits" aria-label={copy.codeLabel(asking.code)}>{asking.code}</p>
          {/if}
          <p class="message" role={asking.stage === "ended" ? "alert" : "status"}>
            {asking.message}
          </p>
          {#if asking.problem}<p class="error">{asking.problem}</p>{/if}
          <div class="buttons">
            <Button
              variant={asking.stage === "ended" ? "secondary" : "ghost"}
              onclick={() => void app.cancelPairing()}
            >
              {asking.stage === "ended" ? copy.ok : copy.cancelPairing}
            </Button>
          </div>
        </div>
      {/if}
      {#if sync.paired}
        <div class="row status">
          <strong>
            {sync.macName
              ? copy.syncedWith(spokenName(sync.macName, sync.household))
              : copy.pairedMac}
          </strong>
          <span class={{ error: problem }} role="status">{status}</span>
        </div>
        <ChooseFirst {app} />
        {#if sync.household?.length}
          <HouseholdList
            devices={sync.household}
            signIns={app.library.holdsSignIns}
            onleave={() => void app.unpair()}
          />
        {/if}
        <div class="row buttons">
          {#if startingOver}
            <span class="confirm" id={`${uid}-start-over`}>{copy.startOverConfirm}</span>
            <Button
              variant="danger"
              bind:ref={startOverConfirm}
              aria-describedby={`${uid}-start-over`}
              onclick={() => void startOver()}
            >
              {copy.startOver}
            </Button>
            <Button variant="ghost" onclick={() => void cancelStartOver()}>{copy.cancel}</Button>
          {:else}
            <Button variant="ghost" bind:ref={startOverButton} onclick={() => void askStartOver()}>
              {copy.startOver}
            </Button>
          {/if}
        </div>
        <div class="row">
          <Switch
            label={copy.syncEnabled}
            checked={sync.enabled}
            onchange={(on) => void app.setSyncEnabled(on)}
          />
        </div>
        <div class="row buttons">
          <Button
            variant="secondary"
            disabled={!sync.enabled}
            pending={app.syncing}
            onclick={() => void app.syncNow()}
          >
            {copy.syncNow}
          </Button>
          <!-- Leave sits in this device's own row when the Mac lists the group. -->
          {#if !ownRow && confirming}
            <span class="confirm" id={`${uid}-leave`}>
              {app.library.holdsSignIns ? copy.leaveConfirmSignIns : copy.leaveConfirm}
            </span>
            <Button
              variant="danger"
              aria-label={copy.leaveLabel}
              aria-describedby={`${uid}-leave`}
              onclick={() => {
                confirming = false;
                void app.unpair();
              }}
            >
              {copy.leave}
            </Button>
            <Button variant="ghost" onclick={() => (confirming = false)}>{copy.cancel}</Button>
          {:else if !ownRow}
            <Button
              variant="ghost"
              aria-label={copy.leaveLabel}
              onclick={() => (confirming = true)}
            >
              {copy.leave}
            </Button>
          {/if}
        </div>
      {:else if !asking || asking.stage === "ended"}
        <div class="row pair">
          <strong>{copy.pairTitle}</strong>
          <p class="scan">{copy.pairScan}</p>
          <Button variant="primary" bind:ref={scanButton} onclick={() => void app.scan()}>
            {copy.scanCode}
          </Button>
          <details class="paste-instead">
            <summary>{copy.pasteInstead}</summary>
            <form
              class="pair"
              onsubmit={(event) => {
                event.preventDefault();
                void pair();
              }}
            >
              <p id={`${uid}-pair-help`}>{copy.pasteHelp}</p>
              <div class="link">
                <label class="sr-only" for={`${uid}-link`}>{copy.pairLabel}</label>
                <input
                  id={`${uid}-link`}
                  bind:value={link}
                  type="text"
                  inputmode="url"
                  autocomplete="off"
                  autocapitalize="off"
                  spellcheck="false"
                  placeholder={copy.pairPlaceholder}
                  aria-describedby={`${uid}-pair-help`}
                  aria-invalid={link.trim() !== "" && !isPairingLink(link)}
                />
                <button type="button" class="paste" onclick={() => void paste()}>
                  <Icon icon={ClipboardIcon} size={16} />
                  <span>{copy.paste}</span>
                </button>
              </div>
              {#if link.trim() && !isPairingLink(link)}
                <p class="error" role="alert">{copy.pairInvalid}</p>
              {/if}
              <Button
                type="submit"
                variant="primary"
                pending={pairing}
                disabled={!isPairingLink(link)}
              >
                {copy.pair}
              </Button>
            </form>
          </details>
        </div>
      {/if}
      <p class="sr-only" role="status">{startedOver}</p>
    </SettingsGroup>

    <SpacesSync {app} />

    <LoginSets {app} />

    <AppletsGroup {app} {transport} />

    <SettingsGroup title={copy.feedback} description={copy.feedbackHelp}>
      <div class="row buttons">
        <Button variant="secondary" onclick={() => app.openReport("fault")}>
          {copy.reportFault}
        </Button>
        <Button variant="secondary" onclick={() => app.openReport("feature")}>
          {copy.suggestFeature}
        </Button>
      </div>
      <div class="row">
        <Switch
          label={copy.reportAfterScreenshot}
          description={copy.reportAfterScreenshotHelp}
          checked={app.state.settings.reportAfterScreenshot !== false}
          onchange={(on) => void app.setReportAfterScreenshot(on)}
        />
      </div>
    </SettingsGroup>

    <SettingsGroup title={copy.pencil} description={copy.pencilHelp}>
      <div class="row">
        <Button variant="secondary" onclick={() => void app.openPencilTest()}>
          {copy.pencilTest}
        </Button>
      </div>
    </SettingsGroup>

    <SettingsGroup title={copy.keyboard} description={copy.keyboardHelp}>
      <div class="row">
        <Button variant="secondary" onclick={() => void app.openKeyboardTest()}>
          {copy.keyboardTest}
        </Button>
      </div>
    </SettingsGroup>
  </div>
</Sheet>

<style>
  .settings {
    /* Touch metrics for the shared controls drawn here. */
    --control-height: 2.75rem;
    --control-regular: 2.75rem;
    --control-inset: 16px;
    --text-label: 0.9375rem;
    --text-body: 1rem;

    padding: 8px 16px max(24px, env(safe-area-inset-bottom));
  }

  .row {
    position: relative;
    padding: 12px 16px;
  }

  .row + .row::before {
    content: "";
    position: absolute;
    inset-inline: 16px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
  }

  .status {
    display: grid;
    gap: 2px;
  }

  .status span {
    color: var(--color-muted);
    font-size: 0.875rem;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .confirm {
    flex-basis: 100%;
    color: var(--color-muted);
    font-size: 0.875rem;
  }

  .pair {
    display: grid;
    gap: 10px;
  }

  .pairing {
    display: grid;
    gap: 8px;
  }

  .pairing p {
    margin: 0;
    font-size: 0.9375rem;
    line-height: 1.45;
  }

  .pairing .digits {
    color: var(--color-text);
    font-size: 2.25rem;
    font-variant-numeric: tabular-nums;
    font-weight: 700;
    letter-spacing: 0.08em;
  }

  .pairing[data-stage="ended"] .message {
    color: var(--color-danger);
  }

  .pair p {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.875rem;
    line-height: 1.45;
  }

  .pair p.scan {
    color: var(--color-text);
    font-size: 0.9375rem;
  }

  .paste-instead summary {
    min-height: 44px;
    display: flex;
    align-items: center;
    color: var(--color-text);
    font-size: 0.875rem;
    font-weight: 600;
    cursor: pointer;
  }

  .paste-instead[open] summary {
    margin-bottom: 4px;
  }

  .link {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 44px;
    padding-inline: 12px 0;
    border-radius: var(--radius-control);
    background: var(--color-field);
  }

  .link:focus-within {
    box-shadow: var(--shadow-field-focus);
  }

  .link input {
    flex: 1;
    min-width: 0;
    height: 44px;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--color-text);
    font-size: 0.9375rem;
  }

  .link input::placeholder {
    color: var(--color-faint);
  }

  .paste {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 44px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control);
    background: transparent;
    color: var(--color-text);
    font-size: 0.875rem;
    font-weight: 600;
  }

  .paste:active {
    background: var(--color-fill-pressed);
  }

  .error,
  .status span.error {
    color: var(--color-danger);
  }
</style>
