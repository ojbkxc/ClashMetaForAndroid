package com.github.kr328.clash

import com.github.kr328.clash.design.model.SettingsRowGeometry
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

class SettingsPolishTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
    private val layouts = repo.resolve("design/src/main/res/layout")

    @Test fun dynamicValuesStackForNarrowWindowsLargeFontsOrLongText() {
        for (width in listOf(320, 360, 393, 412)) {
            for (scale in listOf(1f, 1.3f, 1.5f)) {
                assertEquals("$width at $scale", width <= 360 || scale >= 1.3f,
                    SettingsRowGeometry.stackAccessory(width, scale, 150f * scale))
                assertTrue(SettingsRowGeometry.stackAccessory(width, scale, 520f))
            }
        }
        assertTrue(SettingsRowGeometry.stackAccessory(900, 1f, 520f)) // readable width cap
        assertFalse(SettingsRowGeometry.stackAccessory(412, 1f, 250f))
    }

    @Test fun ordinarySettingsTouchTargetsRemainAccessibleAndWrap() {
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val ns = "http://schemas.android.com/apk/res/android"
        for (name in listOf("component_settings_row", "preference_clickable", "preference_switch")) {
            val root = factory.newDocumentBuilder().parse(layouts.resolve("$name.xml"))
                .getElementsByTagName("LinearLayout").item(0) as Element
            assertEquals("wrap_content", root.getAttributeNS(ns, "layout_height"))
            assertTrue(root.getAttributeNS(ns, "minHeight").removeSuffix("dp").toInt() >= 48)
        }
    }

    @Test fun diagnosticsKeepCompleteExportClearConfirmationAndPrivacy() {
        val source = design.resolve("LogcatDesign.kt").readText()
        val layout = layouts.resolve("design_logcat.xml").readText()
        assertTrue(layout.contains("@+id/export_all_logs"))
        assertTrue(layout.contains("@+id/clear_all_logs"))
        assertTrue(layout.contains("@string/diag_export_all"))
        assertTrue(layout.contains("@string/diag_clear_all"))
        assertTrue(source.contains("binding.exportAllLogs.setOnClickListener { requests.trySend(Request.Export) }"))
        assertTrue(source.contains("binding.clearAllLogs.setOnClickListener { confirmClearAll() }"))
        val confirm = source.substringAfter("private fun confirmClearAll()").substringBefore("suspend fun patchMessages")
        assertTrue(confirm.contains(".setMessage(R.string.diag_clear_confirm)"))
        assertTrue(confirm.contains(".setNegativeButton(R.string.cancel, null)"))
        assertTrue(confirm.contains(".setPositiveButton(R.string.clear) { _, _ -> requests.trySend(Request.ClearAll) }"))
        assertTrue(source.contains("Request.ShareReport"))
        assertTrue(source.contains("LogPrivacy.redact(it.message)"))
        val status = source.substringAfter("val badges =").substringBefore("if (requestedRows == rows)")
        assertTrue(status.contains("log_search_active"))
        assertFalse(status.contains("search.take"))
        assertFalse(status.contains("search.toString()"))
    }

    @Test fun logDisplayDiffDoesNotRebuildEntireRecyclerWithLiveUpdates() {
        val source = design.resolve("LogcatDesign.kt").readText()
        val adapter = design.resolve("adapter/LogMessageAdapter.kt").readText()
        assertTrue(adapter.contains("ListAdapter<LogMessage, LogMessageAdapter.Holder>"))
        assertTrue(adapter.contains("oldItem == newItem"))
        assertTrue(source.contains("adapter.submitList(rows.takeIf { it.isNotEmpty() })"))
        assertTrue(source.contains("userSequence == userScrollSequence"))
        assertTrue(source.contains("request != displaySequence"))
        assertFalse(source.contains("notifyDataSetChanged()"))
    }

    @Test fun subscriptionInformationIsReadOnlyAndOnlyVisibleWhenSupplied() {
        val menu = design.resolve("component/ProxyMenu.kt").readText()
        assertTrue(menu.contains("if (subscriptionHints().isNotEmpty())"))
        val sheet = menu.substringAfter("private fun showSubscriptionInfo(").substringBefore("private fun dp(")
        assertTrue(sheet.contains("for (label in labels)"))
        assertFalse(sheet.contains("setOnClickListener"))
        assertFalse(sheet.contains("requests.trySend"))
        assertFalse(sheet.contains("uiStore."))
    }
}
