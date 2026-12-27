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
        assertTrue(main.contains("UpdateChecker.allowForegroundStart"))
    }

    @Test fun networkPageAllowsTopLevelRunningTipsWithoutAnInitializedSection() {
        val grouped = repo.resolve("design/src/main/java/com/github/kr328/clash/design/GroupedSettings.kt").readText()
        assertFalse(grouped.contains("lateinit var rows"))
        assertTrue(grouped.contains("get() = rows ?: page.root"))
        val network = repo.resolve("design/src/main/java/com/github/kr328/clash/design/NetworkSettingsDesign.kt").readText()
        assertTrue(network.contains("if (running) tips(R.string.settings_simple_network_locked)"))
        assertTrue(network.contains("view.visibility = if (availability.filtersApps) View.VISIBLE else View.GONE"))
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
