package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

/** Static source and XML contract checks for UI surface consistency. Not a real-device render check. */
class DesignSurfacePolishTest {
    private val repo = generateSequence(File(System.getProperty("user.dir") ?: ".").canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
    private val res = repo.resolve("design/src/main/res")
    private val android = "http://schemas.android.com/apk/res/android"
    private val appNs = "http://schemas.android.com/apk/res-auto"

    private fun elements(layout: String): List<Element> {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(res.resolve("layout/$layout.xml"))
        val nodes = doc.getElementsByTagName("*")
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }

    private fun strings(folder: String): Map<String, String> {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(res.resolve("$folder/strings.xml"))
        val nodes = doc.getElementsByTagName("string")
        val seen = linkedMapOf<String, String>()
        for (i in 0 until nodes.length) {
            val el = nodes.item(i) as Element
            val name = el.getAttribute("name")
            assertFalse("Duplicate string '$name' in $folder/strings.xml", name in seen)
            seen[name] = el.textContent
        }
        return seen
    }

    @Test fun localAppRoutingPanelMatchesWebsiteTabGeometryAccessibilityAndCaching() {
        val layout = elements("design_local_purpose")
        val ids = layout.map { it.getAttributeNS(android, "id") }
        for (old in listOf("purpose_tabs", "page_websites", "page_apps"))
            assertFalse(ids.contains("@+id/$old"))
        assertTrue(ids.contains("@+id/purpose_page_content"))

        val pageDesign = design.resolve("LocalPurposeDesign.kt").readText()
        assertTrue(pageDesign.contains("onSwitchCategory = { selectAppTab(true) }"))
        assertTrue(pageDesign.contains("onSwitchCategory = { selectAppTab(false) }"))
        assertTrue(pageDesign.contains("if (isAppTab == app || panel.savePending || appPanel.saving) return"))
        assertTrue(pageDesign.contains("onBusyChanged = { busy ->"))
        assertTrue(pageDesign.contains("val busy = if (isAppTab) appBusy else websiteBusy"))
        val sheet = design.resolve("component/LocalPurposeRouteSheet.kt").readText()
        assertTrue(sheet.contains("body.limitReadableWidth()"))
        assertTrue(sheet.contains("local_purpose_switch_to_apps"))
        assertTrue(sheet.contains("compactActions.visibility = if (fullPage) View.VISIBLE else View.GONE"))
        assertTrue(sheet.contains("else if (fullPage && group.isEmpty())"))
        val panel = design.resolve("component/LocalAppRoutePanel.kt").readText()
        assertTrue(panel.contains("local_purpose_switch_to_websites"))
        assertTrue(panel.contains("if (row.showPackage) VISIBLE else GONE"))
        assertTrue(panel.contains("if (lineText.isEmpty()) GONE else VISIBLE"))
        assertTrue(panel.contains("item.packageName.contains(needle, true)"))
        assertTrue(panel.contains("limitReadableWidth()"))
        assertTrue(panel.contains("RecyclerView.LayoutParams(\n                ViewGroup.LayoutParams.MATCH_PARENT,"))
        assertTrue(panel.contains("RippleDrawable("))
        assertTrue(panel.contains("if (renderedOnlySaved != onlySaved)"))
        assertTrue(panel.contains("private fun rebuildBaseItems()"))
        assertTrue(panel.contains("clearSearchButton"))
        assertTrue(panel.contains("EditorInfo.IME_ACTION_SEARCH"))
        assertTrue(panel.contains("EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING"))
        assertTrue(panel.contains("View.IMPORTANT_FOR_AUTOFILL_NO"))
        assertTrue(panel.contains("R.attr.colorStatusSuccess"))
        assertTrue(panel.contains("R.attr.colorStatusWarning"))
        assertTrue(panel.contains("R.attr.colorStatusError"))
        assertTrue(panel.contains("holder.root.alpha = 1f"))
        assertTrue(panel.contains("holder.root.contentDescription ="))
        assertTrue(panel.contains("override fun onViewRecycled(holder: Holder)"))
        assertTrue(panel.contains("holder.clearIconJob()"))
    }

    @Test fun secondaryScreensApplySharedReadablePageWidth() {
        val files = design.resolve("FilesDesign.kt").readText()
        assertTrue(files.contains("binding.filesEmptyBody.limitReadableWidth()"))
        assertTrue(files.contains("it.limitReadableWidth()"))
        assertTrue(files.contains("binding.filesMenuBody.limitReadableWidth()"))

        val providers = design.resolve("ProvidersDesign.kt").readText()
        assertTrue(providers.contains("binding.emptyMessage.limitReadableWidth()"))
        assertTrue(providers.contains("binding.mainList.recyclerList.limitReadableWidth()"))

        val properties = design.resolve("PropertiesDesign.kt").readText()
        assertTrue(properties.contains("binding.propertiesBody.limitReadableWidth()"))

        val newProfile = design.resolve("NewProfileDesign.kt").readText()
        assertTrue(newProfile.contains("it.limitReadableWidth()"))

        val crashed = design.resolve("AppCrashedDesign.kt").readText()
        assertTrue(crashed.contains("binding.scrollRoot.limitReadableWidth()"))

        val accessControl = design.resolve("AccessControlDesign.kt").readText()
        assertTrue(accessControl.contains("binding.searchHeader.limitReadableWidth()"))
        assertTrue(accessControl.contains("binding.mainList.limitReadableWidth()"))
        assertTrue(accessControl.contains("binding.emptyMessage.limitReadableWidth()"))
    }

    @Test fun connectionsReuseTheHomeCardRowsAndExpandInPlace() {
        val source = design.resolve("view/HomeTrafficRankingCard.kt").readText()
        val row = source.substringAfter("private fun connectionRow(").substringBefore("private fun row()")
        assertTrue(row.contains("val row = row()"))
        assertTrue(row.contains("row.container.setOnClickListener"))
        assertTrue(row.contains("detail.visibility = if (open) VISIBLE else GONE"))
        assertTrue(row.contains("row.bar.visibility = GONE"))
        assertFalse(row.contains("resolveThemedColor("))
        val details = design.resolve("ConnectionsDesign.kt").readText()
        assertTrue(details.contains("page.rows.subList(slice.start, slice.end)"))
        assertTrue(details.contains("rows.removeAllViews()"))
        assertTrue(details.contains("R.string.connection_details_chain_unknown"))
        assertTrue(details.contains("R.string.connection_details_rate_reset"))
    }

    @Test fun activeChineseSettingsAndAboutStringsAreTranslatedAndDefaultIsEnglish() {
        val en = strings("values")
        assertEquals("Profile: Active", en["format_profile_active"])
        assertEquals("Profile: Inactive", en["format_profile_inactive"])

        val required = listOf(
            "version",
            "qr",
            "secret",
            "tun_stack_mode",
            "format_profile_active",
            "format_profile_inactive",
            "sniff_http_ports",
            "sniff_http_override_destination",
            "sniff_tls_ports",
            "sniff_tls_override_destination",
            "sniff_quic_ports",
            "sniff_quic_override_destination",
        )
        for (locale in listOf("values-zh", "values-zh-rTW", "values-zh-rHK")) {
            val localized = strings(locale)
            for (key in required) {
                val value = localized[key]
                assertTrue("Missing '$key' in $locale/strings.xml", !value.isNullOrBlank())
                assertFalse("Untranslated '$key' in $locale/strings.xml", value == en[key])
            }
        }
    }
}
