package com.github.kr328.clash

import java.io.File
import org.junit.Assert.*
import org.junit.Test

class RustPreviewUpdateBootstrapTest {
    @Test fun bootstrapCapabilityPreservesGoAndExcludesRustPreview() {
        val go = StartupConnectionClaim(allowed = true)
        assertTrue(go.claim())
        assertTrue(go.canDispatch())
        go.suppress()
        assertFalse(go.canDispatch())
        for (engine in listOf(ReleasePolicy.Engine.RUST, null)) {
            val preview = StartupConnectionClaim(allowed = engine == ReleasePolicy.Engine.GO)
            assertFalse(preview.claim())
            assertFalse(preview.canDispatch())
            preview.suppress()
            assertFalse(preview.claim())
        }
    }

    @Test fun realUpdateEntryUsesEngineGateAndKeepsExplicitConnections() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
        val update = app.resolve("UpdateChecker.kt").readText()
        assertTrue(update.contains("StartupConnectionClaim(allowed = engine == ReleasePolicy.Engine.GO)"))
        assertTrue(update.contains("startupConnectionClaim.claim()"))
        assertTrue(update.contains("startupConnectionClaim.canDispatch()"))
        val main = app.resolve("MainActivity.kt").readText()
        assertTrue(main.contains("UpdateChecker.claimStartupConnection(this@MainActivity)"))
        assertTrue(main.contains("if (automaticForUpdate && !UpdateChecker.canDispatchStartupConnection()) return false"))
        assertTrue(main.contains("design.requestConnection(true)"))
    }
}
