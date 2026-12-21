<script lang="ts">
  import { preferences } from "$domain/preferences";
  import * as m from "$shared/i18n/messages";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import Switch from "$shared/ui/Switch";

  // The signal is on unless saved as "false"; code removal is off unless
  // saved as "true".
  const GPC = "privacy.global-privacy-control";
  const CODES = "privacy.remove-tracking-codes";
</script>

<SettingsGroup title={m.privacy_tracking_group()} description={m.privacy_tracking_group_help()}>
  <SettingsRow settingId={GPC} title={m.privacy_gpc()} description={m.privacy_gpc_help()}>
    <Switch
      label={m.privacy_gpc()}
      labelHidden
      checked={preferences.value(GPC) !== "false"}
      disabled={preferences.saving()}
      onchange={(on) => void preferences.set(GPC, String(on))}
    />
  </SettingsRow>
  <SettingsRow
    settingId={CODES}
    title={m.privacy_tracking_codes()}
    description={m.privacy_tracking_codes_help()}
  >
    <Switch
      label={m.privacy_tracking_codes()}
      labelHidden
      checked={preferences.value(CODES) === "true"}
      disabled={preferences.saving()}
      onchange={(on) => void preferences.set(CODES, String(on))}
    />
  </SettingsRow>
</SettingsGroup>
