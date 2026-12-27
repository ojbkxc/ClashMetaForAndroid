# Android UI design system

The goal is a quiet, contemporary, ChatGPT-inspired interface, not an imitation of its branding. Treat the native screen layout and interaction hierarchy as the design system; changing the accent color or corner radius alone is insufficient.

## Visual hierarchy

- Use the light white / dark charcoal window background as the primary canvas. Prefer open sections and an occasional subtle surface to nested, elevated cards. Avoid gradients, ornamental borders and persistent decoration.
- Use theme-aware primary and secondary text; use the high-contrast dark/light filled action for the single primary action. Keep green/amber/red for actual status and warnings, never for decoration alone. Status must also have a textual label.
- Prefer sentence-case labels, concise descriptions, consistent start/end alignment, 16–24 dp page insets, 8–12 dp related-item spacing and comfortable separation between sections. Controls must remain readable with localized strings and large system fonts.
- Interactive regions should be at least 48 dp when possible; keep pressed, focus, disabled and selected states distinct without depending on color alone. Use familiar outline icons with accessible text or content descriptions. Do not remove necessary actions to make screens look clean.

## Interaction hierarchy

| Screen | Primary experience | Preserve |
| --- | --- | --- |
| Home | One obvious next action; current connection and mode in plain language | Real connection state, onboarding, subscription and navigation |
| Proxy | Accessible mode switch and purpose groups, with actual selected state | Two columns by default; three by gesture; direct node RTT, not internet-test latency |
| Profiles | Clear add/import action, readable active subscription | Existing configuration, validation, safe deletion and update |
| Settings | Open, scannable sections and progressively disclosed advanced settings | Every original setting and Root consent |
| Panel/help/logs/files | Consistent native rows, buttons and confirmation surfaces | Native security, accurate data, error states, protected credentials and logs |

## Review gate

Compile resources and the arm64 release package; preserve functional tests. Review light and dark mode, narrow screens (320–360 dp), normal and large font sizes, all supported locales, connection states, empty/loading/error states, keyboard and scrolling behavior. On a real device, check the Home → Proxy → Settings → Profiles path and the primary dialogs. Static XML checks or successful compilation do not substitute for this device review. Do not claim visual/device acceptance without evidence.

## Responsive details

- The home account/settings header stays visible while connection and subscription details scroll. The header and readable body use the same centered maximum page width (600 dp, including side insets), based on the measured window rather than display size; split-screen returns to phone gutters.
- Settings and nested preference pages use the same readable width and themed monochrome navigation icons. Preserve every advanced control and the actual values.
- Proxy toolbar actions stay fixed; the remaining controls scroll when height is constrained so the node list retains room. This does not change the default two columns, pinch gesture, mode selection or test behavior.
