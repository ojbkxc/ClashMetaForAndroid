package com.github.kr328.clash

import com.github.kr328.clash.ReleasePolicy.Engine
import org.junit.Assert.*
import org.junit.Test

class DualCoreReleasePolicyTest {
    private val tag = "v2.0.3"
    private val go = "https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/$tag/cmfa-$tag-alpha-arm64-v8a.apk"
    private val rust = go.replace("-alpha-", "-rust-alpha-")
    private val pair = listOf(go, "$go.sha256", rust, "$rust.sha256")
    private val notes = "<!-- android-version-code: 200047 -->\n<!-- android-rust-version-code: 200048 -->"
    private fun release(engine: Engine, assets: List<String> = pair, notes: String = this.notes) =
        ReleasePolicy.parse(tag, notes, assets, engine)

    @Test fun sameTagSelectsExactEngineIndependentOfOrdering() {
        for (assets in listOf(pair, pair.reversed())) {
            assertEquals(go, release(Engine.GO, assets)?.url)
            assertEquals(rust, release(Engine.RUST, assets)?.url)
            assertEquals(200047, release(Engine.GO, assets)?.code)
            assertEquals(200048, release(Engine.RUST, assets)?.code)
        }
    }

    @Test fun rustDoesNotFollowGoLinksOrUsePreviewArtifactsWithoutItsOwnBuildMarker() {
        assertNull(release(Engine.RUST, pair.take(2)))
        assertNull(release(Engine.GO, pair.drop(2)))
        assertNull(release(Engine.RUST, notes = "<!-- android-version-code: 200047 -->"))
        assertNull(release(Engine.RUST, notes = "$notes\n<!-- android-rust-version-code: 200049 -->"))
        assertNotNull(release(Engine.GO, notes = "historical"))
        assertNull(Engine.fromId("RUST"))
        assertNull(Engine.fromId("other"))
    }

    @Test fun sameEngineMustHaveOneExactApkAndOneOwnSidecar() {
        for (bad in listOf(pair.minus("$rust.sha256"), pair.plus(rust), pair.plus("$rust.sha256"),
            pair.map { it.replace("-rust-alpha-", "-rust-preview-alpha-") },
            pair.map { it.replace("-rust-alpha-arm64-v8a", "-rust-alpha-x86_64") })) {
            assertNull(release(Engine.RUST, bad))
            assertNotNull(release(Engine.GO, bad))
        }
        val hash = "9a".repeat(32)
        assertNull(ReleasePolicy.checksumFor("$hash  ${go.substringAfterLast('/')}", rust.substringAfterLast('/')))
    }

    @Test fun desktopAssetsDoNotChangeCanonicalGoUpdateOrEnableManualRustPreview() {
        val version = "v2.0.4"
        val base = "https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/$version/"
        val goApk = "${base}cmfa-$version-alpha-arm64-v8a.apk"
        val manualRust = "${base}cmfa-$version-rust-pure-alpha-arm64-v8a-manual-preview.apk"
        val android = listOf(goApk, "$goApk.sha256", manualRust, "$manualRust.sha256")
        val desktop = listOf("windows-amd64.zip", "windows-arm64.zip", "windows-amd64.exe",
            "windows-arm64.exe", "linux-amd64.tar.gz", "linux-arm64.tar.gz",
            "macos-amd64.tar.gz", "macos-arm64.tar.gz").flatMap { suffix ->
            val asset = "${base}lxseek-rust-$version-$suffix"
            listOf(asset, "$asset.sha256")
        } + "${base}SHA256SUMS.txt"
        val notes = "<!-- android-version-code: 200049 -->\nDesktop preview"
        val combined = (android + desktop).reversed()
        val update = ReleasePolicy.parse(version, notes, combined, Engine.GO)
        assertEquals(goApk, update?.url)
        assertEquals(200049, update?.code)
        assertTrue(update?.isNewerThan("2.0.3", 200048) == true)
        assertFalse(update?.isNewerThan("2.0.4", 200049) == true)
        assertNull(ReleasePolicy.parse(version, notes, combined, Engine.RUST, pureRust = true))
        assertNull(ReleasePolicy.parse(version, notes, combined + goApk, Engine.GO))
        assertNull(ReleasePolicy.parse(version, notes, combined - "$goApk.sha256", Engine.GO))
    }

    @Test fun archiveLabelAndPayloadMustAgreeEvenWhenPackageAndSignerMatch() {
        for (engine in Engine.values()) {
            val rustPayload = engine == Engine.RUST
            assertTrue(ReleasePolicy.matchesEngine(engine, engine.id, 200047, true, rustPayload))
            assertFalse(ReleasePolicy.matchesEngine(engine, engine.id, 200047, false, rustPayload))
            assertFalse(ReleasePolicy.matchesEngine(engine, engine.id, 200047, true, !rustPayload))
            assertFalse(ReleasePolicy.matchesEngine(engine, null, 200047, true, rustPayload))
            assertFalse(ReleasePolicy.matchesEngine(engine, if (rustPayload) "go" else "rust", 200047, true, rustPayload))
            assertFalse(ReleasePolicy.matchesEngine(engine, "other", 200046, true, rustPayload))
        }
        assertTrue(ReleasePolicy.matchesEngine(Engine.GO, null, 200046, true, false))
        assertFalse(ReleasePolicy.matchesEngine(Engine.GO, null, 200046, true, true))
        assertFalse(ReleasePolicy.matchesEngine(Engine.RUST, null, 200046, true, true))
    }
}
