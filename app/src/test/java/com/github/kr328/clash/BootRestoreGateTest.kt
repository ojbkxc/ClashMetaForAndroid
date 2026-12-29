package com.github.kr328.clash

import android.content.pm.PackageManager
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import kotlin.coroutines.*

class BootRestoreGateTest {
    // All fakes complete synchronously; the actual receiver uses structured timeout.
    private fun <T> runImmediate(block: suspend () -> T): T {
        var completed: Result<T>? = null
        block.startCoroutine(object : Continuation<T> {
            override val context = EmptyCoroutineContext
            override fun resumeWith(result: Result<T>) { completed = result }
        })
        return checkNotNull(completed).getOrThrow()
    }

    @Test fun rejectsDisabledRevokedLockedBusyAndMissingProfile() {
        var requests = 0
        fun attempt(action: Boolean, eligible: Boolean, profile: Boolean, permissionGranted: Boolean) =
            runImmediate {
                BootRestoreGate().tryRestore(action, { eligible }, { profile }) {
                    if (!permissionGranted) false else { requests++; true }
                }
            }
        assertFalse(attempt(false, true, true, true))
        assertFalse(attempt(true, false, true, true))
        assertFalse(attempt(true, true, false, true))
        assertFalse(attempt(true, true, true, false))
        assertEquals(0, requests)
        assertTrue(attempt(true, true, true, true))
        assertEquals(1, requests)
    }

    @Test fun explicitStopOrPreferenceChangeDuringReadCancelsStart() {
        var allowed = true
        assertFalse(runImmediate {
            BootRestoreGate().tryRestore(true, { allowed }, { allowed = false; true }) {
                error("must not dispatch")
            }
        })
    }

    @Test fun repeatedBootAndPackageUpdateDeliveryNeverRetriesARejectedStart() {
        val gate = BootRestoreGate()
        var requests = 0
        repeat(2) {
            assertFalse(runImmediate {
                gate.tryRestore(true, { true }, { true }) { requests++; false }
            })
        }
        assertEquals(1, requests)
    }

    @Test fun defaultEnablesRestoreButExplicitUserOffAndUnknownStatesStayOff() {
        assertTrue(isBootRestoreEnabled(PackageManager.COMPONENT_ENABLED_STATE_DEFAULT))
        assertTrue(isBootRestoreEnabled(PackageManager.COMPONENT_ENABLED_STATE_ENABLED))
        assertFalse(isBootRestoreEnabled(PackageManager.COMPONENT_ENABLED_STATE_DISABLED))
        assertFalse(isBootRestoreEnabled(PackageManager.COMPONENT_ENABLED_STATE_DISABLED_USER))
        // COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED (introduced in API 18).
        assertFalse(isBootRestoreEnabled(4))
        assertFalse(isBootRestoreEnabled(-1))
    }

    @Test fun defaultOnDoesNotStartAFirstSessionOrOverrideExplicitStopOrDisable() {
        var requests = 0
        fun attempt(state: Int, previouslyRunning: Boolean) = runImmediate {
            BootRestoreGate().tryRestore(
                true, { isBootRestoreEnabled(state) && previouslyRunning }, { true },
            ) { requests++; true }
        }
        assertFalse(attempt(PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, false))
        assertFalse(attempt(PackageManager.COMPONENT_ENABLED_STATE_ENABLED, false))
        assertFalse(attempt(PackageManager.COMPONENT_ENABLED_STATE_DISABLED, true))
        assertEquals(0, requests)
        assertTrue(attempt(PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, true))
        assertTrue(attempt(PackageManager.COMPONENT_ENABLED_STATE_ENABLED, true))
        assertEquals(2, requests)
    }

    @Test fun settingsAndReceiverShareDefaultOnPreferenceAndUseTheNormalPermissionGate() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val manifest = repo.resolve("app/src/main/AndroidManifest.xml").readText()
            .substringAfter("android:name=\".RestartReceiver\"").substringBefore("</receiver>")
        assertTrue(manifest.contains("android:enabled=\"true\""))
        assertTrue(manifest.contains("android:directBootAware=\"false\""))
        assertTrue(manifest.contains("android:exported=\"false\""))
        assertTrue(manifest.contains("android:process=\":background\""))
        assertTrue(manifest.contains("BOOT_COMPLETED"))
        assertTrue(manifest.contains("MY_PACKAGE_REPLACED"))
        val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
        val receiver = app.resolve("RestartReceiver.kt").readText()
        for (token in listOf("isUserUnlocked", "isBootRestoreEnabled(state)",
            "StatusProvider.shouldStartClashOnBoot", "!StatusProvider.hasServiceOwner",
            "hasBootEligibleProfile(app)", "app.startClashService() == null", "pending.finish()"))
            assertTrue("missing receiver gate: $token", receiver.contains(token))
        assertFalse(receiver.contains("startActivity("))
        val settings = app.resolve("AppSettingsActivity.kt").readText()
        assertTrue(settings.contains("RestartReceiver::class.componentName"))
        assertTrue(settings.contains("return isBootRestoreEnabled(status)"))
        assertTrue(settings.contains("COMPONENT_ENABLED_STATE_ENABLED"))
        assertTrue(settings.contains("COMPONENT_ENABLED_STATE_DISABLED"))
        val normal = app.resolve("util/Clash.kt").readText()
        assertTrue(normal.contains("VpnService.prepare(this)"))
        assertTrue(normal.contains("StatusProvider.shouldStartClashOnBoot = false"))
    }
}
