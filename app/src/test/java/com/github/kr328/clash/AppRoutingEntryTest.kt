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
        val routingDesign = read(design + "LocalPurposeDesign.kt")
        // The VPN inclusion/exclusion action moved to the overflow menu. It is
        // distinct from the new per-app node-rule tab.
        assertTrue(Regex("""menu\.add\(R\.string\.app_vpn_scope_title\)\.setOnMenuItemClickListener\s*\{\s*requests\.trySend\(Request\.AppRouting\)""")
            .containsMatchIn(routingDesign))
        assertTrue(routingDesign.contains("binding.pageApps.setOnClickListener { selectAppTab(true) }"))
        assertTrue(routingDesign.contains("binding.pageWebsites.setOnClickListener { selectAppTab(false) }"))
        assertFalse(routingDesign.contains("binding.pageAppRouting"))
        assertTrue(read(app + "LocalPurposeActivity.kt").contains("startActivity(AccessControlActivity::class.intent)"))
        assertTrue(read(design + "component/ProxyMenu.kt").contains("requests.trySend(ProxyDesign.Request.OpenAppRouting)"))
        assertTrue(read(app + "ProxyActivity.kt").contains("ProxyDesign.Request.OpenAppRouting ->"))
        val network = read(app + "NetworkSettingsActivity.kt")
        assertFalse(network.contains("AcceptAll"))
        assertTrue(network.contains("startActivity(AccessControlActivity::class.intent)"))
        val proxyDesign = read(design + "ProxyDesign.kt")
        assertTrue(proxyDesign.contains("val showRouting = effectiveMode == TunnelState.Mode.Rule"))
        assertTrue(proxyDesign.contains("binding.localPurposeQuick.visibility = if (showRouting) View.VISIBLE else View.GONE"))

        // Scope settings apply in rule or global mode. In contrast, actual
        // per-site/per-app node rules must be entered only in rule mode.
        val proxyActivity = read(app + "ProxyActivity.kt")
        val scopeAction = proxyActivity.substringAfter("ProxyDesign.Request.OpenAppRouting ->")
            .substringBefore("is ProxyDesign.Request.OpenLocalPurposeRoutes ->")
        assertTrue(scopeAction.contains("startActivity(AccessControlActivity::class.intent)"))
        assertFalse(scopeAction.contains("TunnelState.Mode.Rule"))
        val purposeAction = proxyActivity.substringAfter("is ProxyDesign.Request.OpenLocalPurposeRoutes ->")
            .substringBefore("startActivity(LocalPurposeActivity::class.intent)")
        assertTrue(purposeAction.contains("mode == TunnelState.Mode.Rule"))
        val routingActivity = read(app + "LocalPurposeActivity.kt")
        val editApp = routingActivity.substringAfter("suspend fun saveApp(")
            .substringBefore("manager.patchLocalAppRoute(")
        assertTrue(editApp.contains("manager.queryTunnelState().mode != TunnelState.Mode.Rule"))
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
