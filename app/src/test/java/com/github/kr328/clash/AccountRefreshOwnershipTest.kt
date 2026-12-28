package com.github.kr328.clash

import java.io.File
import org.junit.Assert.*
import org.junit.Test

class AccountRefreshOwnershipTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("app/src/main/java").isDirectory }
    private val main = repo.resolve("app/src/main/java/com/github/kr328/clash/MainActivity.kt").readText()

    @Test fun onlySpeculativeAccountRefreshStopsWithHome() {
        val stop = main.substringAfter("override fun onStop()").substringBefore("private suspend fun MainDesign.startClash")
        assertTrue(stop.contains("accountRefreshJob?.cancel()"))
        assertFalse(stop.contains("syncJob?.cancel"))
        val fetch = main.substringAfter("private suspend fun MainDesign.fetch(").substringBefore("private suspend fun MainDesign.refreshHomeMode")
        assertTrue(fetch.contains("accountRefreshJob?.isActive != true && syncJob?.isActive != true"))
        assertTrue(fetch.contains("accountRefreshJob = this@MainActivity.launch"))
        assertEquals(2, Regex("if \\(!activityStarted \\|\\| !session\\.isCurrent\\(identity\\)\\) return@launch").findAll(fetch).count())
    }

    @Test fun manualSyncSupersedesSpeculativeRefreshAndUpdatesCooldown() {
        val manual = main.substringAfter("MainDesign.Request.SyncSubscription ->").substringBefore("MainDesign.Request.AddSubscription ->")
        assertTrue(manual.contains("accountRefreshJob?.cancelAndJoin()"))
        assertTrue(manual.indexOf("accountRefreshJob?.cancelAndJoin()") < manual.indexOf("autoSyncSubscription(design)"))
        val sync = main.substringAfter("private suspend fun autoSyncSubscription(").substringBefore("private suspend fun MainDesign.showSubscriptionRetry")
        assertTrue(sync.contains("lastAccountRefreshTime = android.os.SystemClock.elapsedRealtime()"))
        assertTrue(sync.contains("ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS"))
    }
}
