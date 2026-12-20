<script lang="ts">
  import { ComputerPhoneSyncIcon } from "@hugeicons/core-free-icons";
  import IconButton from "$shared/ui/IconButton";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";

  let { app, size = 20 }: { app: MobileController; size?: number } = $props();
</script>

<!-- The one Devices button, the Mac's icon; there is nothing to show until
     this device is linked with the Mac. -->
{#if app.paired}
  <IconButton
    icon={ComputerPhoneSyncIcon}
    label={copy.devices}
    {size}
    buttonSize={44}
    haspopup="dialog"
    expanded={app.sheet === "devices"}
    onclick={() => app.open("devices")}
  />
{/if}
