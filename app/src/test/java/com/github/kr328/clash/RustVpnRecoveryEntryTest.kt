package com.github.kr328.clash

import java.io.File
import kotlinx.coroutines.CancellationException
import org.junit.Assert.*
import org.junit.Test

class RustVpnRecoveryEntryTest {
    private val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile }
    private fun source(path: String) = repo.resolve(path).readText()

    @Test fun actualRustServiceGuardUsesTheSettingsPredicateAndPreservesTheGoPath() {
        val tun = source("service/src/main/java/com/github/kr328/clash/service/TunService.kt")
        assertTrue(tun.contains("if (Clash.isRust) check(!store.needsRustNetworkRepair) { RustVpnStartIssue.NETWORK_SETTINGS }"))
        assertTrue(tun.indexOf("check(!store.needsRustNetworkRepair)") < tun.indexOf("val tun = TunModule(self)"))
        assertTrue(tun.contains("reason = reason ?: if (Clash.isRust) RustVpnStartIssue.runtimeReason(failure.message)"))
        assertTrue(tun.contains("else failure.message ?: \"VPN runtime failed\""))
        assertTrue(tun.contains("sendClashStopped(reason)"))
        val store = source("service/src/main/java/com/github/kr328/clash/service/store/ServiceStore.kt")
        assertTrue(store.contains("RustVpnStartIssue.needsRepair(dnsHijacking, systemProxy, tunStackMode)"))
    }

    @Test fun recoveryOnlyNavigatesOnAVisibleDisconnectedUserTap() {
        val activity = source("app/src/main/java/com/github/kr328/clash/BaseActivity.kt")
        val recovery = activity.substringAfter("override fun onStopped(cause: String?)")
            .substringBefore("private fun queryDayNight")
        assertTrue(recovery.contains("RustVpnStartIssue.isNetworkSettings(BuildConfig.CORE_ENGINE, cause)"))
        assertTrue(recovery.contains("rust_network_start_blocked"))
        assertTrue(recovery.contains("if (this@BaseActivity !is NetworkSettingsActivity) setAction(DesignR.string.network)"))
        assertTrue(recovery.contains("activityStarted && !isFinishing && !isDestroyed && !clashRunning && design === current"))
        assertTrue(recovery.contains("startActivity(Intent(this@BaseActivity, NetworkSettingsActivity::class.java))"))
        assertTrue(recovery.contains("design?.showExceptionToast(ClashException(cause))"))
        assertFalse(recovery.contains("repairRustNetwork()"))
        assertFalse(recovery.contains("startClashService()"))
        val network = source("app/src/main/java/com/github/kr328/clash/NetworkSettingsActivity.kt")
        assertTrue(network.indexOf("setPositiveButton(DesignR.string.rust_network_apply)") < network.indexOf("store.repairRustNetwork()"))
        assertTrue(network.contains("setNegativeButton(android.R.string.cancel, null)"))
        assertTrue(network.contains("if (!activityStarted || clashRunning) return@launch"))
    }

    @Test fun repairNeedsADurableWriteAndAValidReadBack() {
        assertTrue(verifyRustNetworkRepair({ true }, { false }))
        assertFalse(verifyRustNetworkRepair({ true }, { true }))
        assertFalse(verifyRustNetworkRepair({ false }, { throw AssertionError("Failed writes must not be verified") }))
        assertFalse(verifyRustNetworkRepair({ throw SecurityException() }, { false }))
        assertFalse(verifyRustNetworkRepair({ true }, { throw IllegalStateException() }))
    }

    @Test(expected = CancellationException::class)
    fun repairPropagatesCancellation() {
        verifyRustNetworkRepair({ true }, { throw CancellationException() })
    }

    @Test fun recoveryNoticeIsLocalizedForEveryProjectChineseVariantAndEnglish() {
        for (locale in listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW")) {
            val strings = source("design/src/main/res/$locale/simple_settings.xml")
            assertEquals(1, Regex("name=\"rust_network_start_blocked\"").findAll(strings).count())
        }
    }
}
