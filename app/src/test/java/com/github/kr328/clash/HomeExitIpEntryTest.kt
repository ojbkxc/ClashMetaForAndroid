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

    @Test fun oneSharedPassiveAddressIsInsideTheProxySelectionCard() {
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
        assertEquals("TextView", action.tagName)
        assertEquals("wrap_content", action.getAttributeNS(android, "layout_height"))
        assertEquals("false", action.getAttributeNS(android, "singleLine"))
        assertFalse(action.hasAttributeNS(android, "ellipsize"))
        assertFalse(action.hasAttributeNS(android, "maxLines"))
        assertEquals("tnum", action.getAttributeNS(android, "fontFeatureSettings"))
        assertEquals("gone", action.getAttributeNS(android, "visibility"))
        assertFalse(action.hasAttributeNS(android, "onClick"))
        assertEquals(0, elements.count { it.getAttributeNS(android, "onClick").contains("Request.OpenExitIp") })
        assertFalse(read("design/src/main/res/layout/design_settings.xml").contains("Request.OpenExitIp"))
        for (locale in listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW")) {
            val xml = read("design/src/main/res/$locale/network_session_settings.xml")
            assertTrue("$locale must show IP only", xml.contains("""<string name="settings_exit_ip_entry">IP</string>"""))
        }
    }

    @Test fun foregroundObservationUsesSameVerifiedVpnForBothEngines() {
        val main = read("app/src/main/java/com/github/kr328/clash/MainActivity.kt")
        val settings = read("app/src/main/java/com/github/kr328/clash/SettingsActivity.kt")
        val design = read("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt")
        val observer = read("app/src/main/java/com/github/kr328/clash/ExitIpDialog.kt")
        assertFalse(main.contains("Request.OpenExitIp"))
        assertFalse(settings.contains("ExitIpDialog.show"))
        assertTrue(main.contains("maybeObserveHomeIp(snapshot.profileId, mode.name, node.name)"))
        assertTrue(main.contains("lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)"))
        assertTrue(main.contains("attempts.hasAttempted(::sameRoute)"))
        assertTrue(main.contains("attempts.reserve(android.os.SystemClock.elapsedRealtime())"))
        assertTrue(main.contains("override fun onPause() {\n        cancelHomeIp()"))
        assertTrue(main.contains("observedIp = observedIp"))
        assertFalse(main.contains("compactHomeIp"))
        assertTrue(design.contains("running && routeReadable && !modePending && targetRunning == null"))
        assertTrue(design.contains("proxyScope == HomeProxyScope.Tun"))
        assertTrue(design.contains("ip.setTextIfChanged(rawIp)"))
        assertTrue(design.contains("if (rawIp == null) View.GONE else View.VISIBLE"))
        assertTrue(observer.contains("ExitIpHomeMemory.attempts.commit(ticket, attempt, android.os.SystemClock.elapsedRealtime())"))
        val memory = read("app/src/main/java/com/github/kr328/clash/ExitIpHomeMemory.kt")
        val clear = memory.substringAfter("fun clear(expected: Watch? = null)").substringBefore("fun publish")
        assertTrue(clear.indexOf("current.generation.incrementAndGet()") in 0 until clear.indexOf("watch = null"))
        assertTrue(clear.indexOf("attempts.retireReservations()") in 0 until clear.indexOf("watch = null"))
        assertTrue(observer.contains("caps.ownerUid == Process.myUid()"))
        assertTrue(observer.contains(".socketFactory(network.socketFactory)"))
        assertTrue(observer.contains(".proxy(Proxy.NO_PROXY)"))
        assertTrue(observer.contains(".followRedirects(false)"))
        assertTrue(observer.contains("if (!mayPublish()) return false"))
        assertFalse(observer.contains("MaterialAlertDialogBuilder"))
        val layout = read("design/src/main/java/com/github/kr328/clash/design/view/HomeNodeHeadlineLayout.kt")
        assertTrue(layout.contains("ipStacked"))
        assertTrue(layout.contains("place(ip, 0, paddingTop + titleH + dp(2f))"))
    }
}
