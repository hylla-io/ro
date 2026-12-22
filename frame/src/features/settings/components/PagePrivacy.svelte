<script lang="ts">
  import { preferences } from "$domain/preferences";
  import { tabs } from "$domain/tabs";
  import * as m from "$shared/i18n/messages";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import Switch from "$shared/ui/Switch";

  // The signal and copying without codes are on unless saved as "false";
  // code removal and the room protection defaults are off unless saved as
  // "true".
  const GPC = "privacy.global-privacy-control";
  const CODES = "privacy.remove-tracking-codes";
  const COPY_CLEAN = "privacy.copy-clean-links";
  const COOKIE_BANNERS = "privacy.block-cookie-banners";
  const ROUND_PAGE_SIZE = "privacy.round-page-size";
  const STRICT = "privacy.strict";
  const HTTPS_WARNING = "privacy.https-warning";
  // Apple's fraudulent-website warning: on unless saved as "false".
  const FRAUD_WARNINGS = "privacy.fraudulent-website-warning";

  // Each room can choose for itself; these are what a room on "Use app
  // setting" gets. Offered only where this platform keeps room protection.
  const defaults = $derived(
    tabs.protectionAvailable()
      ? ([
          {
            key: COOKIE_BANNERS,
            title: m.privacy_cookie_banners(),
            help: m.privacy_cookie_banners_help(),
          },
          {
            key: ROUND_PAGE_SIZE,
            title: m.privacy_round_page_size(),
            help: m.privacy_round_page_size_help(),
          },
          { key: STRICT, title: m.privacy_strict(), help: m.privacy_strict_help() },
          {
            key: HTTPS_WARNING,
            title: m.privacy_https_warning(),
            help: m.privacy_https_warning_help(),
          },
        ] as const)
      : [],
  );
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
  <SettingsRow
    settingId={COPY_CLEAN}
    title={m.privacy_copy_clean_links()}
    description={m.privacy_copy_clean_links_help()}
  >
    <Switch
      label={m.privacy_copy_clean_links()}
      labelHidden
      checked={preferences.value(COPY_CLEAN) !== "false"}
      disabled={preferences.saving()}
      onchange={(on) => void preferences.set(COPY_CLEAN, String(on))}
    />
  </SettingsRow>
  {#each defaults as row (row.key)}
    <SettingsRow settingId={row.key} title={row.title} description={row.help}>
      <Switch
        label={row.title}
        labelHidden
        checked={preferences.value(row.key) === "true"}
        disabled={preferences.saving()}
        onchange={(on) => void preferences.set(row.key, String(on))}
      />
    </SettingsRow>
  {/each}
</SettingsGroup>

<SettingsGroup title={m.privacy_safe_browsing_group()}>
  <SettingsRow
    settingId={FRAUD_WARNINGS}
    title={m.privacy_fraud_warnings()}
    description={m.privacy_fraud_warnings_help()}
  >
    <Switch
      label={m.privacy_fraud_warnings()}
      labelHidden
      checked={preferences.value(FRAUD_WARNINGS) !== "false"}
      disabled={preferences.saving()}
      onchange={(on) => void preferences.set(FRAUD_WARNINGS, String(on))}
    />
  </SettingsRow>
</SettingsGroup>
