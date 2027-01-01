package com.github.kr328.clash

import java.io.File
import org.junit.Assert.*
import org.junit.Test

class RustPreviewUpdateBootstrapTest {
    @Test fun knownEngineClaimRemainsOneShotAndExplicitStopWins() {
        for (engine in listOf(ReleasePolicy.Engine.GO, ReleasePolicy.Engine.RUST)) {
            val claim = StartupConnectionClaim(allowed = engine != null)
            assertTrue(claim.claim())
            assertTrue(claim.canDispatch())
            assertFalse(claim.claim())
            claim.suppress()
            assertFalse(claim.canDispatch())
            assertFalse(claim.claim())
        }
        val unknown = StartupConnectionClaim(allowed = false)
        assertFalse(unknown.claim())
        assertFalse(unknown.canDispatch())
    }

    @Test fun goUpdateBootstrapAndRustFreshInstallHaveSeparateEligibility() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
        val update = app.resolve("UpdateChecker.kt").readText()
        assertTrue(update.contains("StartupConnectionClaim(allowed = engine != null)"))
        assertTrue(update.contains("if (engine == ReleasePolicy.Engine.GO)"))
        assertTrue(update.contains("gate.needsStartupConnection"))
        assertTrue(update.contains("RustFirstConnection.available(context)"))
        assertTrue(update.contains("RustFirstConnection.claim(context)"))
        assertTrue(update.contains("startupConnectionClaim.canDispatch()"))
        val main = app.resolve("MainActivity.kt").readText()
        assertTrue(main.contains("if (allowAutoConnect && !Clash.isRust"))
        assertTrue(main.contains("UpdateChecker.claimStartupConnection(this@MainActivity)"))
        assertTrue(main.contains("request.owner === rustFirstConnectionJob"))
        assertTrue(main.contains("request.epoch == rustFirstEpoch"))
        assertTrue(main.contains("request.owner.isActive"))
        assertTrue(main.contains("if (rustFirstConnectionJob === owner)"))
        assertTrue(main.contains("if (automaticForUpdate && !UpdateChecker.canDispatchStartupConnection()) return false"))
        assertTrue(main.contains("design.requestConnection(true)"))
    }
}
