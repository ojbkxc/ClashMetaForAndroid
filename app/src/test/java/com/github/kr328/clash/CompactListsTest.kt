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

    @Test fun purposeSettingsLiveAtFixedRegionRowEndAndEmptySelectionCardIsHidden() {
        val doc = layout("design_proxy.xml")
        val nodes = doc.getElementsByTagName("*")
        assertFalse((0 until nodes.length).map { nodes.item(it) as Element }
            .any { it.getAttributeNS(android, "id") == "@+id/local_purpose_settings" })
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/ProxyDesign.kt").readText()
        assertTrue(source.contains("binding.chooseRoutePurpose.visibility == View.VISIBLE"))
        val row = (0 until nodes.length).map { nodes.item(it) as Element }.single {
            it.getAttributeNS(android, "id") == "@+id/region_filter_row"
        }
        val quick = (0 until nodes.length).map { nodes.item(it) as Element }.single {
            it.getAttributeNS(android, "id") == "@+id/local_purpose_quick"
        }
        assertEquals(row, quick.parentNode)
        assertEquals(quick, (0 until row.childNodes.length).map { row.childNodes.item(it) }
            .filterIsInstance<Element>().last())
        assertEquals("48dp", quick.getAttributeNS(android, "minHeight"))
        assertTrue(source.contains("setOnClickListener { openLocalPurposeRoutes() }"))
        assertTrue(source.contains("val showRouting = effectiveMode == TunnelState.Mode.Rule"))
        assertTrue(source.contains("binding.localPurposeQuick.visibility = if (showRouting) View.VISIBLE else View.GONE"))
        assertTrue(source.contains("occupied(clear) + occupied(routing)"))
        val menu = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component/ProxyMenu.kt").readText()
        assertFalse(menu.contains("R.string.local_purpose_entry"))
        assertFalse(menu.contains("configurePurposes"))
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

    @Test fun routingOpensOwnActivityAndKeepsOfflineRecoverySheetSeparate() {
        val manifest = javax.xml.parsers.DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("app/src/main/AndroidManifest.xml"))
        val activities = manifest.getElementsByTagName("activity")
        val page = (0 until activities.length).map { activities.item(it) as Element }.single {
            it.getAttributeNS(android, "name") == ".LocalPurposeActivity"
        }
        assertEquals("false", page.getAttributeNS(android, "exported"))
        assertEquals("adjustResize", page.getAttributeNS(android, "windowSoftInputMode"))
        val doc = layout("design_local_purpose.xml")
        val nodes = doc.getElementsByTagName("*")
        assertTrue((0 until nodes.length).map { nodes.item(it) as Element }.any {
            it.getAttributeNS(android, "id") == "@+id/purpose_page_content" &&
                it.getAttributeNS(android, "layout_weight") == "1"
        })
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design/LocalPurposeDesign.kt").readText()
        assertTrue(design.contains("fullPage = true"))
        assertTrue(design.contains("panel.pageContent()"))
        val proxy = repo.resolve("app/src/main/java/com/github/kr328/clash/ProxyActivity.kt").readText()
        assertTrue(proxy.contains("startActivity(LocalPurposeActivity::class.intent)"))
        assertFalse(proxy.contains("patchLocalPurposeRoute("))
        val activity = repo.resolve("app/src/main/java/com/github/kr328/clash/LocalPurposeActivity.kt").readText()
        assertTrue(activity.contains("mode != TunnelState.Mode.Rule"))
        assertTrue(activity.contains("classifyPurposeSave("))
        val operation = repo.resolve("app/src/main/java/com/github/kr328/clash/util/LocalPurposeOperationState.kt").readText()
        assertTrue(operation.contains("observed.acknowledges("))
        val main = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(main.contains("restoreOnly = true"))
    }
}
