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
