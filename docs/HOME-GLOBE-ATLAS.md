# Offline home globe artwork geometry

The globe is a decorative 2.5D control, not a geographic dashboard or
connection proof. No map SDK, tile fetch, GeoIP, device position, node
address, user account or external request is involved at runtime.

## Data provenance and reproduction

Generated `HomeGlobeAtlas.kt` is a small source-only derivative of
[Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/), whose
Terms of Use place its raster and vector map data in the public domain.
The fixed official **v5.1.2** files, consumed offline after download:

| Dataset | SHA-256 of original GeoJSON |
| --- | --- |
| [ne_10m_admin_0_map_units.geojson](https://github.com/nvkelso/natural-earth-vector/blob/v5.1.2/geojson/ne_10m_admin_0_map_units.geojson) | `57da82be755f4afccd8f3b14251bb2752f5df1395f47d2d86f817470c4a48862` |
| [ne_110m_land.geojson](https://github.com/nvkelso/natural-earth-vector/blob/v5.1.2/geojson/ne_110m_land.geojson) | `9e0729ee253ca7d7a5c4ae9395fb1902264c5377c52e224d13dd85010e2835d9` |

Map Units `ISO_A2_EH` and the supplied `LABEL_Y, LABEL_X` labeling points
cover 248 of 249 ISO 3166-1 alpha-2 entries directly. For subdivided map
units the generator selects the explicit main/representative map unit
listed in its source (e.g. contiguous United States, mainland France,
England, Brussels), not an outlying overseas fragment. The one dispersed
island aggregate UM uses the Midway Islands label from the same dataset as
a representative. These are **approximate label / illustration points**,
not precise centroids, capital locations, network endpoints, or claims
about political status. No boundaries are drawn. The exact standardized
249 alpha-2 set comes from the local iso-codes ISO 3166-1 table
(`/usr/share/iso-codes/json/iso_3166-1.json`, file SHA-256
`f01b812b57fba9f31ff621bf33e7c7570a01964dbeb5be2167e94decf538c89f`).
Only codes, not names/translations from that table, are used.
Coordinates round to 0.01 degrees, appropriately coarse for decoration.

Physical land is sampled using a staggered approximately equal-area 4°
grid and point-in-polygon against the official 110m layer. This produces
744 land dots globally, not country borders or sovereign polygons.
Both packed source arrays store signed hundredths of a degree as shorts;
the generated file is approximately 15 KB of Kotlin source. The original
large map-unit/land GeoJSON and other third-party files are not shipped.

Reproducible generation (all inputs local; hashes validated):
```sh
python tools/globe-atlas/generate_home_globe_atlas.py mapunits.geojson land.geojson \
    iso_3166-1.json design/src/main/java/com/github/kr328/clash/design/model/HomeGlobeAtlas.kt
```

## Scene contract

`HomeGlobeGeometry.build(currentRegion, regionIds, showAllRegions = true)`
returns a unit-radius orthographic scene, only rebuilding when a known
region set or selected region changes. Land and graticule consist of
primitive cached float arrays for Canvas.drawPoints/drawLines, with
visible hemisphere clipping. Current confirmed named region (if supplied
by the app) is directly at center; unknown/unselected has a neutral
overview and no active marker or paths. Marker positions are decorative:
front points are slightly inset for legibility, nearby labels first move
a bounded distance apart or cluster. Rear points in all-view become
weak/ring indicators on the outer rim, not fabricated front locations.
Use the `isRear` style to distinguish them, and counts to show a cluster,
never as claimed connected nodes. The default all-view represents every
supplied known ISO ID in exactly one front or rear cluster; an individual
marker for all 249 could not be legible at 132dp. Front-only selects the
visible hemisphere. No unknown ID is silently converted to a location.

Maximum 36 markers (24 front, 12 rear); every marker center is inside the
circle and at least 0.15 normalized radius apart. Current marker retains
its own distinct center. Maximum eight schematic curves with twelve
cached segments each, and at most 24 decorative animation particles.
Paths are visual-only, not measured traffic to particular regions.
`writeParticlePositions(phase, callerBuffer)` returns actual particle
count and writes primitive coordinates into an existing array with no
per-frame allocations. The renderer must not mutate scene arrays, and
must honor system animation setting/visibility and only present motion
when actually appropriate according to the app's existing state.

Verified locally with Kotlin 2.1 / JUnit 4.13.2: 6 test cases include all
249 possible selected centers with all 249 region IDs (no lost or
duplicate regions), min separation, bounds, precise center, HK/MO/TW
neighbors, absent and unknown IDs, front/rear semantics, deterministic
input order, 10,000 particle-buffer writes, and count/immutability bounds.
This is host geometry validation, not Android Canvas rendering, frame
rate or battery measurement. Real UI/device acceptance belongs to the
view/integration lane.

## Light gray textured Earth button

The Android button uses a real, fixed, offline equirectangular RGB surface
texture rather than the legacy land dots/grid. The existing atlas still
classifies labels and preserves all known subscription region IDs through
front markers and explicitly hollow rear direction/cluster indicators.
Region markers are approximate illustrations from subscription labels, not
observed IP geolocation. At most two front-hemisphere schematic arcs and
one particle per arc illustrate only measured aggregate movement. No
network requests, cloud simulation, new permissions or location services
are involved. Unknown/empty catalogs cannot invent markers or activity.

Texture credit: NASA Earth Observatory / Blue Marble Next Generation,
R. Stöckli, E. Vermote, N. Saleous, R. Simmon, D. Herring (2005);
[July 2004 topography and bathymetry](https://science.nasa.gov/earth/earth-observatory/blue-marble-next-generation/base-topography-bathymetry/).
[Dataset manual (WGS84 Plate Carrée, global extent -180,+90 to +180,-90)](https://eoimages.gsfc.nasa.gov/images/imagerecords/74000/74343/readme.pdf).
The selected monthly historical composite is not real-time weather; no
artificial cloud layer or altered geographic content is used.
[NASA Earth Science reuse guidance](https://science.nasa.gov/earth/faq/)
and [NASA image/media guidelines](https://www.nasa.gov/nasa-brand-center/images-and-media/)
allow reuse of unmarked NASA imagery with credit and no implied endorsement.
No NASA logo, emblem or endorsement is included. The verified official
[source JPEG](https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bmng-topography-bathymetry/july/world.topo.bathy.200407.3x5400x2700.jpg)
has 5400×2700 RGB pixels and SHA-256
`4f4240673a3a1b173d61b92ca4b07bac5fd17059ea5f725ba6da5a9c5386b7ba`.
The supplied 512×256 drawable JPG is 33,753 bytes, SHA-256
`5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2`.
Resize with the offline generator (Pillow 13.0.0, LANCZOS, quality88,
4:2:0 chroma):
```sh
python tools/globe-atlas/generate_home_globe_texture.py world.topo.bathy.200407.3x5400x2700.jpg design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg
```
A 1024×512 comparison asset (109,810 bytes) was evaluated, but is not shipped
in this candidate. 512 is enough for the preferred 132dp control with a
small app-size footprint. The pure Kotlin renderer uses shared projection
basis and bilinear texture sampling with wrapped longitude. The light gray
surface uses luminance and green/blue contrast to distinguish forests from
water. A soft highlight curve preserves ice detail. Only the running state
adds a slight cool tint to the water. Cache rebuilds when actual globe camera, running
state or pixel size change, capped at 384px, cooperatively cancellable off
the main thread. An epoch fence rejects results for retired keys or
invisible views. Surface content isn't regenerated for idle/traffic frames
or unchanged catalog membership. The old small power glyph is removed
from the globe: the entire existing button remains the only power control
and existing label/accessibility/pressed feedback stays in place.

Android visual/device/power/frame performance still requires device
acceptance; pure JVM geometry and rendering tests do not imply this.
