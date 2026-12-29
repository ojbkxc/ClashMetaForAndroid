package com.github.kr328.clash

import com.github.kr328.clash.service.model.AccessControlMode
import org.junit.Assert.*
import org.junit.Test
import java.io.File

class AppRoutingEntryTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private fun read(path: String) = repo.resolve(path).readText()

    @Test fun appRoutingEntriesDoNotRequireWebsiteRulesOrAnAlreadyFilteredMode() {
        val app = "app/src/main/java/com/github/kr328/clash/"
        val design = "design/src/main/java/com/github/kr328/clash/design/"
        assertTrue(read(design + "LocalPurposeDesign.kt").contains("binding.pageAppRouting.setOnClickListener"))
        assertTrue(read(app + "LocalPurposeActivity.kt").contains("startActivity(AccessControlActivity::class.intent)"))
        assertTrue(read(design + "component/ProxyMenu.kt").contains("requests.trySend(ProxyDesign.Request.OpenAppRouting)"))
        assertTrue(read(app + "ProxyActivity.kt").contains("ProxyDesign.Request.OpenAppRouting ->"))
        val network = read(app + "NetworkSettingsActivity.kt")
        assertFalse(network.contains("AcceptAll"))
        assertTrue(network.contains("startActivity(AccessControlActivity::class.intent)"))
        assertTrue(read(design + "ProxyDesign.kt").contains("val showRouting = effectiveMode == TunnelState.Mode.Rule"))
    }

    @Test fun savedChangesReconnectOnlyWhenEffectiveVpnScopeChanges() {
        val modes = AccessControlMode.values()
        for (old in modes) for (next in modes) {
            val unchanged = setOf("one")
            assertEquals(old != next, AccessControlSelection.needsReconnect(old, next, unchanged, unchanged))
            assertEquals(old != next || next != AccessControlMode.AcceptAll,
                AccessControlSelection.needsReconnect(old, next, unchanged, setOf("two")))
        }
    }
}
