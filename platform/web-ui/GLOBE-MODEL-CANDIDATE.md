# Shared cold-blue Earth: read-only WebUI

This isolated rendering candidate is based on 4b2780b4843f65185beeaaa7e5f0be1ffa86510e.
It retains the existing Android control stack and WebUI OFFLINE entry. The
globe is a 132px decorative, read-only status visualization, not a power
button. It has no power glyph, point-grid Earth, background spin, host
transport, operation controls or network map requests.

## One atlas and one texture

The atlas exporter derives globe-atlas.mjs from the canonical Android
HomeGlobeAtlas.kt (Natural Earth 5.1.2: see ../../docs/HOME-GLOBE-ATLAS.md).
All 1,986 signed hundredth-degree/integer values are packed in little-endian
int16 with the original source SHA256, rather than maintaining another list.

The 512 × 256 texture (33,753 bytes) is byte-identical to the reviewed
Android candidate `design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg`.
It depicts historical NASA Blue Marble Next Generation imagery, July 2004,
with topography and bathymetry, equirectangular WGS84 sampling. It is not
current satellite imagery. The source NASA JPEG SHA256 is
`4f4240673a3a1b173d61b92ca4b07bac5fd17059ea5f725ba6da5a9c5386b7ba`;
the shared packaged texture SHA256 is
`5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2`.
The canonical Android resource is the only checked texture input to the
Web exporter. There is no external image, map SDK, tile service, location
request, or independent color-adjusted artwork.

After the coordinated Android texture merge, run from the repository root:

    python tools/globe-atlas/export_web_globe_atlas.py --check
    python tools/globe-atlas/export_web_globe_texture.py --check

The texture exporter also accepts an explicit reviewed Android candidate
resource path with --android and validates the pinned byte length/digest.
The browser loads the local static JPEG, performs cell-centered sampling
with antimeridian wrapping and polar clamping, and uses the shared Android
sphere radius, camera, final cold-blue (verified) or unchanged cold-gray
(neutral) lighting. The shared cold-blue grade lifts the shadow, broadens
the blue atmospheric rim and compresses bright ice highlights without
painting new geography or changing the neutral rendering.
It caches the static raster per camera/state/backing size, bounded at 264px.
Only the bounded translucent overlay is redrawn on a real motion event.

## Actual scope and truthfulness

Only a normalized, admitted owner/session projection from the existing
ProjectionSessionFence supplies geographic data. The production WebUI still
has no host adapter and mounts OFFLINE. It displays a neutral texture with
zero region markers and no animation. No dormant directory may be implied
unless a future adapter actually verifies that directory.

- A ready catalog contributes only actual leaf members classified by exactly
  one declared, known ISO region. Ambiguity, groups, unknown IDs, and
  name-inferred regions are excluded. Every accepted region is represented
  by a low-light point or deduplicated front/rear-rim cluster (at most 24
  front and 12 rear marker slots, 36 total); closed clusters and rear rings indicate
  approximate labels, never precise physical coordinates.
- An actual selected opaque leaf ID must have one known region, verified
  host access, known mode and no pending operation before it becomes a
  highlighted center. Verified Ready may be blue without a current marker.
- Only when that center is known may at most two front schematic arcs appear.
  They are geometric relationships, not measured routing paths. A real
  positive aggregate event may move one particle per arc, or pulse the
  known center when no front arc exists. There is no per-route traffic
  dataset, public IP, GeoIP, device location or network route claim.
- Pure AggregateTrafficPulse accepts consecutive same-scope real cumulative
  u64 values and a trusted monotonic arrival timestamp. First, missing,
  reset, unchanged, decreasing, stale, reversed-time or >2.5s-gap samples
  cannot initiate motion. Owner/profile/revision/generation/mode/selection/
  confirmed-region membership changes require a new baseline; replays cannot
  reset the high water mark and present old bytes as new.
- PULSE_MS=1000 / FRAME_MS=40 bound the transient overlay per positive
  event, with no idle timer. Hidden/offscreen, blur, reduced motion, page
  change or disposal cancel animation and clear its baseline; no auto-resume.
  Without IntersectionObserver, motion remains disabled. Nothing is persisted.

## Verification

    cd platform/web-ui
    node --test tests/globe-model.test.mjs tests/globe-texture.test.mjs tests/model.test.mjs tests/static.test.mjs
    python tests/browser_test.py --screenshots /optional/output/directory

The 64 Node model/static tests include full canonical atlas parity,
exhaustive 249 × 249 region coverage and marker bounds, deterministic
particle-buffer and camera geometry, texture digest/seam/alpha, admitted
owner/session projection, unknown/ambiguity, and exact cumulative u64
delta gating. Chromium checks actual offline and watermarked synthetic
HTML/CSS/Canvas, responsive theme/font/keyboard, texture and zero-idle-frame,
event-bounded overlay, reduced motion, visibility and cleanup. These are
real local browser visuals with synthetic data, not a measured live proxy
or network engine, device, battery or authenticated host result. The test
fixture is excluded from the production deployment allowlist.
