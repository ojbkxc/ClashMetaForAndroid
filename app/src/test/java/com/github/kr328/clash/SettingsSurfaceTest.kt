package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** UI wiring and bundled disclosures are checked without guessing from menu labels. */
class SettingsSurfaceTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }

    @Test fun oneLogsEntryAndNoManualUpdateHelpDiagnosticsOrProviderRow() {
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val layout = factory.newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/design_settings.xml"))
        val rows = layout.getElementsByTagName("com.github.kr328.clash.design.view.SettingsRow")
        val click = Regex("""Request\.(\w+)""")
        val actions = (0 until rows.length).mapNotNull {
            click.find((rows.item(it) as Element).getAttributeNS(
                "http://schemas.android.com/apk/res/android", "onClick",
            ))?.groupValues?.get(1)
        }
        assertEquals(listOf("StartApp", "StartNetwork", "OpenLogs", "OpenAbout",
            "StartOverride", "StartMetaFeature", "StartRoot"), actions)
        val appSettings = repo.resolve("design/src/main/java/com/github/kr328/clash/design/AppSettingsDesign.kt").readText()
        assertFalse(appSettings.contains("Request.CheckUpdate"))
        assertFalse(appSettings.contains("Request.OpenGitHub"))
        val main = repo.resolve("app/src/main/java/com/github/kr328/clash/MainActivity.kt").readText()
        assertTrue(main.contains("UpdateChecker.checkForUpdate"))
        assertFalse(main.contains("UpdateChecker.allowForegroundStart"))
        assertTrue(main.contains("UpdateChecker.claimStartupConnection"))
        assertTrue(main.indexOf("reply.await()") < main.indexOf("UpdateChecker.checkForUpdate"))
        // The current path must still be ready and the request must match its generation
        // before a mandatory update prompt is allowed to appear.
        val readyRead = main.indexOf("val stillReady = path.ready && vpnReadyForUpdate()")
        val pathCheck = main.indexOf("if (!updatePath.accepts(path.generation)) return@launch", readyRead)
        val prompt = main.indexOf("connectionReady = stillReady", pathCheck)
        assertTrue(readyRead >= 0 && pathCheck > readyRead && prompt > pathCheck)
        assertTrue(main.contains("MainDesign.Request.Connect, MainDesign.Request.Disconnect"))
        assertTrue(main.contains("UpdateChecker.suppressStartupConnection"))
        val home = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(home.contains("HomeConnectionState.Ready -> Request.Connect"))
        assertTrue(home.contains("HomeConnectionState.Connected -> Request.Disconnect"))
    }

    @Test fun aboutContainsNoManualUpdateEntry() {
        val about = repo.resolve("design/src/main/java/com/github/kr328/clash/design/AboutDesign.kt").readText()
        val activity = repo.resolve("app/src/main/java/com/github/kr328/clash/AboutActivity.kt").readText()
        assertFalse(about.contains("Request.CheckUpdate"))
        assertFalse(about.contains("R.string.check_update"))
        assertFalse(activity.contains("UpdateChecker.checkAndPrompt"))
    }

    @Test fun networkPageAllowsTopLevelRunningTipsWithoutAnInitializedSection() {
        val grouped = repo.resolve("design/src/main/java/com/github/kr328/clash/design/GroupedSettings.kt").readText()
        assertFalse(grouped.contains("lateinit var rows"))
        assertTrue(grouped.contains("get() = rows ?: page.root"))
        val network = repo.resolve("design/src/main/java/com/github/kr328/clash/design/NetworkSettingsDesign.kt").readText()
        assertTrue(network.contains("if (running) tips(R.string.settings_simple_network_locked)"))
        assertTrue(network.contains("view.visibility = if (availability.filtersApps) View.VISIBLE else View.GONE"))
        // App routing is ordinary settings, while transport internals stay in Advanced.
        val advanced = network.indexOf("advanced {")
        assertTrue(network.indexOf("value = srvStore::accessControlMode") in 0 until advanced)
        assertTrue(network.indexOf("accessList = clickable(") in 0 until advanced)
        assertTrue(network.indexOf("value = srvStore::dnsHijacking") > advanced)
        assertTrue(network.indexOf("value = srvStore::tunStackMode") > advanced)
        assertTrue(network.contains("vpnDependencies.forEach { it.enabled = availability.tunOptionsEditable }"))
        assertTrue(network.contains("enabled = availability.appListEditable"))
    }

    @Test fun expertPagesKeepPrimaryOptionsVisibleAndDetailsCollapsed() {
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
        val connection = design.resolve("OverrideSettingsDesign.kt").readText()
        val routing = design.resolve("MetaFeatureSettingsDesign.kt").readText()
        val connectionAdvanced = connection.indexOf("advanced {")
        val routingAdvanced = routing.indexOf("advanced {")
        assertTrue(connectionAdvanced > 0)
        assertTrue(routingAdvanced > 0)
        assertTrue(connection.indexOf("value = configuration::mode") in 0 until connectionAdvanced)
        assertTrue(connection.indexOf("value = configuration.dns::enable") in 0 until connectionAdvanced)
        assertTrue(connection.indexOf("value = configuration.dns::proxyServerNameserver") in 0 until connectionAdvanced)
        assertTrue(connection.contains("ConfigurationOverride.Dns.EncryptedNodeResolvers"))
        assertTrue(connection.contains("ConfigurationOverride.Dns.AutomaticNodeResolvers"))
        assertTrue(connection.contains("listOf(automatic, encrypted, null, configuration.dns.proxyServerNameserver)"))
        assertTrue(connection.contains("automatic -> R.string.node_dns_automatic"))
        assertTrue(connection.indexOf("value = configuration::externalController") > connectionAdvanced)
        assertTrue(connection.indexOf("dns.listener?.onChanged()") > connection.indexOf("configure = dnsDependencies::add"))
        assertTrue(routing.indexOf("value = configuration.sniffer::enable") in 0 until routingAdvanced)
        assertTrue(routing.indexOf("value = configuration.sniffer.sniff.http::ports") > routingAdvanced)
        assertTrue(routing.indexOf("sniffer.listener?.onChanged()") > routing.indexOf("configure = snifferDependencies::add"))
        listOf("ImportGeoIp", "ImportGeoSite", "ImportCountry", "ImportASN").forEach {
            assertTrue(routing.indexOf("requests.trySend(Request.$it)") > routingAdvanced)
        }
        assertTrue(connection.contains("requests.trySend(Request.ResetOverride)"))
        assertTrue(routing.contains("requests.trySend(Request.ResetOverride)"))
        assertTrue(design.resolve("GroupedSettings.kt").readText().contains("render(false)"))
    }

    @Test fun expertSettingsHaveExactlyOneTranslationPerSupportedLanguage() {
        val res = repo.resolve("design/src/main/res")
        val factory = DocumentBuilderFactory.newInstance()
        val keys = listOf("override", "meta_features", "dont_modify", "reset_override_settings_message",
            "expert_connection_summary", "expert_routing_summary", "expert_ports_help", "expert_controller_help",
            "expert_dns_help", "expert_resolvers_help", "expert_engine_help", "expert_identification_help",
            "node_dns", "node_dns_automatic", "node_dns_encrypted", "node_dns_custom",
            "expert_identification", "expert_identification_details", "expert_geo_help", "expert_geoip_format",
            "expert_geosite_format", "expert_country_format", "expert_asn_format")
        for (locale in listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW", "values-ru",
            "values-vi", "values-ja-rJP", "values-ko-rKR")) {
            val strings = res.resolve(locale).listFiles()!!.filter { it.extension == "xml" }.flatMap { file ->
                val nodes = factory.newDocumentBuilder().parse(file).getElementsByTagName("string")
                (0 until nodes.length).map { nodes.item(it) as Element }
            }
            for (key in keys) {
                val matches = strings.filter { it.getAttribute("name") == key }
                assertEquals("$locale: $key", 1, matches.size)
                assertTrue("$locale: $key", matches.single().textContent.isNotBlank())
            }
        }
    }

    @Test fun legalDocumentsAreBundledVerbatimForOfflineAccess() {
        for ((source, resource) in listOf(
            "LICENSE" to "about_license.txt",
            "NOTICE" to "about_notice.txt",
            "PRIVACY_POLICY.md" to "about_privacy_policy.txt",
        )) {
            assertArrayEquals(source, repo.resolve(source).readBytes(),
                repo.resolve("app/src/main/res/raw/$resource").readBytes())
        }
    }
}
