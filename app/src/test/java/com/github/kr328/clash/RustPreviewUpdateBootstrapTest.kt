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

    @Test fun coldRustLaunchUsesValidProfileOncePerProcessRegardlessOfInstallAge() {
        // New and existing/updated installs both use the current imported profile
        // and a new process-local claim, not an installation-wide marker.
        for (existingInstall in listOf(false, true)) {
            val process = StartupConnectionClaim()
            assertFalse(process.claimCold(profileReady = false, foreground = true, alreadyConnected = false))
            assertTrue(process.available())
            assertFalse(process.claimCold(profileReady = true, foreground = false, alreadyConnected = false))
            assertTrue(process.available())
            assertTrue("existing=$existingInstall", process.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
            assertTrue(process.canDispatch())
            assertFalse(process.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
            // Returning or denying consent must never create another opportunity.
            process.suppress()
            assertFalse(process.canDispatch())
            assertFalse(process.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
        }
        val secondColdProcess = StartupConnectionClaim()
        assertTrue(secondColdProcess.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
    }

    @Test fun alreadyConnectedAndManualStopConsumeColdOpportunity() {
        val alreadyRunning = StartupConnectionClaim()
        assertFalse(alreadyRunning.claimCold(profileReady = true, foreground = true, alreadyConnected = true))
        assertFalse(alreadyRunning.available())
        assertFalse(alreadyRunning.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
        val manuallyStopped = StartupConnectionClaim()
        manuallyStopped.suppress()
        assertFalse(manuallyStopped.claimCold(profileReady = true, foreground = true, alreadyConnected = false))
        assertFalse(manuallyStopped.canDispatch())
    }

    @Test fun goUpdateBootstrapAndRustColdForegroundHaveSeparateEligibility() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
        val update = app.resolve("UpdateChecker.kt").readText()
        assertTrue(update.contains("StartupConnectionClaim(allowed = engine != null)"))
        assertTrue(update.contains("engine != ReleasePolicy.Engine.GO"))
        assertTrue(update.contains("gate.needsStartupConnection"))
        assertTrue(update.contains("startupConnectionClaim.claimCold(profileReady, foreground, alreadyConnected)"))
        assertFalse(update.contains("RustFirstConnection.available(context)"))
        assertFalse(update.contains("RustFirstConnection.claim(context)"))
        assertTrue(update.contains("startupConnectionClaim.canDispatch()"))
        val main = app.resolve("MainActivity.kt").readText()
        assertTrue(main.contains("if (allowAutoConnect && !Clash.isRust"))
        assertTrue(main.contains("UpdateChecker.claimStartupConnection(this@MainActivity)"))
        assertTrue(main.contains("UpdateChecker.claimRustColdConnection(this@MainActivity,"))
        assertTrue(main.contains("profileReady = imported"))
        assertFalse(main.contains("RustFirstConnection.available(this)"))
        assertTrue(main.contains("request.owner === rustFirstConnectionJob"))
        assertTrue(main.contains("request.epoch == rustFirstEpoch"))
        assertTrue(main.contains("request.owner.isActive"))
        assertTrue(main.contains("if (rustFirstConnectionJob === owner)"))
        assertTrue(main.contains("if (automaticForUpdate && !UpdateChecker.canDispatchStartupConnection()) return false"))
        assertTrue(main.contains("design.requestConnection(true)"))
    }
}
