<script lang="ts">
  import { Add01Icon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import { longPress } from "../gestures";
  import { arrowMove, opensContextMenu } from "../model/keyboard";
  import { signInsOf } from "../model/spaces";
  import AppletMark from "./AppletMark.svelte";
  import SpaceMark from "./SpaceMark.svelte";
  import TabMenu, { type MenuItem } from "./TabMenu.svelte";
  import Tile from "./Tile.svelte";

  let { app }: { app: MobileController } = $props();

  const spaces = $derived(app.library.spaces);
  const current = $derived(app.currentSpace);
  const applets = $derived(app.applets);

  const uid = $props.id();
  let switcher: HTMLElement | undefined = $state();
  let menu = $state<{ name: string; at: { x: number; y: number }; bounds: DOMRect } | null>(null);

  /** An applet's actions: a long press, a secondary click, the menu key or Shift-F10. */
  function openMenu(name: string, at: { x: number; y: number }) {
    const area = switcher?.closest<HTMLElement>(".sheet, .sidebar") ?? switcher;
    if (area) menu = { name, at, bounds: area.getBoundingClientRect() };
  }

  function actions(name: string): MenuItem[] {
    const list: MenuItem[] = [
      { label: copy.appletOpen(name), run: () => void app.openApplet(name) },
    ];
    if (app.canOpenAppletBeside(name))
      list.push({ label: copy.openAppletBeside(name), run: () => void app.openAppletBeside(name) });
    if (app.canOpenAppletBelow(name))
      list.push({ label: copy.openAppletBelow(name), run: () => void app.openAppletBelow(name) });
    list.push({ label: copy.editAppletIcon(name), run: () => app.editAppletIcon(name) });
    return list;
  }

  /** How many tiles a row of the grid holds: those level with the first. */
  function columnsOf(buttons: HTMLElement[]): number {
    const top = buttons[0]?.getBoundingClientRect().top;
    const level = buttons.filter((button) => button.getBoundingClientRect().top === top);
    return Math.max(1, level.length);
  }

  /** The arrow keys, Home and End move between the buttons of one strip: the
   *  spaces, a row; or the applets, a grid. */
  function keydown(event: KeyboardEvent) {
    const name = (event.currentTarget as HTMLElement).dataset.applet;
    if (name && opensContextMenu(event)) {
      event.preventDefault();
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      openMenu(name, { x: rect.left + 8, y: rect.bottom });
      return;
    }
    const strip = (event.currentTarget as HTMLElement).closest("ul");
    const buttons = [...(strip?.querySelectorAll<HTMLElement>("button") ?? [])];
    const index = buttons.indexOf(event.target as HTMLElement);
    if (index < 0) return;
    const columns = strip?.classList.contains("tile-grid") ? columnsOf(buttons) : buttons.length;
    const to = arrowMove(event.key, index, buttons.length, columns);
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  }
</script>

<!-- The space shown, which opens its editor, then every space to switch
     to, and New space. -->
<div class="switcher" bind:this={switcher}>
  {#if current}
    <div class="current">
      <button
        type="button"
        class="name"
        aria-label={copy.editSpace(current.name)}
        onclick={() => app.editSpace(current.id)}
      >
        <SpaceMark space={current} size={18} />
        <span class="label">{current.name}</span>
      </button>
      <p class="waiting" role="status">
        {#if app.waitingToSync}<span class="dot" aria-hidden="true"></span>{copy.waitingToSync}{/if}
      </p>
    </div>
  {/if}
  <nav aria-label={copy.spaces}>
    <ul class="strip">
      {#each spaces as space (space.id)}
        {const signIns = $derived(signInsOf(space, app.library))}
        <li>
          <!-- A space with its own sign-ins says so in words, never by a badge. -->
          <button
            type="button"
            class="space"
            data-current={space.id === current?.id}
            aria-label={space.name}
            aria-describedby={signIns ? `${uid}-${space.id}-signins` : undefined}
            aria-current={space.id === current?.id ? "true" : undefined}
            title={space.name}
            onclick={() => void app.selectSpace(space.id)}
            onkeydown={keydown}
          >
            <SpaceMark {space} size={18} />
            {#if signIns}<span class="sr-only" id={`${uid}-${space.id}-signins`}>
                {signIns}
              </span>{/if}
          </button>
        </li>
      {/each}
      <li>
        <button
          type="button"
          class="space add"
          aria-label={copy.newSpace}
          title={copy.newSpace}
          onclick={() => app.editSpace(null)}
          onkeydown={keydown}
        >
          <Icon icon={Add01Icon} size={16} />
        </button>
      </li>
    </ul>
  </nav>
  <!-- The applets are a section of their own after the spaces: like a
       space they are not of any one space. Each is its own app icon, with
       no name under it, and takes the whole screen, as an app does. -->
  {#if applets.length > 0}
    <h2 class="heading" id={`${uid}-applets`}>{copy.applets}</h2>
    <nav aria-labelledby={`${uid}-applets`}>
      <ul class="tile-grid">
        {#each applets as applet (applet.name)}
          {const front = $derived(applet.name === app.frontApplet)}
          <li>
            <Tile
              title={applet.name}
              active={front}
              aria-label={copy.appletOpen(applet.name)}
              aria-current={front ? "true" : undefined}
              data-applet={applet.name}
              aria-haspopup="menu"
              aria-keyshortcuts="Shift+F10"
              onclick={() => void app.openApplet(applet.name)}
              onkeydown={keydown}
              onpointerdown={(event) => {
                if (event.button !== 2) return;
                event.preventDefault();
                openMenu(applet.name, { x: event.clientX, y: event.clientY });
              }}
              oncontextmenu={(event) => event.preventDefault()}
              {@attach longPress((at) => openMenu(applet.name, at))}
            >
              {#snippet mark()}
                <AppletMark
                  {applet}
                  image={app.appletIcon(applet.name)}
                  size={44}
                  letterSize={26}
                  tile
                />
              {/snippet}
            </Tile>
          </li>
        {/each}
      </ul>
    </nav>
  {/if}
  {#if menu}
    <TabMenu
      label={copy.appletActions(menu.name)}
      items={actions(menu.name)}
      at={menu.at}
      bounds={menu.bounds}
      onclose={() => (menu = null)}
    />
  {/if}
</div>

<style>
  .switcher {
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .current {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 44px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font-size: 1rem;
    font-weight: 650;
    text-align: start;
  }

  .name:active {
    background: var(--row-pressed);
  }

  .label {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .waiting {
    display: flex;
    align-items: center;
    gap: 5px;
    flex: none;
    margin: 0 0 0 auto;
    color: var(--color-muted);
    font-size: 0.75rem;
  }

  .dot {
    width: 0.4375rem;
    height: 0.4375rem;
    border-radius: 50%;
    background: var(--color-warning);
  }

  .heading {
    margin: 10px 8px 4px;
    color: var(--color-muted);
    font-size: 0.75rem;
    font-weight: 600;
  }

  .strip {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .space {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-muted);
  }

  .space[data-current="true"] {
    background: var(--row-active);
    box-shadow: var(--row-rim);
  }

  .space:active {
    background: var(--row-pressed);
  }

  @media (forced-colors: active) {
    .space[data-current="true"] {
      outline: 2px solid Highlight;
    }
  }
</style>
