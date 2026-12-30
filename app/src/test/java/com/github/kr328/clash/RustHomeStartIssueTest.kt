package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeConnectionState as State
import com.github.kr328.clash.design.model.HomeHeroChrome as Chrome
import com.github.kr328.clash.design.model.HomeProxyScope as Scope
import com.github.kr328.clash.design.model.HomeStartIssue as Issue
import java.io.File
import org.junit.Assert.*
import org.junit.Test

class RustHomeStartIssueTest {
    @Test fun actionableOnlyForActualTypedCauseInDisconnectedReadyState() {
        for (issue in Issue.values()) {
            assertEquals(issue != Issue.None, Chrome.showIssueDetails(State.Ready, Scope.Tun, issue))
            assertEquals(issue == Issue.LegacyNetwork || issue == Issue.RustNetwork,
                Chrome.showNetworkSettings(State.Ready, Scope.Tun, issue))
            assertEquals(issue == Issue.RustProfile, Chrome.showProfiles(State.Ready, issue))
            for (state in State.values().filter { it != State.Ready }) {
                assertFalse(Chrome.showProfiles(state, issue))
                assertFalse(Chrome.showNetworkSettings(state, Scope.Tun, issue))
            }
        }
        assertEquals(Issue.RustRuntime, Chrome.unclassifiedIssue(true))
        assertEquals(Issue.LegacyNetwork, Chrome.unclassifiedIssue(false))
    }

    @Test fun duplicateUnknownStopNeverReplacesSpecificFailure() {
        for (specific in listOf(Issue.RustProfile, Issue.RustNetwork)) {
            assertEquals(specific, Chrome.mergeRustIssue(Issue.None, specific))
            assertEquals(specific, Chrome.mergeRustIssue(Issue.RustRuntime, specific))
            assertEquals(specific, Chrome.mergeRustIssue(specific, Issue.RustRuntime))
            assertEquals(specific, Chrome.mergeRustIssue(specific, Issue.None))
        }
    }

    @Test fun homeReceivesCauseBeforeSettledReadbackAndRoutesOnlyUserClick() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val main = repo.resolve("app/src/main/java/com/github/kr328/clash/MainActivity.kt").readText()
        val stopped = main.substringAfter("override fun onStopped(cause: String?)").substringBefore("override fun onStart()")
        assertTrue(stopped.indexOf("RustVpnStartIssue.classify") in 0 until stopped.indexOf("super.onStopped(cause)"))
        assertTrue(stopped.contains("recordRustStartIssue(HomeStartIssue.RustProfile)"))
        assertTrue(stopped.contains("recordRustStartIssue(HomeStartIssue.RustNetwork)"))
        for (callback in listOf("onStarted", "onServiceRecreated", "onProfileChanged")) {
            assertTrue(main.substringAfter("override fun $callback()").substringBefore("super.$callback()")
                .contains("clearRustStartIssue()"))
        }
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(design.contains("if (targetRunning != null) connectionIssue = HomeStartIssue.None"))
        assertTrue(design.contains("HomeStartIssue.RustProfile -> context.getString(R.string.home_rust_profile_failed)"))
        assertTrue(design.contains("HomeStartIssue.RustRuntime -> context.getString(R.string.home_rust_runtime_failed)"))
        assertTrue(design.contains("HomeHeroChrome.showProfiles(state, connectionIssue) -> request(Request.OpenProfiles)"))
        assertTrue(design.contains("HomeHeroChrome.showNetworkSettings(state, proxyScope, connectionIssue) -> request(Request.OpenNetworkSettings)"))
    }

    @Test fun serviceKeepsFiniteConfigurationCauseAndRuntimeDoesNotLeak() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val config = repo.resolve("service/src/main/java/com/github/kr328/clash/service/clash/module/ConfigurationModule.kt").readText()
        assertTrue(config.contains("if (Clash.isRust) RustVpnStartIssue.configurationReason(e.message)"))
        assertTrue(config.contains("RustVpnStartIssue.PROFILE_SELECTION"))
        assertTrue(config.contains("RustVpnStartIssue.PROFILE_RELOAD"))
        val base = repo.resolve("app/src/main/java/com/github/kr328/clash/BaseActivity.kt").readText()
        assertTrue(base.contains("val safeReason = RustVpnStartIssue.safeReason(cause)"))
        assertTrue(base.contains("IllegalStateException(safeReason)"))
        assertTrue(base.contains("this@BaseActivity !is ProfilesActivity"))
        assertTrue(base.contains("startActivity(Intent(this@BaseActivity, ProfilesActivity::class.java))"))
    }
}
