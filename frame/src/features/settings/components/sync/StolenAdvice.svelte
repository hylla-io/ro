<script lang="ts">
  import * as m from "$shared/i18n/messages";

  const uid = $props.id();
</script>

<!-- What to do about a stolen first computer, in the order that counts: the
     steps of "If your first computer is stolen" in docs/security-model.md. -->
<div class="stolen">
  <h3 id={uid}>{m.sync_recovery_stolen_title()}</h3>
  <ol aria-labelledby={uid}>
    <li>{m.sync_recovery_stolen_tailscale()}</li>
    <li>{m.sync_recovery_stolen_update()}</li>
    <li>{m.sync_recovery_stolen_saved()}</li>
    <li>{m.sync_recovery_stolen_seen()}</li>
    <li>{m.sync_recovery_stolen_mac()}</li>
    <li>{m.sync_recovery_stolen_clock()}</li>
    <li>{m.sync_recovery_stolen_move()}</li>
    <li>{m.sync_recovery_stolen_open()}</li>
    <li>{m.sync_recovery_stolen_check()}</li>
  </ol>
</div>

<style>
  .stolen {
    margin-block-start: 12px;
    color: var(--color-muted);
    font-size: var(--text-body);
    line-height: 1.5;
  }

  h3 {
    margin: 0 0 4px;
    font-size: inherit;
    font-weight: 600;
  }

  ol {
    margin: 0;
    padding-inline-start: 1.5em;
    list-style: decimal;
  }
</style>
