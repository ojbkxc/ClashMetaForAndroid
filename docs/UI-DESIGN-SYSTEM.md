# Android UI design system

The goal is a quiet, contemporary, ChatGPT-inspired interface, not an imitation of its branding. Treat the native screen layout and interaction hierarchy as the design system; changing the accent color or corner radius alone is insufficient.

## Visual hierarchy

- Use the light white / dark charcoal window background as the primary canvas. Prefer open sections and an occasional subtle surface to nested, elevated cards. Avoid gradients, ornamental borders and persistent decoration.
- Use theme-aware primary and secondary text; use the high-contrast dark/light filled action for the single primary action. Keep green/amber/red for actual status and warnings, never for decoration alone. Status must also have a textual label.
- Prefer sentence-case labels, concise descriptions, consistent start/end alignment, 16–20 dp primary page insets, 8–12 dp related-item spacing and comfortable separation between sections. Prefer 16–20 dp corner radii for content cards. Controls must remain readable with localized strings and large system fonts.
- Interactive regions should be at least 48 dp when possible; keep pressed, focus, disabled and selected states distinct without depending on color alone. Use familiar outline icons with accessible text or content descriptions. Do not remove necessary actions to make screens look clean.

## Shared implementation tokens

- The ui_page_inset token is 16 dp and the shared related-item / section spaces
  are 8 and 12 dp. A card has an 18 dp radius, standard raised-free actions
  use 20 dp corners, and input/dialog corners remain 16/20 dp. The existing
  48 dp minimum touch target is independent of a control's visible capsule
  or glyph.
- Shared AppTextAppearance styles define scalable title (20 sp), body (16 sp),
  section/action (14 sp), secondary (13 sp) and caption (12 sp) text. Base
  activity, full-screen dialog and bottom-sheet themes share these styles,
  with the same neutral light/dark palette and semantic status colors.
  Chinese, other locales and system text scaling remain supported.
- Generic editor rows use the same type and inset tokens. The bottom-sheet
  handle is decorative; reducing its padding does not shrink actionable
  controls. Alert dialogs retain native button behavior and rounded corners.
- Keep page-specific decisions where they are already intentionally responsive:
  the 132 dp digital-globe connect control, 2/3-column route grid, account/subscription
  geometry and explicit advanced settings are not overridden by a global token.
- The standalone routing page keeps its Configured/Common/All scopes and
  verified-save focus. Measured add-website text width and a reserved editable
  search width determine whether search and Add website share one row.
  At narrow widths or large fonts they stack without hiding a control.
  Search, service and reset behavior are independent of this geometry.
- Shared toolbar motion uses 150 ms only when there is a real visual state
  change. A flat toolbar no longer allocates a no-op animation on scrolling;
  respect the platform animator setting. Do not force new window animation
  styles over native dialogs or add continuous decorative motion.

## Interaction hierarchy

| Screen | Primary experience | Preserve |
| --- | --- | --- |
| Home | One obvious next action; current connection and mode in plain language | Real connection state, onboarding, subscription and navigation |
| Proxy | Accessible mode switch and purpose groups, with actual selected state | Two columns by default; three by gesture; direct node RTT and website-test latency must remain distinct |
| Profiles | Clear add/import action, readable active subscription | Existing configuration, validation, safe deletion and update |
| Settings | Open, scannable sections and progressively disclosed advanced settings | Every original setting and Root consent |
| Panel/help/logs/files | Consistent native rows, buttons and confirmation surfaces | Native security, accurate data, error states, protected credentials and logs |

## Review gate

Compile resources and the arm64 release package; preserve functional tests. Review light and dark mode, narrow screens (320–360 dp), normal and large font sizes, all supported locales, connection states, empty/loading/error states, keyboard and scrolling behavior. On a real device, check the Home → Proxy → Settings → Profiles path and the primary dialogs. Static XML checks or successful compilation do not substitute for this device review. Do not claim visual/device acceptance without evidence.

## Responsive details

- The home account/settings header stays visible while connection and subscription details scroll. The header and readable body use the same centered maximum page width (600 dp, including side insets), based on the measured window rather than display size; split-screen returns to phone gutters.
- Settings, nested preference pages, secondary list/detail pages (Profiles, Files and its action sheet, Providers, Properties, New Profile, Access Control search, Crash logs, Logs) and both tabs of the standalone routing page use the same centered 600 dp readable width. Preserve every advanced control and actual value.
- Proxy toolbar actions stay fixed; the remaining controls scroll when height is constrained so the node list retains room. This does not change the default two columns, pinch gesture, mode selection or test behavior.


## Home and node directory refinements

- A confirmed account plan may prefix the active node, but unknown plans are
  omitted. Subscription/configuration labels and account email are not plans.
  Reserve independent space for a measured entrance latency; keep the node's
  final route identifier visible and provide the complete name to accessibility.
- Connection and rule/global controls acknowledge the actual observed state;
  no animation or progress indicator implies that a request has succeeded.
  The power button remains the sole normal connect/disconnect action. Mode
  changes, card selection and update feedback must follow real receipts.
- Region chips use compact visuals and a minimum 48 dp hit area. Show only
  recognized regions represented in the loaded subscription/group snapshot.
  Counts are based on distinct loaded names; name-based categories are not
  GeoIP results. Keep search combinable, current selection discoverable, and
  full-region controls accessible on narrow windows.
- Never label a failed measurement as an offline node; keep direct and website
  observations separate. If a requested operation exposes only batch-level
  feedback, do not fabricate individual completion or a percentage.
- For acceptance, include 320, 360, 393 and 412 dp widths; system font scales
  1.0, 1.3 and 1.5; light/dark; two/three-column preference and actual adaptive
  geometry. Rendered design illustrations, static tests, unit tests and real
  device/emulator captures are separate evidence, not interchangeable.

## Settings and app routing

- Home shows the full observed exit IP next to the node when available. Traffic usage starts collapsed to its heading when the home screen is created. The title and adjacent chevron form one disclosure control. Collapse to the heading alone, closing any connection snapshot and retaining the ranking period. Keep the clear button outside this target. The card has three inline tabs with the same underline and 48 dp targets. Apps and Websites retain their selected period. The D/M/L chips and broom share 48 dp square targets and 18 dp artwork at standard font size. Enlarge the chip background for larger fonts. Connections shows a current snapshot with manual refresh in place of the period and clear controls. Display up to five rows at a time, with destination, app, counters and bars relative to the largest visible total. Tapping a row expands rule, route and speed in the card. Keep the screen secure while viewing connections, discard the snapshot on exit or loss of the verified foreground profile, and expire it after 45 seconds.
- App settings show
  appearance, language and startup behavior first. The “Icons and notifications”
  row expands to show launcher visibility, recent apps and notification options.
  Its accessible state follows the disclosure arrow.
- Network settings show one App routing row with the saved VPN scope. Refresh
  it when the page becomes visible again. Omit the summary if reading fails.
  The editor uses the same three mode names and explains what selecting an
  app does. The scope applies to both Rule and Global modes.
- Keep Search and More in the toolbar. Place one “Save and apply” button below
  the scrolling list and above the system navigation inset. Back discards edits.
  A failed save keeps the editor open. Saved scope changes take effect on
  reconnect. A reconnect request alone does not confirm a working connection.
- In Rust builds, show network repair only for incompatible stored settings.
  Require a disconnected session and explicit confirmation. Check the write
  result and read back the settings before refreshing the page. Show a retry
  message on failure.

## Service routing page

- Keep the fixed Rule-only entry beside proxy region filters. Routing opens a
  dedicated page, not a second stacked catalog sheet. Show a compact search and
  add-website action, then the three main scopes: Configured, Common, All.
  Group results by Mainland China, Hong Kong and Overseas. Use the same
  horizontal chip row for region and category. A region can be combined
  with Banks or Websites. Tap it again to clear that region or use All
  to clear both filters. A nonempty search spans all regions, aliases,
  website hosts and saved routes, with the All scope indicated.
- Each website shortcut shows its exact host in the row, route picker and
  confirmation. Only the existing confirmed website editor can save it.
  Reuse the same row when that host was already added manually. Unlisted
  saved hosts remain under Custom websites without an inferred region.
- Saved rows show their chosen target, inherited category if applicable, and
  loaded/pending/reselect/unverified status. On an exact verified write receipt,
  clear incompatible filters, expose the configured entry and highlight that
  stable row. A removed custom rule has no row to highlight. Retain position
  on ordinary refresh and show no synthetic connection or application success.
- Restore all is in the top-right more menu, with confirmation; single-service
  restore remains at the top of its target choices. A short on-page note retains
  subscription-first/Rule-only semantics, while the full explanation is in Help.
- Routing rows use a 32dp decorative icon. App and website icons keep their
  original colors in both themes. Category defaults and unknown sites use
  themed line icons. Sources are recorded in
  design/src/main/assets/licenses/purpose-service-icons.txt.
  Match saved website IDs against exact hosts and explicitly declared suffixes
  from the local catalog. Never fetch icons or infer a brand from a display name.
  The row owns the touch target and the accessible name.
- The Apps tab on the standalone routing page shares the same 600 dp readable
  width, soft-surface search bar with a 48 dp clear button, ripple-preserving
  filter pills, full-width rows with 32 dp app icons (themed fallback for
  uninstalled/unavailable icons), semantic status coloring alongside status
  text, row-owned accessibility descriptions, and toolbar refresh busy state
  synchronization.

### Android app routing feedback

After verified persistence, distinguish settings requiring no reconnect, changes pending the next connection, a requested restart and a required manual reconnect. A restart request does not confirm VPN connectivity.
