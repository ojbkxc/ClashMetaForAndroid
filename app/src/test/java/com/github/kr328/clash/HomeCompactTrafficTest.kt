package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

class HomeCompactTrafficTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val android = "http://schemas.android.com/apk/res/android"

    private fun view(layout: String, id: String): Element {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/$layout.xml"))
        val nodes = doc.getElementsByTagName("*")
        return (0 until nodes.length).map { nodes.item(it) as Element }
            .single { it.getAttributeNS(android, "id") == "@+id/$id" }
    }

    @Test fun homeTrafficAmountsClusterAroundCenterAndPreserveBalance() {
        val row = view("design_main", "status_traffic_row")
        assertEquals("@{showFirstSetup ? View.GONE : View.VISIBLE}", row.getAttributeNS(android, "visibility"))
        assertEquals("24sp", row.getAttributeNS(android, "layout_height"))
        val upload = view("design_main", "traffic_upload")
        val download = view("design_main", "traffic_download")
        assertEquals("end|center_vertical", upload.getAttributeNS(android, "gravity"))
        assertEquals("start|center_vertical", download.getAttributeNS(android, "gravity"))
        assertEquals("@string/home_live_upload_unknown", upload.getAttributeNS(android, "text"))
        assertEquals("@string/home_live_download_unknown", download.getAttributeNS(android, "text"))
        for (item in listOf(upload, download)) {
            assertEquals("12sp", item.getAttributeNS(android, "textSize"))
            assertEquals("1", item.getAttributeNS(android, "layout_weight"))
            assertEquals("0dp", item.getAttributeNS(android, "layout_width"))
            assertEquals("match_parent", item.getAttributeNS(android, "layout_height"))
            assertEquals("1", item.getAttributeNS(android, "minLines"))
            assertEquals("1", item.getAttributeNS(android, "maxLines"))
            assertEquals("end", item.getAttributeNS(android, "ellipsize"))
        }
        assertEquals("132dp", view("design_main", "status_icon").getAttributeNS(android, "layout_width"))
    }

    @Test fun modeSwitchKeepsAccessibleTouchTargetsDespiteCompactOuterPadding() {
        val verticalPadding = view("design_proxy", "route_modes").getAttributeNS(android, "paddingVertical")
        assertTrue(verticalPadding.endsWith("dp") && verticalPadding.removeSuffix("dp").toFloat() in 0f..2f)
        for (id in listOf("route_mode_rule", "route_mode_global")) {
            assertEquals("48dp", view("design_proxy", id).getAttributeNS(android, "minHeight"))
        }
    }
}
