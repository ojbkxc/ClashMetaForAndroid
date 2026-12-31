package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Verify actual layout/navigation ownership without initiating a network probe. */
class HomeExitIpEntryTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val android = "http://schemas.android.com/apk/res/android"
    private fun read(path: String) = repo.resolve(path).readText()
    private fun layout(name: String) = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/$name.xml"))

    @Test fun oneSharedHomeEntryIsReachableAndSeparateFromProxySelection() {
        val nodes = layout("design_main").getElementsByTagName("*")
        val elements = (0 until nodes.length).map { nodes.item(it) as Element }
        val action = elements.single { it.getAttributeNS(android, "id") == "@+id/home_node_ip" }
        val proxy = elements.single { it.getAttributeNS(android, "id") == "@+id/card_proxy" }
        val title = elements.single { it.getAttributeNS(android, "id") == "@+id/home_node_title" }
        val plan = elements.single { it.getAttributeNS(android, "id") == "@+id/home_node_plan" }
        val headline = elements.single { it.getAttributeNS(android, "id") == "@+id/home_node_headline" }
        assertTrue(headline.tagName.endsWith("HomeNodeHeadlineLayout"))
        assertSame(headline, title.parentNode)
        assertSame(headline, action.parentNode)
        assertSame(headline, plan.parentNode)
        val children = (0 until headline.childNodes.length)
            .mapNotNull { headline.childNodes.item(it) as? Element }
        assertEquals(listOf(title, action, plan), children)
        assertEquals("@+id/home_node_summary", (headline.parentNode as Element).getAttributeNS(android, "id"))
        assertTrue(proxy.getAttributeNS(android, "onClick").contains("Request.OpenProxy"))
        assertTrue(action.tagName.endsWith("MaterialButton"))
        assertEquals("48dp", action.getAttributeNS(android, "minHeight"))
        assertEquals("wrap_content", action.getAttributeNS(android, "layout_height"))
        assertEquals("true", action.getAttributeNS(android, "singleLine"))
        assertEquals("1", action.getAttributeNS(android, "maxLines"))
        assertEquals("middle", action.getAttributeNS(android, "ellipsize"))
        assertEquals("tnum", action.getAttributeNS(android, "fontFeatureSettings"))
        assertEquals("@string/settings_exit_ip_entry", action.getAttributeNS(android, "text"))
        assertEquals("@string/settings_exit_ip_entry_summary", action.getAttributeNS(android, "contentDescription"))
        assertEquals(1, elements.count { it.getAttributeNS(android, "onClick").contains("Request.OpenExitIp") })
        assertFalse(read("design/src/main/res/layout/design_settings.xml").contains("Request.OpenExitIp"))
        for (locale in listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW")) {
            val xml = read("design/src/main/res/$locale/network_session_settings.xml")
            assertTrue("$locale must show IP only", xml.contains("""<string name="settings_exit_ip_entry">IP</string>"""))
        }
    }

    @Test fun onlyExplicitHomeRequestReusesTheSameConsentAndVpnuPathForBothEngines() {
        val main = read("app/src/main/java/com/github/kr328/clash/MainActivity.kt")
        val settings = read("app/src/main/java/com/github/kr328/clash/SettingsActivity.kt")
        val design = read("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt")
        val dialog = read("app/src/main/java/com/github/kr328/clash/ExitIpDialog.kt")
        assertEquals(1, Regex("ExitIpDialog\\.show\\(").findAll(main).count())
        assertFalse(settings.contains("ExitIpDialog.show"))
        val route = main.substringAfter("MainDesign.Request.OpenExitIp ->").substringBefore("MainDesign.Request.OpenPurposeRecovery")
        assertTrue(route.contains("activityStarted && clashRunning && design.canDetectExitIp"))
        assertTrue(route.contains("connectionTimeout?.isActive != true && pendingMode == null"))
        assertTrue(route.contains("ExitIpDialog.show(this@MainActivity)"))
        assertFalse(route.contains("Clash.isRust"))
        assertTrue(design.contains("if (request == Request.OpenExitIp && !canDetectExitIp) return"))
        assertTrue(design.contains("running && routeReadable && !modePending && targetRunning == null"))
        assertTrue(design.contains("proxyScope == HomeProxyScope.Tun"))
        assertTrue(design.contains("rawIp ?: context.getString(R.string.settings_exit_ip_entry)"))
        assertTrue(dialog.contains("setPositiveButton(R.string.exit_ip_detect)"))
        assertTrue(dialog.contains("caps.ownerUid == Process.myUid()"))
        assertTrue(dialog.contains(".socketFactory(network.socketFactory)"))
        assertTrue(dialog.contains(".proxy(Proxy.NO_PROXY)"))
    }
}
