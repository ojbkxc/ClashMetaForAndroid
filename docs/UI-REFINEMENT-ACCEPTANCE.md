# Android UI refinement review gate

This review is a UI-only change on top of main commit `e6e87d3` (v2.0.3,
build code 200043). Do not change
the networking, protocol, subscription/account, routing or selection semantics,
update/version, or the protected release workflow for this review.

## Evidence that is reproducible without an Android device

Run `SharedUiAcceptanceTest` and `ResponsiveUiMatrixTest` alongside the
screen-specific tests. The shared
test checks:

- Shared card/sheet radii in the 16–20 dp range, 16–20 dp page margins where
  applied, and 48 dp minimum tab/action/editor targets. The delete affordance
  remains a 24 dp glyph inside a 48 dp target.
- The actual light and dark palette: all text primary, secondary, success,
  warning and error colors on neutral canvas/card/pill surfaces have a
  contrast ratio of at least 4.5:1; interactive field outlines have at least
  3:1. Disabled and decorative colors are not described as text colors.
- The existing pure layout geometry and grid preference models at 320, 360,
  393 and 412 dp, at font-scale 1.0, 1.3 and 1.5 and with several plausible
  gutter inputs. The default stays two columns. Three columns are used only
  when the measured pane fits; large-font fallback must not overwrite the
  saved three-column preference.
- The responsive matrix executes the production geometry helpers at each
  portrait width and its synthetic landscape counterpart (2:1 dimensions),
  all three font scales, and both saved grid preferences. It checks finite
  card width and independent footer allocation, conditional stacking, the
  scrolling controls/list height budget, and a fixture long plan moving
  below the node. It does not measure Android glyphs: footer text widths and
  title measurement callbacks are explicit synthetic fixtures.

These tests do **not** execute Android layout or measure text, clipping,
scrolling, accessibility services, animation frames, or the IME. A successful
ARM64 build is compile evidence only, not device acceptance.

The existing **Build Debug** workflow compiles the exact source, runs the JVM
tests and builds an unsigned ARM64 release artifact without publishing a
version. Do not dispatch Build Release for this UI-only review.

## Device acceptance matrix (not satisfied by the model tests)

For each width × font scale × light/dark setting below, use an ARM64 test
device or emulator (not a customer's phone). If using an emulator, verify that
it really runs the project's ARM64 APK; an x86-only emulator cannot be counted.
Record the device/Android version, measured window width, font scale, screen
state, and comparison screenshot for every case.

| Window width | Font scales | Theme | Required |
| --- | --- | --- | --- |
| 320 dp | 1.0 / 1.3 / 1.5 | light / dark | 6 cases |
| 360 dp | 1.0 / 1.3 / 1.5 | light / dark | 6 cases |
| 393 dp | 1.0 / 1.3 / 1.5 | light / dark | 6 cases |
| 412 dp | 1.0 / 1.3 / 1.5 | light / dark | 6 cases |

Run the following checks in all 24 portrait combinations, then rotate to
landscape and repeat each check (48 combinations total, before/after captures
for each). Record both measured window dimensions; a real device's landscape
window may not be the synthetic 2:1 ratio tested by the model. The same fixture
must be used for baseline and candidate. Do not count an illustrative render
as any one of these cases:

1. Home: logged out and logged in, with and without a bound subscription,
   known/missing/long plan name, long numbered node name, zero/nonzero balance.
   Connect/disconnect only via the power button; mode indication matches the
   confirmed state. Verify connecting, disconnecting, failure, and switching
   states. A long plan moves to the auxiliary line before the node/latency are
   sacrificed. Both direction values stay aligned while numbers change.
2. Proxy: two-column default, inward pinch to three when supported, outward
   pinch to two; rotation and split screen preserve the preference. Regions
   appear only when present in the active group, fixed expansion is shown only
   for measured overflow, counts are group-scoped, selecting a region scrolls
   it into view, and search/region clear independently and together.
3. Node cards: test long names with suffixes `1` and `2`, stock AnyTLS / HY2 /
   VLESS, selected and unselected, unknown, failure, fresh endpoint RTT and
   website measurement. Confirm pending node selection never changes the
   confirmed check before readback, and a failed action preserves prior
   selection. No one-off measurement result implies permanent offline state;
   no fake progress or telemetry.
4. Subscription: verify expiry colors, long titles, usage bars and percentages,
   add/import/sync entry access, in-progress feedback, no record, failed sync.
   Open the link sheet, raise the keyboard, paste a fixture HTTPS URL with
   dummy token, check the visible import button, advanced options, editable
   name and safe error text. Never capture a screenshot containing a real
   token.
5. Settings, network settings, purpose routes, logs/about, secondary pages:
   test scroll, back, focus states, advanced disclosure and confirmation
   controls. Logs still offer full export/clear; no removed redundant action
   returns. Include keyboard navigation and TalkBack.
6. Repeat transient feedback with the system's animation duration scale disabled:
   static status/selection must remain understandable and no persistent
   decorative animator should run.

7. At the 320dp / 1.5× stress case and at landscape short heights, use actual
   Android Canvas screenshots of long numbered node labels and latency/status
   combinations (not merely mock View data), scroll to the first and last rows,
   and issue both pinch directions while ensuring selection and mode are unchanged.
   For the routing, subscription, settings and log pages, verify top actions and
   the last list item/primary button can both be reached with the keyboard open.
   Exercise a short webpage/domain fixture without exposing an actual URL token.

Compare the exact baseline and candidate on the same device/configuration with
synthetic or authorized test configurations. Explicitly label design
illustrations as illustrations; never replace actual screenshots or measurements
with a simulated device result.
