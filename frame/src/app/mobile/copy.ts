import type { ReportWords } from "$features/report/mobile";

/** "1 page", "3 pages". */
function count(n: number, one: string, many: string): string {
  return n === 1 ? `1 ${one}` : `${n} ${many}`;
}

const JUST_NOW = "Just now";
const YESTERDAY = "Yesterday";

/** A time word as it reads inside a sentence: "Last synced just now". Alone,
 *  as a heading or a label, it keeps its capital ("Just now"). */
function inSentence(when: string): string {
  return when === JUST_NOW || when === YESTERDAY ? when.toLowerCase() : when;
}

/*
 * The mobile chrome's words, in one place. English only for now: the frame's
 * catalogs (messages/*.json) carry the desktop's copy, and these move there
 * when the mobile app is translated.
 */
export const copy = {
  appName: "ro",
  back: "Back",
  forward: "Forward",
  reload: "Reload",
  stop: "Stop loading",
  menu: "More",
  done: "Done",
  cancel: "Cancel",
  close: "Close",
  tabs: "Tabs",
  showTabs: (count: number) => (count === 1 ? "Show 1 tab" : `Show ${count} tabs`),
  newTab: "New tab",
  newPrivateTab: "New private tab",
  privateTab: "Private",
  closeTab: (title: string) => `Close ${title}`,
  untitled: "New tab",
  noTabsTitle: "No open tabs",
  noTabsBody: "Open a tab to start browsing.",
  addressLabel: "Address and search",
  addressPlaceholder: "Search or enter an address",
  addressButton: (host: string) =>
    host ? `Address: ${host}. Edit address` : "Search or enter an address",
  privateAddressPlaceholder: "Search privately or enter an address",
  goTo: (address: string) => `Go to ${address}`,
  searchFor: (query: string, engine: string) => `Search ${engine} for “${query}”`,
  switchToTab: "Switch to tab",
  suggestions: "Suggestions",
  secure: "Secure connection",
  loading: "Loading",
  history: "History",
  historySearch: "Search history",
  historyEmptyTitle: "No history yet",
  historyEmptyBody: "Pages you visit appear here, and on your Mac when sync is on.",
  historyNoMatch: "No pages match",
  forget: (title: string) => `Remove ${title} from history`,
  clearHistory: "Clear history…",
  clearTitle: "Clear history",
  clearHour: "The last hour",
  clearToday: "Today",
  clearWeek: "The last 7 days",
  clearAll: "All time",
  loadMore: "Show more",
  today: "Today",
  yesterday: YESTERDAY,
  justNow: JUST_NOW,
  minutesAgo: (n: number) => `${n} min ago`,
  hoursAgo: (n: number) => `${n} h ago`,
  daysAgo: (n: number) => `${n} days ago`,
  settings: "Settings",
  searchEngine: "Search engine",
  searchEngineHelp: "Used when you type words instead of an address.",
  engines: { duckduckgo: "DuckDuckGo", google: "Google" },
  pageLayout: "Page layout",
  pageLayoutHelp:
    "Whole screen gives the page all of it. Tap the round floating button, drag it anywhere, or press Option-Command-T to show the bars. Command-L opens the address. An applet takes the whole screen, unless it is opened beside a page on iPad.",
  pageLayouts: { whole: "Whole screen", standard: "Standard" },
  privacy: "Privacy",
  contentBlocking: "Block ads and trackers",
  contentBlockingHelp: "Uses ro's built-in lists.",
  blockerPreparing: "Getting ad and tracker blocking ready…",
  blockerStatus: {
    preparing: "Getting ad and tracker blocking ready. Pages wait for it.",
    late: "Ad and tracker blocking is not on yet. Pages open without it until it is ready.",
    failed: "Ad and tracker blocking could not start. Pages open without it.",
  },
  globalPrivacyControl: "Tell sites not to sell or share my data (Global Privacy Control)",
  globalPrivacyControlHelp:
    "Sends the Global Privacy Control signal with every page. In some places sites must honour it. Needs iOS or iPadOS 27 or later; applies to tabs opened after a change.",
  removeTrackingCodes: "Remove tracking codes from links",
  removeTrackingCodesHelp:
    "Off until you turn it on. When a link takes you to another site, codes that only identify the click, such as utm_source and fbclid, are removed. Rooms that use the app setting get this.",
  roundPageSize: "Round page size",
  roundPageSizeHelp:
    "Off until you turn it on. The page shows at a common size, so its exact size tells sites less. On iPhone only the height changes. Rooms that use the app setting get this.",
  strictRooms: "Strict rooms",
  strictRoomsHelp:
    "Off until you turn it on. In a strict room on iOS and iPadOS 27 or later, links to other sites do not say where you came from, and sites are asked not to sell or share your data. A form you send to another site still tells it. Tracking codes are removed, and listed cookie consent scripts are stopped while ad and tracker blocking is on. Pages without https show a warning first. Some sign-ins, payments and embedded videos may not work. Rooms that use the app setting get this.",
  blockCookieBanners: "Block cookie banners",
  blockCookieBannersHelp:
    "Off until you turn it on. Stops many cookie consent scripts, so their pop-ups do not appear. A pop-up a site draws itself can still show. Some sites wait for an answer to their pop-up and may not work. Rooms that use the app setting get this.",
  httpsWarning: "Warn before pages without https",
  httpsWarningHelp:
    "Off until you turn it on. ro tries https first where it can. When a site has no https, ro shows a warning before it opens the page. Pages on your own network and your tailnet get no warning. Rooms that use the app setting get this.",
  fraudWarnings: "Warn about fraudulent websites",
  fraudWarningsHelp:
    "On until you turn it off. Apple's web engine warns you before a site known for scams or malware. To check a page, it may send Apple and Google a code made from the page's address, not the address itself. Google may see your IP address. Applies to tabs opened after a change.",
  copyCleanLinks: "Copy links without tracking codes",
  copyCleanLinksHelp:
    "On until you turn it off. When you copy or share a link in ro, codes that only identify the click, such as utm_source and fbclid, are left out. Copy link with tracking codes keeps them.",
  applets: "Applets",
  appletsHelp:
    "Web apps you add from their own server. Each runs from a copy on this device and syncs its notes over Tailscale.",
  appletsEmpty: "No applets yet.",
  addApplet: "Add an applet",
  appletPasteHelp: "Make a pairing link on the applet's server and paste it here.",
  appletLinkLabel: "Applet pairing link",
  appletPlaceholder: "ro-applet://pair?…",
  appletInvalid: "That is not an applet pairing link.",
  appletAdd: "Add",
  appletOpen: (name: string) => `Open ${name}`,
  editAppletIcon: (name: string) => `Change the icon of ${name}`,
  appletIconTitle: "Applet icon",
  appletOwnIcon: "Use the applet's own icon",
  /** The picker's no-mark choice in the applet sheet: its own icon shows. */
  appletOwnMark: "Applet's own icon",
  appletOwnIconHelp: (name: string) =>
    `Shows the icon ${name} comes with, or its first letter when it has none.`,
  appletSyncNow: (name: string) => `Sync ${name} now`,
  appletRemove: (name: string) => `Remove ${name}`,
  appletRemoveConfirm: (name: string, unsent: number) =>
    unsent === 0
      ? `Remove ${name}? Its synced notes stay on its server. Its settings and other values kept only on this device are deleted.`
      : `Remove ${name}? ${unsent} ${unsent === 1 ? "note or file" : "notes and files"} on this device ${unsent === 1 ? "is" : "are"} not synced yet and would be lost, with its settings and other values kept only on this device.`,
  appletSyncing: "Syncing…",
  appletUnsent: (n: number) => (n === 1 ? "1 change waits to sync" : `${n} changes wait to sync`),
  appletNotReady: "Not on this device yet: opens once fetched",
  connections: "AI connections",
  connectionsSummary: (applet: string, n: number) => `AI connections (${n}) of ${applet}`,
  connectionsOf: (applet: string, n: number) =>
    `AI connections of ${applet}: ${n === 0 ? "none" : n}`,
  connectionsHelp: (applet: string) =>
    `Lets ${applet} reach an OpenAI-compatible service when its own server is off. The key stays in this device's Keychain; ${applet} never sees it.`,
  connectionsEmpty: "No AI connections yet.",
  edit: "Edit",
  addConnection: "Add an AI connection",
  connectionName: "Name",
  connectionNameHelp:
    "Short and lower-case, such as openai. The applet asks for the connection by this name.",
  connectionBase: "Address",
  connectionBasePlaceholder: "https://api.openai.com/v1",
  connectionBaseHelp: "The service's https address, with its path such as /v1.",
  connectionKey: "API key",
  connectionKeyHelp: "Kept in the Keychain on this device only.",
  connectionKeyKeep: "Leave empty to keep the present key. A new address needs the key again.",
  connectionPasteKey: "Paste the API key",
  connectionAdd: "Add connection",
  connectionSave: "Save",
  connectionEdit: (name: string) => `Edit ${name}`,
  connectionRemove: (name: string) => `Remove ${name}`,
  connectionTokenCap: "Tokens a day",
  connectionRequestCap: "Requests a day",
  connectionCapsHelp:
    "Once either cap is reached, the connection refuses new requests until midnight on this device. Counted on this device only. 0 means no cap.",
  connectionCapInvalid: "Enter a whole number, or 0 for no cap.",
  connectionNoTokenCap: "No token cap: this connection may use any number of tokens a day.",
  connectionNoRequestCap: "No request cap: this connection may make any number of requests a day.",
  connectionToday: (tokens: string, tokenCap: string, requests: string, requestCap: string) =>
    `Today: ${tokens} of ${tokenCap} tokens, ${requests} of ${requestCap} requests.`,
  connectionNoCap: "no cap",
  connectionCapReached: "A daily cap is reached. Requests start again at midnight.",
  connectionRemoveConfirm: (name: string, applet: string) =>
    `Remove ${name}? ${applet} can no longer use it, and its key is deleted from this device.`,
  sync: "Your devices",
  syncHelp:
    "History, rooms and open tabs sync with ro on your Mac over Tailscale. Nothing goes through a cloud.",
  pairTitle: "Pair with your Mac",
  pairScan:
    "On your Mac: ro → Settings → Your devices → Add a device. Then scan the code it shows, here or with the Camera app.",
  scanCode: "Scan code",
  pairingWith: (mac: string) => `Pairing with ${mac}`,
  codeLabel: (code: string) => `Code ${[...code.replace(/\s/gu, "")].join(" ")}`,
  cancelPairing: "Cancel pairing",
  ok: "OK",
  pasteInstead: "Paste a link instead",
  pasteHelp:
    "On your Mac, under the code, choose Show link instead and copy the link. Paste it here.",
  pairLabel: "Pairing link",
  pairPlaceholder: "ro-sync://pair?…",
  paste: "Paste",
  pair: "Pair",
  pairInvalid: "That is not a pairing link for ro.",
  syncEnabled: "Sync history",
  syncNow: "Sync now",
  startOver: "Start over",
  startOverConfirm:
    "Start over takes this phone out of your group for good. It stops syncing until you pair it again. Your history stays on this phone.",
  startedOver: "Started over. This phone is not paired now. Pair it again to sync.",
  groupChanged: "This phone's computer changed its group. Pair again.",
  /** An older build moved the group, in a form this one cannot check. */
  movedByOlder:
    "This group was moved by an older ro. Press Start over on the computer that should be first, then add the others again.",
  outOfGroup: (kind: string, first: string | null) =>
    first
      ? `This ${kind} is no longer in your group. ${first} is the first computer now. To come back, start over, then pair on ${first}.`
      : `This ${kind} is no longer in your group. Another computer is the first computer now. To come back, start over, then pair on that computer.`,
  firstMoved: (kind: string, first: string | null) =>
    first
      ? `${first} is your first computer now. This ${kind} is looking for it and pairs with it by itself when both are on.`
      : `Another computer is your first computer now. This ${kind} is looking for it and pairs with it by itself when both are on.`,
  /** It looks for more than a day: what else the person can do. */
  lookingLong: (kind: string, first: string | null) =>
    `Still looking after a day. Unlink this ${kind} and link it again on ${first ?? "your first computer"}. Start over unlinks it.`,
  /** What typing the code does while this device looks. */
  lookAgainHow: (kind: string) =>
    `Type your current recovery code. This ${kind} then looks for your first computer again at once.`,
  /** The Mac answers, but would not take part in the group's exchange. */
  unproven: (kind: string, mac: string | null) =>
    `${mac ?? "Your Mac"} did not prove that it is still your first computer. This ${kind} sends it no history, tabs or rooms until it does.`,
  twoFirst: (one: string, other: string) =>
    `Two computers say they are first: ${one} and ${other}. Type your current recovery code to choose.`,
  twoFirstUnnamed: "Two computers say they are first. Type your current recovery code to choose.",
  typeCode: "Type the code",
  recoveryCode: "Your current recovery code",
  useCode: "Continue",
  firstSwitched: (kind: string) =>
    `This ${kind} goes by the other first computer now. It pairs with it by itself when both are on.`,
  firstKept: (kind: string) =>
    `This ${kind} goes by that first computer already. The warning is gone.`,
  looksAgain: (kind: string) =>
    `This ${kind} looks for your first computer again now. Leave ro open until it is paired.`,
  codeProblem: {
    character: "This has a letter or sign that is in no recovery code. Check it and try again.",
    length: "This is too short or too long. A recovery code has 56 letters and digits.",
    slip: "One letter or more is not right. Check it and try again.",
    replaced: "A newer code was made since. If you did not make it, use Start over.",
    wrong:
      "This is neither computer's code, as far as this device can find. Check it and try again.",
    failed: "The code was not checked. Try again.",
  },
  /** This device's own row: unpairing leaves the group, for good. */
  leave: "Leave",
  leaveLabel: "Leave the group",
  leaveConfirm:
    "Leave the group? This device stops syncing and leaves for good. To come back, pair it again. History stays on this device.",
  leaveConfirmSignIns:
    "Leave the group? This device stops syncing and leaves for good. To come back, pair it again. History stays on this device. Sign-ins on this device that wait for your Mac will be removed.",
  syncedWith: (mac: string) => `Paired with ${mac}`,
  deviceNameHelp: "Your Mac and your other devices show this name.",
  deviceNameLabel: "Name",
  renameDevice: "Rename",
  renameDeviceLabel: (kind: string) => `Rename this ${kind}`,
  saveName: "Save",
  deviceRenamed: (kind: string, name: string) => `This ${kind} is now called ${name}.`,
  deviceNameProblem: {
    empty: "Enter a name.",
    too_long: "Use 40 characters or fewer.",
    hidden: "Use one line, without line breaks.",
    failed: "The name was not saved. Try again.",
  },
  pairedMac: "Paired with your Mac",
  lastSynced: (when: string) => `Last synced ${inSentence(when)}`,
  neverSynced: "Not synced yet",
  syncOff: "Sync is off",
  macUnreachable: "Mac not reachable. Is Tailscale on?",
  spaces: "Rooms",
  space: "Room",
  newSpace: "New room",
  newSpaceTitle: "New room",
  editSpaceTitle: "Edit room",
  editSpace: (name: string) => `Edit room ${name}`,
  showSpace: (name: string) => `Show room ${name}`,
  spaceName: "Name",
  spaceColor: "Colour",
  spaceIcon: "Icon",
  noColor: "No colour",
  colorN: (n: number) => `Colour ${n}`,
  noIcon: "No icon",
  iconN: (n: number) => `Icon ${n}`,
  keepsEmoji: "The emoji set on your Mac",
  create: "Create",
  save: "Save",
  moveEarlier: "Move earlier",
  moveLater: "Move later",
  deleteSpace: "Delete room",
  deleteSpaceAsk: "Delete room…",
  essentials: "Essentials",
  kept: "Kept",
  openTabs: "Open tabs",
  notSynced: "Not synced yet",
  waitingToSync: "Waiting to sync",
  thisDevice: (kind: string | null | undefined) => (kind ? `This ${kind}` : "This device"),
  devices: "Devices",
  showDevice: (name: string) => `${name}`,
  seen: (when: string) => `Seen ${inSentence(when)}`,
  /** A device's kind and how it stands, in words: "Mac · Seen 5 min ago". */
  deviceLine: (kind: string, state: string) => (kind ? `${kind} · ${state}` : state),
  keepsRooms: (mac: string) => `${mac} keeps your rooms.`,
  noTabsOpen: "No tabs open.",
  otherSpace: "Other",
  spaceOnDevice: (space: string, device: string) => `${space} on ${device}`,
  showAll: (count: number) => `Show all (${count})`,
  showFewer: "Show fewer",
  /** The visible words first, so a voice command that says them finds the button. */
  showAllIn: (count: number, space: string, device: string) =>
    `Show all (${count}), ${space} on ${device}`,
  showFewerIn: (space: string, device: string) => `Show fewer, ${space} on ${device}`,
  noDevicesYet: "Your other devices show here after the first sync with your Mac.",
  linkFirst:
    "Link this device with your Mac to see the tabs open on your Mac and your other devices, and to share rooms. Until then, everything stays on this device.",
  linkInSettings: "Link with your Mac",
  openOnDevice: (title: string, device: string) => `${title}, open on ${device}`,
  addToEssentials: "Add to Essentials",
  keep: "Keep in room",
  keptIn: (shelf: "essentials" | "pinned", space: string) =>
    shelf === "essentials" ? `Added to Essentials of ${space}` : `Kept in ${space}`,
  moveToSpace: "Move to room…",
  moveTitle: "Move to room",
  open: "Open",
  remove: "Remove",
  itemActions: (title: string) => `Actions for ${title}`,
  deleteSpaceTitle: (name: string) => `Delete “${name}”?`,
  removeItemTitle: (name: string, shelf: "essentials" | "pinned") =>
    shelf === "essentials"
      ? `Remove “${name}” from Essentials?`
      : `Remove “${name}” from kept pages?`,
  cannotDelete: (name: string) => `“${name}” cannot be deleted`,
  lastSpace: "It is your only room. Every device keeps at least one.",
  notEmpty: (items: number, tabs: number) =>
    `Careful deletes is on, so only an empty room can be deleted. This one still has ${count(items, "kept page", "kept pages")} and ${count(tabs, "tab", "tabs")} here. Remove them first, or turn careful deletes off in Settings › Your devices.`,
  spreadsTo: (devices: readonly string[]) =>
    devices.length
      ? `It is removed on all your linked devices: ${devices.join(", ")}.`
      : "It is removed on your Mac and all your linked devices.",
  spaceContents: (items: number, tabs: number) =>
    [
      items ? `${count(items, "kept page goes", "kept pages go")} with it` : "",
      tabs ? `${count(tabs, "tab here closes", "tabs here close")}` : "",
    ]
      .filter(Boolean)
      .join(", and ")
      .replace(/^./u, (first) => first.toUpperCase())
      .replace(/.$/u, (last) => `${last}.`),
  restoreHint: (days: number) =>
    `You can restore it for ${days} days from Settings › Your devices › Recently removed.`,
  careful: "Careful deletes",
  carefulHelp:
    "On: a page or room removed on another device stays here as an open tab, and only an empty room can be deleted. Off: a delete on any device removes it everywhere, after a warning. Every linked device shares this setting.",
  recentlyRemoved: "Recently removed by sync",
  recentlyRemovedHelp: (days: number) =>
    `What a delete on any device removed. Your Mac keeps it for ${days} days.`,
  nothingRemoved: "Nothing was removed recently.",
  restore: "Restore",
  restoreNamed: (name: string) => `Restore ${name}`,
  removedOn: (device: string, when: string) => `Removed on ${device}, ${inSentence(when)}`,
  inSpace: (space: string) => `in ${space}`,
  spaceCount: (pages: number) => count(pages, "page", "pages"),
  spacesSynced: (when: string) => `Rooms last synced ${inSentence(when)}`,
  spacesNotSynced: "Rooms have not synced yet.",
  macTooOld:
    "ro on your Mac is from before shared rooms. Update it there to share rooms and tabs; history still syncs.",
  editsWaiting: (n: number) =>
    n === 1 ? "1 change waits to reach your Mac." : `${n} changes wait to reach your Mac.`,
  copyLink: "Copy link",
  copyLinkWithCodes: "Copy link with tracking codes",
  share: "Share…",
  findInPage: "Find on page",
  retry: "Try again",
  loadFailed: "This page did not load",
  // ro's notice in place of a page without https.
  notPrivateTitle: "This page is not private",
  notPrivateBody: "It does not use https, so anyone on the network can read it and change it.",
  notPrivateGoBack: "Go back",
  notPrivateOpen: "Open anyway",
  notPrivateOpenHelp: (host: string) => `Open anyway allows ${host} in this room until ro closes.`,
  copied: "Link copied",
  sidebar: "Sidebar",
  hideSidebar: "Hide sidebar",
  showSidebar: "Show sidebar",
  startTitle: "Where to?",
  startSearch: "Search or enter an address",
  recent: "Recently visited",
  failed: "That did not work. Try again.",
  feedback: "Faults and ideas",
  feedbackHelp:
    "Write it here and read every word first. Nothing is sent until you open GitHub, and your report there is public.",
  reportFault: "Report a fault…",
  suggestFeature: "Ask for a feature…",
  reportFaultTitle: "Report a fault",
  suggestFeatureTitle: "Ask for a feature",
  reportAfterScreenshot: "Offer a report after a screenshot",
  reportAfterScreenshotHelp:
    "After you take a screenshot in ro, a small bar asks if you want to report a fault. ro does not see the screenshot: you pick it yourself.",
  /** The bar a screenshot brings, when the setting above is on. */
  screenshotOffer: "Report a fault with this picture?",
  screenshotReport: "Report a fault",
  screenshotClose: "Close",
  /** The report form's words, as the Mac's English catalog has them, but for touch. */
  report: {
    questions: {
      fault: ["What happened?", "What did you expect?", "How can we make it happen again?"],
      feature: ["What do you want to do?", "Why?"],
    },
    titleLabel: "Title",
    titleHint: "Taken from the first line of your first answer. You can change it.",
    titleMissing: "Write a title, or answer the first question.",
    evidence: "Add to the report, if you want",
    addDevice: "Add device info",
    deviceText: "The device info that would be added",
    deviceReading: "Reading the device info…",
    deviceUnavailable: "The device info is not available.",
    addCrash: "Add the crash note",
    crashText: "The crash note that would be added",
    picture: "Picture",
    pictureAdd: "Add a picture…",
    pictureHint: "Pick a screenshot from Photos, or paste one here.",
    pictureAlt: "The picture you added",
    pictureRemove: "Remove picture",
    pictureAdded: "Picture added.",
    pictureRemoved: "Picture removed.",
    pictureNote:
      "When you open GitHub, ro copies this picture. You paste it into the page there. ro does not upload it.",
    pictureUnreadable: "ro could not read this picture. Try another one.",
    pictureTooBig:
      "This picture is too big for GitHub, which takes up to 10 MB. Try a smaller one.",
    preview: "This is what will be sent",
    previewTitle: "Title, as sent",
    previewBody: "Text, as sent",
    crashShortened: "The crash note was shortened to fit in a link.",
    tooLong:
      "This is too long for a link. When you open GitHub, ro copies your words, and you paste them into the page there.",
    githubNote: "This opens GitHub. You need a GitHub account. Your report will be public.",
    cancel: "Cancel",
    open: "Open GitHub",
    pasteTitle: "Now paste it on GitHub",
    pastePicture: "Your picture is copied. Paste it into the page that opens.",
    pasteWords:
      "Your words are too long for a link, so ro copied them. Paste them into the page that opens.",
    pasteBoth:
      "Your words are too long for a link, so ro copied them. Paste them into the page that opens. Then add your picture on that page.",
    copyFailed: "ro could not copy it. Press the button again to try once more.",
    copyPicture: "Copy picture again",
    copyWords: "Copy words again",
    copied: "Copied.",
    done: "Done",
  } satisfies ReportWords,
  pencil: "Apple Pencil",
  pencilHelp: "Pages hear a double-tap or squeeze of Apple Pencil. Try it on a test page.",
  pencilTest: "Open Pencil test",
  keyboard: "Keyboard and trackpad",
  keyboardHelp:
    "Hold Command to see every shortcut. Command-T opens a tab, Command-W closes it, Command-L the address, Control-Tab the next tab, Shift-Command-L the sidebar. In an applet, Option-Command-B goes back to ro and Option-Command-T shows the rooms and applets. With panes on iPad, Option-Command-[ and ] focus the previous and next pane, Control-Command and an arrow focus the pane that way, and Shift-Option-Command and an arrow move the nearest divider. Tab moves between controls and Escape closes a panel. Secondary-click a tab for more.",
  keyboardTest: "Open keyboard and trackpad test",
  tabActions: (title: string) => `Actions for ${title}`,
  duplicateTab: "Duplicate tab",
  openBeside: "Open beside",
  openBelow: "Open below",
  openAppletBeside: (name: string) => `Open ${name} beside`,
  openAppletBelow: (name: string) => `Open ${name} below`,
  appletActions: (name: string) => `${name} actions`,
  closePane: "Close pane",
  exitSplit: "Exit split view",
  /** A pane's name for VoiceOver, as a region. */
  paneLabel: (name: string) => `Pane: ${name}`,
  /** The button that makes a pane that is not focused the focused one. */
  focusPane: "Focus this pane",
  focusPaneNamed: (name: string) => `Focus pane: ${name}`,
  newTabPane: "New Tab",
  // Privacy per room: the same options and words as the Mac's room editor.
  roomPrivacyHelp: "Changes apply as pages load. Open pages do not reload.",
  protectionOption: {
    round_page_size: "Round page size",
    strict: "Strict",
    tracking_codes: "Remove tracking codes",
    cookie_banners: "Block cookie banners",
    https_warning: "Warn before pages without https",
    forget_on_quit: "Forget when ro closes",
  },
  protectionAppSetting: (on: boolean) => (on ? "Use app setting (On)" : "Use app setting (Off)"),
  protectionOn: "On",
  protectionOff: "Off",
  protectionStrictOn: "On (strict)",
  protectionStrictReason: "Strict turns this on.",
  protectionStrictCovers:
    "Strict turns on Remove tracking codes, Block cookie banners and Warn before pages without https.",
  protectionHeld: (kept: readonly string[]) =>
    `Your Mac no longer sends this room's privacy settings, so this device keeps them: ${kept.join(", ")}.`,
  protectionKept: (option: string, on: boolean) => `${option} ${on ? "on" : "off"}`,
  useAppProtection: "Use app settings for this room",
  useAppProtectionAskTitle: (space: string) => `Use app settings in ${space}?`,
  useAppProtectionAskBody:
    "This room's pages lose the privacy settings this device kept. Open pages do not reload.",
  useAppProtectionConfirm: "Use app settings",
  // Forget on quit, per room: asked before it turns on.
  forgetHelp:
    "Off at first. When ro starts again after it closed, this room's cookies and site data are wiped before its pages open. History, bookmarks, passwords and passkeys stay.",
  forgetShared: "Another room with the same sign-ins forgets, so this one does too.",
  forgetAskTitle: "Forget this room when ro closes?",
  forgetAskBody:
    "When ro closes, this room forgets its sign-ins and site data. You will be signed out of the sites in this room each time.",
  forgetAskShared: (rooms: readonly string[]) =>
    `These rooms use the same sign-ins and forget too: ${rooms.join(", ")}.`,
  forgetAskTabs:
    "Tabs stay open and load again signed out. History, bookmarks, passwords and passkeys stay. Your Mac forgets this room when it quits, too.",
  forgetAskConfirm: "Turn on",
  forgetChosen: "Forget when ro closes is on once you save.",
  // The page menu in a strict room.
  strictRoom: "Strict room",
  strictRoomHelp:
    "On iOS and iPadOS 27 or later, links to other sites do not say where you came from, and sites are asked not to sell or share your data. A form you send to another site still tells it. Tracking codes are removed, and listed cookie consent scripts are stopped while ad and tracker blocking is on. Pages without https show a warning first.",
  strictTurnOff: "Turn off strict for this room",
  strictTurnedOff: "Strict is off for this room. It applies as pages load.",
  // Sign-ins per space.
  signIns: "Sign-ins",
  signInsMain: "Main",
  signInsNew: "New sign-ins…",
  signInsHelp: "Sites in this room keep their own sign-ins.",
  signInsName: "Name for the new sign-ins",
  signInsAdd: "Add",
  signInsSettingsHelp:
    "Each set keeps its own sign-ins, apart from Main. Only the names sync; sign in once on each device.",
  noSignIns: "No sign-ins of their own yet. Pick “New sign-ins…” when you edit a room.",
  signInsOf: (name: string) => `${name} sign-ins`,
  signInsUsedBy: (spaces: readonly string[]) =>
    `Used by ${spaces.join(", ")}. Give ${spaces.length === 1 ? "that room" : "those rooms"} other sign-ins to delete these.`,
  signInsUnused: "No room uses these sign-ins.",
  signInsWaitingTitle: "Sign-ins not available",
  agentWork: "Agent work",
  runsOn: (name: string, kind: string | null) => `Runs on: ${kind ? `${name}, ${kind}` : name}`,
  runsOnIfOff: (name: string, fallback: string, order: readonly string[]): string | null =>
    fallback === "usual"
      ? `If ${name} is off: Use my usual order`
      : fallback === "none"
        ? `If ${name} is off: Don't use another computer`
        : fallback === "order"
          ? order.length
            ? `If ${name} is off: Try ${order.join(", then ")}`
            : `If ${name} is off: Don't use another computer`
          : null,
  runsOnHelp: "Change where it runs in this room's settings on a computer.",
  keysOf: (set: string, on: readonly string[]) =>
    on.length === 0
      ? `Keys: ${set}. No computer has keys for this set.`
      : on.length === 1
        ? `Keys: ${set}. Keys are on ${on[0]} only.`
        : `Keys: ${set}. Keys are on ${on.join(", ")}.`,
  /** The set, or the only computer with its keys, has no name that reads. */
  keysUnnamed: (on: readonly string[]) =>
    on.length === 0
      ? "Keys: a key set without a name."
      : `Keys: a key set without a name. Keys are on ${on.join(", ")}.`,
  keysHolderUnnamed: (set: string) => `Keys: ${set}. Keys are on a computer without a name.`,
  keysEnded: "Keys: this room's key set ended. Its agent work waits until you choose other keys.",
  runsOnLater: "An iPhone or iPad cannot start agent work yet. Start it in ro on a computer.",
  signInsWaiting:
    "This room's sign-ins are not available. Update ro on your Mac, or wait until it is reachable.",
  useMainSignIns: "Use Main sign-ins here",
  useMainAskTitle: (space: string) => `Use Main sign-ins in ${space}?`,
  useMainAskBody: (tabs: number) =>
    tabs === 1
      ? "Its tab here opens with this device's Main sign-ins. You may be signed out there."
      : `Its ${tabs} tabs here open with this device's Main sign-ins. You may be signed out there.`,
  useMain: "Use Main",
  rename: "Rename",
  renameNamed: (name: string) => `Rename ${name}`,
  deleteNamed: (name: string) => `Delete ${name}`,
  newName: "New name",
  move: "Move",
  change: "Change",
  delete: "Delete",
  moveAskTitle: (space: string) => `Move to ${space}?`,
  moveAskBody: "It uses other sign-ins. The page reloads and you may be signed out there.",
  loginAskTitle: (space: string) => `Change sign-ins of ${space}?`,
  loginAskBody: (tabs: number) =>
    tabs === 1
      ? "Its open tab here reloads and you may be signed out there."
      : `Its ${tabs} open tabs here reload and you may be signed out there.`,
  deleteSignInsTitle: "Sign out of these sites?",
  deleteSignInsBody: "These sign-ins will be removed.",
  deleteSignInsSpread: (name: string) =>
    `“${name}” is deleted on your Mac and all your linked devices.`,
  householdList: "Every device",
  householdThis: "This device",
  householdKeepsRooms: "Keeps your rooms",
  householdNotHeard: "Not heard from yet",
  householdFirst: "Your first computer",
  /** A name a device gave itself, said as its claim: the title of its row, and
   *  the same inside a sentence. */
  householdCallsItself: (name: string) => `calls itself “${name}”`,
  claimedDevice: (name: string) => `“${name}” (calls itself so)`,
  /** A key set's name another computer gave it. */
  claimedSet: (name: string) => `“${name}” (named on another computer)`,
  /** Under another device: only the first computer removes it. */
  removeOnFirst: (computer: string | null | undefined) =>
    computer ? `Remove it on ${computer}.` : "Remove it on your first computer.",
  /** Under a computer this device was introduced to: it needed no new code. */
  knownThrough: (computer: string) => `Known through ${computer}`,
  /** A device's kind in words, from the word it says. */
  kindName: (kind: string | null | undefined) => {
    switch ((kind ?? "").toLowerCase()) {
      case "mac":
        return "Mac";
      case "windows":
        return "Windows PC";
      case "linux":
        return "Linux computer";
      case "iphone":
        return "iPhone";
      case "ipad":
        return "iPad";
      default:
        return "Device";
    }
  },
} as const;
