package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

class CompactListsTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val res = repo.resolve("design/src/main/res")
    private val android = "http://schemas.android.com/apk/res/android"
    private fun layout(name: String) = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        .newDocumentBuilder().parse(res.resolve("layout/$name"))

    @Test fun savedUrlTypeRowIsGoneButUnsavedStillHasAStatus() {
        val nodes = layout("adapter_profile.xml").getElementsByTagName("TextView")
        val row = (0 until nodes.length).map { nodes.item(it) as Element }.single {
            it.getAttributeNS(android, "text").contains("profile_ui_unsaved")
        }
        assertTrue(row.getAttributeNS(android, "visibility").contains("profile.pending || profile.type != Type.Url"))
        assertTrue(row.getAttributeNS(android, "text").contains("profile.type == Type.Url ? @string/profile_ui_unsaved"))
    }

    @Test fun purposeSettingsLiveOnlyInMoreAndEmptySelectionCardIsHidden() {
        val doc = layout("design_proxy.xml")
        val nodes = doc.getElementsByTagName("*")
        assertFalse((0 until nodes.length).map { nodes.item(it) as Element }
            .any { it.getAttributeNS(android, "id") == "@+id/local_purpose_settings" })
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/ProxyDesign.kt").readText()
        assertTrue(source.contains("binding.chooseRoutePurpose.visibility == View.VISIBLE"))
        assertTrue(source.contains("configurePurposes = { openLocalPurposeRoutes() }"))
        val menu = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component/ProxyMenu.kt").readText()
        assertTrue(menu.substringBefore("val advanced = LinearLayout(context)").contains("if (canConfigurePurposes()) row(list"))
        assertFalse(menu.contains("if (canConfigurePurposes()) row(advanced"))
    }

    @Test fun homeUsesCompactSubscriptionActionsAndNoInlineModeButtons() {
        val doc = layout("design_main.xml")
        val nodes = doc.getElementsByTagName("*")
        fun byId(id: String) = (0 until nodes.length).map { nodes.item(it) as Element }.single {
            it.getAttributeNS(android, "id") == "@+id/$id"
        }
        val plus = byId("btn_import_subscription")
        val sync = byId("btn_quick_sync")
        assertEquals("ImageButton", plus.tagName)
        assertEquals("ImageButton", sync.tagName)
        assertEquals(plus.parentNode, sync.parentNode)
        assertEquals("48dp", plus.getAttributeNS(android, "layout_width"))
        assertEquals("48dp", sync.getAttributeNS(android, "layout_width"))
        assertEquals("1", byId("home_node_title").getAttributeNS(android, "maxLines"))
        assertEquals("14sp", byId("home_node_title").getAttributeNS(android, "textSize"))
        assertEquals("12sp", byId("profile_flow_info").getAttributeNS(android, "textSize"))
        assertEquals("48dp", byId("status_title").getAttributeNS(android, "minHeight"))
        assertFalse((0 until nodes.length).map { nodes.item(it) as Element }
            .any { it.getAttributeNS(android, "id") == "@+id/proxy_subtitle" })
        assertEquals("gone", (byId("home_mode_rule").parentNode as Element).getAttributeNS(android, "visibility"))
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(source.contains("heroMode == lastHeroMode"))
        assertTrue(source.contains("binding.statusTitle.setOnClickListener { onStatusModeClicked() }"))
        assertTrue(source.contains("binding.statusTitle.isClickable = next != null"))
        assertTrue(source.contains("modeChanged && statusTitle.isClickable"))
        assertTrue(source.contains("ValueAnimator.areAnimatorsEnabled()"))
        assertTrue(source.indexOf("statusTitle.setText(modeLabel ?: title)") <
            source.indexOf("statusTitle.animate().alpha(1f)"))
        assertTrue(source.contains("effectiveMode.takeIf { state == HomeConnectionState.Connected && proxyScope == HomeProxyScope.Tun }"))
    }

    @Test fun regionPillsAreCompactWithoutReducingTouchTargetsOrAddingEmptyChoices() {
        val nodes = layout("design_proxy.xml").getElementsByTagName("HorizontalScrollView")
        val scroll = (0 until nodes.length).map { nodes.item(it) as Element }.single {
            it.getAttributeNS(android, "id") == "@+id/region_filter_scroll"
        }
        assertEquals("0dp", scroll.getAttributeNS(android, "paddingVertical"))
        assertEquals("horizontal", scroll.getAttributeNS(android, "requiresFadingEdge"))
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/ProxyDesign.kt").readText()
        val build = source.substringAfter("private fun buildRegionChips()").substringBefore("private fun routeChipBackground")
        assertTrue(build.contains("minimumHeight = (48f * density)"))
        assertTrue(build.contains("minimumWidth = (56f * density)"))
        assertTrue(build.contains("maxLines = 1"))
        assertTrue(build.contains("filter { it.first in available }"))
        assertTrue(build.contains("lastDisplayedRegion = null"))
        val styles = source.substringAfter("private fun updateRegionChipStyles()").substringBefore("private fun updateRegionVisibility()")
        assertTrue(styles.contains("InsetDrawable("))
        assertTrue(styles.contains("val inset = (8f * density)"))
        assertTrue(styles.contains("radiusDp = 16f"))
        assertTrue(styles.contains("setStateDescription"))
        assertTrue(styles.contains("updateRegionVisibility()"))
    }

    @Test fun proxyPageNoLongerHasThePermanentLatencySummary() {
        val doc = layout("design_proxy.xml")
        val nodes = doc.getElementsByTagName("*")
        assertFalse((0 until nodes.length).map { nodes.item(it) as Element }
            .any { it.getAttributeNS(android, "id") == "@+id/node_test_coverage" })
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/ProxyDesign.kt").readText()
        assertTrue(source.contains("binding.currentRoute.visibility = if (requested != null) View.VISIBLE else View.GONE"))
        assertTrue(source.contains("locateCurrent = { requestLocateCurrent() }"))
    }
}
