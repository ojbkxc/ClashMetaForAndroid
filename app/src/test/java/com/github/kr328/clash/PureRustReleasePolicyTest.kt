package com.github.kr328.clash

import com.github.kr328.clash.ReleasePolicy.Engine
import org.junit.Assert.*
import org.junit.Test

class PureRustReleasePolicyTest {
    private val tag = "v2.0.3"
    private val url = "https://github.com/${ReleasePolicy.REPOSITORY}/releases/download/$tag/cmfa-$tag-rust-pure-alpha-arm64-v8a.apk"
    private val assets = listOf(url, "$url.sha256")
    private val marker = "<!-- android-rust-pure-version-code: 200049 -->"

    @Test fun independentUpdateChannel() {
        assertEquals(200049, ReleasePolicy.parse(tag, marker, assets, Engine.RUST, true)?.code)
        assertNull(ReleasePolicy.parse(tag, marker, assets, Engine.RUST))
        assertNull(ReleasePolicy.parse(tag, marker, assets, Engine.GO, true))
        assertNull(ReleasePolicy.parse(tag, marker + marker, assets, Engine.RUST, true))
        assertNull(ReleasePolicy.parse(tag, marker.replace("rust-pure", "rust"), assets, Engine.RUST, true))
        assertNull(ReleasePolicy.parse(tag, marker, assets.take(1), Engine.RUST, true))
    }

    @Test fun requiresBothManifestIdentitiesAndExactInventory() {
        assertTrue(ReleasePolicy.matchesPureEngine(Engine.RUST, "rust", "rust-pure", true))
        assertFalse(ReleasePolicy.matchesPureEngine(Engine.RUST, "rust", null, true))
        assertFalse(ReleasePolicy.matchesPureEngine(Engine.RUST, "go", "rust-pure", true))
        assertFalse(ReleasePolicy.matchesPureEngine(Engine.RUST, "rust", "rust-pure", false))
        assertFalse(ReleasePolicy.matchesPureEngine(Engine.GO, "rust", "rust-pure", true))
    }
}
