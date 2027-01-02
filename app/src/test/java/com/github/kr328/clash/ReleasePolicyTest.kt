package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class ReleasePolicyTest {
    private val url = "https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/v2.0.3/cmfa-v2.0.3-alpha-arm64-v8a.apk"
    private val assets = listOf(url, "$url.sha256")
    private val notes = "蓝星网络\n<!-- android-version-code: 200006 -->"

    private fun parseGo(tag: String, body: String, assets: List<String>) =
        ReleasePolicy.parse(tag, body, assets, ReleasePolicy.Engine.GO)

    @Test fun sameVersionRequiresHigherCode() {
        val release = requireNotNull(parseGo("v2.0.3", notes, assets))
        assertTrue(release.isNewerThan("2.0.3.Meta", 200003))
        assertFalse(release.isNewerThan("2.0.3", 200006))
        assertFalse(release.isNewerThan("2.0.3", 200007))
        assertFalse(release.isNewerThan("2.0.4", 200004))
        assertFalse(release.isNewerThan("2.0.2", 200007))
    }

    @Test fun compareNumbersAndIgnoreLegacySuffixes() {
        assertTrue(ReleasePolicy.compare("v2.0.10", "2.0.9.Alpha") > 0)
        assertEquals(0, ReleasePolicy.compare("v2.0.3", "2.0.3.0"))
        val release = requireNotNull(parseGo("v2.0.3", "", assets))
        assertFalse(release.isNewerThan("2.0.3", 200003))
        assertTrue(release.isNewerThan("2.0.2.Alpha", 200002))
    }

    @Test fun rejectBrokenCodeMetadataAndDuplicateMatchingAssets() {
        for (bad in listOf("0", "01", "-1", "2147483648", "", "200006.0")) {
            assertNull(parseGo("v2.0.3", "<!-- android-version-code: $bad -->", assets))
        }
        assertNull(parseGo("v2.0.3", "$notes\n$notes", assets))
        assertNull(parseGo("v2.0.3", notes, assets + url))
        assertNull(parseGo("v2.0.3", notes, assets + "$url.sha256"))
    }

    @Test fun shortGoNameRequiresExactPairMarkerAndKeepsLegacyCompatibility() {
        val short = url.replace("cmfa-v2.0.3-alpha-arm64-v8a.apk", "Android-Go-v2.0.3.apk")
        val newPair = listOf(short, "$short.sha256")
        assertEquals(short, parseGo("v2.0.3", notes, newPair)?.url)
        assertNull(parseGo("v2.0.3", "", newPair))
        assertNull(parseGo("v2.0.3", notes, newPair + short))
        assertNull(parseGo("v2.0.3", notes, listOf(short)))
        assertEquals(url, parseGo("v2.0.3", notes, (assets + newPair).reversed())?.url)
        assertNull(parseGo("v2.0.3", notes, newPair + url))
        val rust = newPair.map { it.replace("Android-Go-", "Android-Rust-") }
        assertNull(ReleasePolicy.parse("v2.0.3", "<!-- android-rust-pure-version-code: 200006 -->", rust, ReleasePolicy.Engine.RUST, true))
    }

    @Test fun checksumMustBeSingleRecordForExactReleaseAsset() {
        val name = url.substringAfterLast('/')
        val hash = "aB".repeat(32)
        assertEquals(hash.lowercase(), ReleasePolicy.checksumFor("$hash  $name\n", name))
        assertEquals(hash.lowercase(), ReleasePolicy.checksumFor("$hash *$name\r\n", name))
        for (bad in listOf(hash, "$hash  other.apk", "$hash  $name\n$hash  $name", "digest: $hash  $name", "$hash  $name\nextra", "${hash.drop(1)}  $name")) {
            assertNull(ReleasePolicy.checksumFor(bad, name))
        }
    }

    @Test fun archiveMustBeANewerExactStableBuild() {
        val release = requireNotNull(parseGo("v2.0.3", notes, assets))
        assertTrue(release.matchesArchive("2.0.3", 200006, 200003))
        assertFalse(release.matchesArchive("2.0.3", 200006, 200006))
        assertFalse(release.matchesArchive("2.0.3", 200007, 200003))
        assertFalse(release.matchesArchive("2.0.3-rc", 200006, 200003))
        assertFalse(release.matchesArchive("other-2.0.3", 200006, 200003))
        assertFalse(release.matchesArchive(null, 200006, 200003))
    }

    @Test fun requireExactRepositoryTagAbiAndChecksum() {
        assertNull(parseGo("v2.0.3", notes, listOf(url)))
        for (invalid in listOf("preview", "v2.0.3-rc", "v2.0.3/other")) {
            assertNull(parseGo(invalid, notes, assets.map { it.replace("v2.0.3", invalid) }))
        }
        for (part in listOf("ojbkxc", "alpha", "arm64-v8a", "v2.0.3")) {
            assertNull(parseGo("v2.0.3", notes, assets.map { it.replace(part, "other") }))
        }
    }
}
