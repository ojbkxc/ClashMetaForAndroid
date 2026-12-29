package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteGrid
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

class ProxyOptionsSheetTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component/ProxyMenu.kt").readText()

    @Test fun inlineColumnChoicesRetainPreferenceWhenGridAdapts() {
        val controls = source.substringAfter("fun columnChoices(").substringBefore("fun manualOnlySwitch(")
        assertTrue(controls.contains("listOf(2, 3).associateWith"))
        assertTrue(controls.contains("controls.check(buttons.getValue(RouteGrid.preferred(uiStore.proxyLine)).id)"))
        assertTrue(controls.contains("controls.setOnCheckedChangeListener"))
        assertTrue(controls.contains("changeColumns(chosen)"))
        assertTrue(controls.contains("minimumHeight = dp(48)"))
        assertTrue(controls.contains("val shown = actualColumns()"))
        assertTrue(controls.contains("shown != RouteGrid.preferred(uiStore.proxyLine)"))
        assertEquals(2, RouteGrid.columns(3, usableWidthDp = 320f, fontScale = 1.5f))
        assertEquals(3, RouteGrid.columns(3, usableWidthDp = 320f, fontScale = 1f))
        assertEquals(3, RouteGrid.preferred(3))
    }

    @Test fun sortValueIsTrailingAndSelectionWordingMatchesGroupMember() {
        val row = source.substringAfter("fun row(").substringBefore("fun choice(")
        assertTrue(row.contains("if (summary != null)"))
        assertTrue(row.contains("SettingsRowGeometry.stackAccessory"))
        assertTrue(row.contains("trailing.gravity = Gravity.START"))
        assertTrue(row.contains("gravity = Gravity.END"))
        assertFalse(row.contains("ellipsize"))
        assertTrue(row.contains("addView(trailing, LinearLayout.LayoutParams(-2, -2))"))
        assertTrue(row.contains("listOfNotNull(context.getString(title), summary)"))
        assertTrue(source.contains("R.string.proxy_more_locate_selection, selected, action = locateCurrent"))
        assertTrue(source.contains("listOf(ProxySort.Default, ProxySort.Title, ProxySort.Delay)"))
        assertTrue(source.contains("uiStore.proxySort = sorts[it]; requests.trySend(ProxyDesign.Request.ReloadAll)"))
    }

    @Test fun filterIsOneNativeSwitchAndKeepsExistingManualGroupPolicy() {
        val control = source.substringAfter("fun manualOnlySwitch(").substringBefore("heading(R.string.proxy_more_title)")
        assertTrue(control.contains("SwitchMaterial(context)"))
        assertTrue(control.contains("isChecked = uiStore.proxyExcludeNotSelectable"))
        assertTrue(control.contains("if (uiStore.proxyExcludeNotSelectable == checked)"))
        assertTrue(control.contains("uiStore.proxyExcludeNotSelectable = checked"))
        assertTrue(control.contains("requests.trySend(ProxyDesign.Request.ReLaunch)"))
        assertTrue(source.contains("manualOnlySwitch(advanced)"))
        assertFalse(source.contains("choice(advanced, R.drawable.ic_baseline_hide"))
        val activity = repo.resolve("app/src/main/java/com/github/kr328/clash/ProxyActivity.kt").readText()
        assertTrue(activity.contains("if (uiStore.proxyExcludeNotSelectable) manual else queryProxyGroupNames(false)"))
    }

    @Test fun advancedRemainsCollapsedAndPreservesOptionalActions() {
        val advanced = source.substringAfter("val advanced = LinearLayout(context)")
        assertTrue(advanced.contains("visibility = View.GONE"))
        assertTrue(source.substringBefore("val advanced = LinearLayout(context)").contains("if (canConfigurePurposes()) row(list"))
        assertFalse(advanced.contains("if (canConfigurePurposes()) row(advanced"))
        assertTrue(advanced.contains("if (canRestoreDefaultMode()) row(advanced"))
        assertTrue(advanced.contains("if (canTest()) row(advanced"))
        assertTrue(advanced.contains("route_latency_help_body"))
        assertTrue(advanced.contains("ViewCompat.setStateDescription"))
    }

    @Test fun labelsAreLocalizedForAllChineseVariantsAndDefaultLocale() {
        for (locale in listOf("values", "values-zh", "values-zh-rTW", "values-zh-rHK")) {
            val strings = DocumentBuilderFactory.newInstance().newDocumentBuilder()
                .parse(repo.resolve("design/src/main/res/$locale/proxy_list_options.xml"))
                .getElementsByTagName("string")
            val texts = (0 until strings.length).associate { index ->
                val string = strings.item(index) as Element
                string.getAttribute("name") to string.textContent
            }
            assertTrue(texts.getValue("proxy_more_locate_selection").isNotBlank())
            assertTrue(texts.getValue("proxy_more_manual_only").isNotBlank())
            assertTrue(texts.getValue("proxy_more_columns_adapted").contains("%1\$d"))
            if (locale == "values-zh") {
                assertEquals("定位当前选择", texts["proxy_more_locate_selection"])
                assertEquals("仅显示手动选择组", texts["proxy_more_manual_only"])
            }
        }
    }
}
