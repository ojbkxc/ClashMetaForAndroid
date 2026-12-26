package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class ReleasePolicyTest {
    private val url = "https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/v2.0.3/cmfa-v2.0.3-alpha-arm64-v8a.apk"
    private val assets = listOf(url, "$url.sha256")
    private val notes = "蓝星网络\n<!-- android-version-code: 200006 -->"

    @Test fun sameVersionRequiresHigherCode() {
        val release = requireNotNull(ReleasePolicy.parse("v2.0.3", notes, assets))
        assertTrue(release.isNewerThan("2.0.3.Meta", 200003))
        assertFalse(release.isNewerThan("2.0.3", 200006))
        assertFalse(release.isNewerThan("2.0.3", 200007))
        assertFalse(release.isNewerThan("2.0.4", 200004))
        assertFalse(release.isNewerThan("2.0.2", 200007))
    }

    @Test fun compareNumbersAndIgnoreLegacySuffixes() {
        assertTrue(ReleasePolicy.compare("v2.0.10", "2.0.9.Alpha") > 0)
        assertEquals(0, ReleasePolicy.compare("v2.0.3", "2.0.3.0"))
        val release = requireNotNull(ReleasePolicy.parse("v2.0.3", "", assets))
        assertFalse(release.isNewerThan("2.0.3", 200003))
        assertTrue(release.isNewerThan("2.0.2.Alpha", 200002))
    }

    @Test fun requireExactRepositoryTagAbiAndChecksum() {
        assertNull(ReleasePolicy.parse("v2.0.3", notes, listOf(url)))
        for (invalid in listOf("preview", "v2.0.3-rc", "v2.0.3/other")) {
            assertNull(ReleasePolicy.parse(invalid, notes, assets.map { it.replace("v2.0.3", invalid) }))
        }
        for (part in listOf("ojbkxc", "alpha", "arm64-v8a", "v2.0.3")) {
            assertNull(ReleasePolicy.parse("v2.0.3", notes, assets.map { it.replace(part, "other") }))
        }
    }
}
