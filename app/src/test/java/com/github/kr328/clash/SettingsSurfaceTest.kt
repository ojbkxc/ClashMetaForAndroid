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
        assertEquals(listOf("OpenPlugins", "StartApp", "StartNetwork", "OpenLogs", "OpenAbout",
            "StartOverride", "StartMetaFeature", "StartRoot"), actions)
        assertEquals("gone", (rows.item(0) as Element).getAttributeNS(
            "http://schemas.android.com/apk/res/android", "visibility",
        ))
        // A GONE first row shares the existing card, so Go gets no separate empty group.
        assertSame(rows.item(0).parentNode, rows.item(1).parentNode)
        assertSame(rows.item(1).parentNode, rows.item(2).parentNode)
        assertEquals("wrap_content", (rows.item(0).parentNode as Element).getAttributeNS(
            "http://schemas.android.com/apk/res/android", "layout_height",
        ))
        val settings = repo.resolve("design/src/main/java/com/github/kr328/clash/design/SettingsDesign.kt").readText()
        assertTrue(settings.contains("binding.pluginsEntry.visibility = if (rust) View.VISIBLE else View.GONE"))
        assertTrue(settings.contains("if (request == Request.OpenPlugins && !rust) return"))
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

    @Test fun settingsNoLongerDuplicateHomeConnectionsAndAvoidEmptyLogArchives() {
        val src = repo.resolve("app/src/main/java/com/github/kr328/clash")
        val activity = src.resolve("SettingsActivity.kt").readText()
        assertFalse(activity.contains("startActivity(ConnectionsActivity::class.intent)"))
        assertFalse(activity.contains("OpenConnections"))
        assertFalse(repo.resolve("design/src/main/java/com/github/kr328/clash/design/SettingsDesign.kt")
            .readText().contains("OpenConnections"))
        assertFalse(repo.resolve("app/src/main/AndroidManifest.xml").readText().contains(".ToolsActivity"))
        assertTrue(activity.contains("LogsActivity.destination("))
        assertTrue(src.resolve("LogsActivity.kt").readText().contains("if (savedLogs(context).any())"))
    }

    @Test fun newSessionSettingsAreVisibleAndDoNotDuplicateExistingControls() {
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
        val net = design.resolve("NetworkSettingsDesign.kt").readText()
        val app = design.resolve("AppSettingsDesign.kt").readText()
        val settings = repo.resolve("design/src/main/res/layout/design_settings.xml").readText()
        val settingsActivity = repo.resolve("app/src/main/java/com/github/kr328/clash/SettingsActivity.kt").readText()
        assertFalse(settings.contains("Request.OpenExitIp"))
        assertFalse(settingsActivity.contains("ExitIpDialog.show"))
        assertFalse(design.resolve("SettingsDesign.kt").readText().contains("OpenExitIp"))
        assertEquals(1, Regex("value = srvStore::allowIpv6").findAll(net).count())
        assertTrue(net.indexOf("value = srvStore::allowIpv6") in 0 until net.indexOf("advanced {"))
        assertTrue(net.contains("configure = vpnDependencies::add"))
        assertTrue(net.contains("tunIpv6 == true ->"))
        assertTrue(net.contains("tunIpv6 == false ->"))
        assertTrue(net.contains("else -> R.string.settings_ipv6_unknown_summary"))
        assertEquals(1, Regex("value = behavior::autoRestart").findAll(app).count())
        val appAdvanced = app.indexOf("advanced {")
        assertTrue(app.indexOf("value = behavior::autoRestart") in 0 until appAdvanced)
        assertTrue(app.indexOf("value = srvStore::dynamicNotification") in 0 until appAdvanced)
        assertEquals(1, Regex("value = srvStore::dynamicNotification").findAll(app).count())
        assertTrue(app.indexOf("value = uiStore::hideAppIcon") > appAdvanced)
        assertTrue(app.indexOf("value = uiStore::hideFromRecents") > appAdvanced)
        assertTrue(app.substringAfter("value = srvStore::dynamicNotification").substringBefore("advanced {").contains("enabled = !running"))
        assertTrue(settings.contains("@string/settings_application_entry_summary"))
    }

    @Test fun sessionSettingTranslationsAndSharedRowsStayResponsive() {
        val res = repo.resolve("design/src/main/res")
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val ns = "http://schemas.android.com/apk/res/android"
        val names = listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW").map { locale ->
            val doc = factory.newDocumentBuilder().parse(res.resolve("$locale/network_session_settings.xml"))
            val nodes = doc.getElementsByTagName("string")
            (0 until nodes.length).map { (nodes.item(it) as Element).getAttribute("name") }.toSet()
        }
        assertEquals(11, names.first().size)
        assertTrue(names.all { it == names.first() })
        for (layout in listOf("component_settings_row.xml", "preference_switch.xml", "preference_clickable.xml")) {
            val xml = factory.newDocumentBuilder().parse(res.resolve("layout/$layout"))
            val containers = xml.getElementsByTagName("LinearLayout")
            assertEquals("52dp", (containers.item(0) as Element).getAttributeNS(ns, "minHeight"))
            val texts = xml.getElementsByTagName("TextView")
            for (i in 0 until texts.length) {
                val text = texts.item(i) as Element
                assertEquals("wrap_content", text.getAttributeNS(ns, "layout_height"))
                assertFalse(text.hasAttributeNS(ns, "maxLines"))
                assertTrue(text.getAttributeNS(ns, "textColor").startsWith("?attr/"))
            }
        }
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
        assertTrue(network.contains("clicked { requests.trySend(Request.StartAccessControlList) }"))
        // App routing is ordinary settings, while transport internals stay in Advanced.
        val advanced = network.indexOf("advanced {")
        assertTrue(network.indexOf("clickable(title = R.string.app_vpn_scope_title)") in 0 until advanced)
        assertTrue(network.indexOf("value = srvStore::dnsHijacking") > advanced)
        assertTrue(network.indexOf("value = srvStore::tunStackMode") > advanced)
        assertTrue(network.indexOf("value = srvStore::bypassPrivateNetwork") > advanced)
        assertTrue(network.indexOf("value = srvStore::allowBypass") > advanced)
        val goOnly = network.indexOf("if (!rust) {", advanced)
        assertTrue(goOnly > advanced)
        for (property in listOf("dnsHijacking", "systemProxy", "tunStackMode"))
            assertTrue(network.indexOf("value = srvStore::$property") > goOnly)
        assertTrue(network.indexOf("if (rust && srvStore.needsRustNetworkRepair)") in 0 until advanced)
        assertTrue(network.contains("vpnDependencies.forEach { it.enabled = availability.tunOptionsEditable }"))
    }

    @Test fun appScopeShowsSavedModeAndKeepsOneSaveButtonOutsideTheList() {
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
        val network = design.resolve("NetworkSettingsDesign.kt").readText()
        assertFalse(network.contains("R.string.nested_app_routing"))
        assertFalse(network.contains("R.string.app_vpn_scope_help"))
        assertTrue(network.contains("showAppScope(savedAppMode)"))
        val activity = repo.resolve("app/src/main/java/com/github/kr328/clash/NetworkSettingsActivity.kt").readText()
        assertTrue(activity.substringAfter("Event.ActivityStart ->").contains("design.showAppScope(savedMode())"))

        val editor = design.resolve("AccessControlDesign.kt").readText()
        assertEquals(1, Regex.fromLiteral("requests.trySend(Request.Apply)").findAll(editor).count())
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val layout = factory.newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/design_access_control.xml"))
        val ns = "http://schemas.android.com/apk/res/android"
        val controls = layout.getElementsByTagName("com.google.android.material.button.MaterialButton")
        assertEquals(1, controls.length)
        val button = controls.item(0) as Element
        val list = layout.getElementsByTagName("com.github.kr328.clash.design.view.AppRecyclerView").item(0) as Element
        assertSame(list.parentNode, button.parentNode)
        assertEquals("1", list.getAttributeNS(ns, "layout_weight"))
        assertEquals("@string/app_vpn_scope_apply", button.getAttributeNS(ns, "text"))
        assertEquals("48dp", button.getAttributeNS(ns, "minHeight"))
        assertEquals("wrap_content", button.getAttributeNS(ns, "layout_height"))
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
        val keys = listOf("settings_icons_notifications", "override", "meta_features", "dont_modify", "reset_override_settings_message",
            "expert_connection_summary", "expert_routing_summary", "expert_ports_help", "expert_controller_help",
            "expert_dns_help", "expert_resolvers_help", "expert_engine_help", "expert_identification_help",
            "node_dns", "node_dns_automatic", "node_dns_encrypted", "node_dns_custom",
            "expert_identification", "expert_identification_details", "expert_geo_help", "expert_geoip_format",
            "expert_geosite_format", "expert_country_format", "expert_asn_format",
            "settings_logs_summary", "settings_summary_pair", "settings_summary_ipv6_on",
            "settings_summary_ipv6_off", "settings_summary_engine_rust", "settings_summary_engine_go")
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
        assertTrue(res.resolve("layout/design_settings.xml").readText().contains("@drawable/bg_settings_card"))
        assertTrue(res.resolve("layout/component_nested_settings_group.xml").readText().contains("@drawable/bg_settings_card"))
        assertTrue(res.resolve("layout/component_nested_settings_advanced.xml").readText().contains("@drawable/bg_settings_card"))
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
