package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeAccountHeader as Header
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

class HomeAccountHeaderTest {
    @Test fun accountAndIconAreMutuallyExclusive() {
        assertEquals(Header.Icon, Header.resolve(false, false))
        assertEquals(Header.Account, Header.resolve(true, false))
        assertEquals(Header.Hidden, Header.resolve(false, true))
        assertEquals(Header.Hidden, Header.resolve(true, true))
    }

    @Test fun loginIconIsUnbackedAccessibleAndUsesTheExistingAction() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val xml = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/design_main.xml"))
        val android = "http://schemas.android.com/apk/res/android"
        val app = "http://schemas.android.com/apk/res-auto"
        val nodes = xml.getElementsByTagName("*")
        fun node(id: String): Element = (0 until nodes.length).map { nodes.item(it) as Element }
            .single { it.getAttributeNS(android, "id") == "@+id/$id" }
        val icon = node("account_login_icon")
        val account = node("account_label")
        assertEquals("48dp", icon.getAttributeNS(android, "layout_width"))
        assertEquals("48dp", icon.getAttributeNS(android, "layout_height"))
        assertEquals("12dp", icon.getAttributeNS(android, "padding"))
        assertEquals("@drawable/ic_brand_mark", icon.getAttributeNS(android, "src"))
        assertEquals("@null", icon.getAttributeNS(android, "tint"))
        assertEquals("@null", icon.getAttributeNS(app, "tint"))
        assertEquals("?attr/selectableItemBackgroundBorderless", icon.getAttributeNS(android, "background"))
        assertEquals("@string/home_header_sign_in", icon.getAttributeNS(android, "contentDescription"))
        assertFalse(icon.hasAttributeNS(android, "text"))
        assertEquals("true", icon.getAttributeNS(android, "clickable"))
        assertEquals("true", icon.getAttributeNS(android, "focusable"))
        assertEquals(account.getAttributeNS(android, "onClick"), icon.getAttributeNS(android, "onClick"))
        assertTrue(icon.getAttributeNS(android, "onClick").contains("OpenV2BoardLogin"))
        assertEquals("gone", account.getAttributeNS(android, "visibility"))
        assertFalse(account.hasAttributeNS(android, "text"))
        // A signed-in account keeps the previous button/pill presentation.
        assertEquals("?attr/colorSubtlePill", account.getAttributeNS(app, "backgroundTint"))
        assertEquals("@drawable/ic_brand_mark", account.getAttributeNS(app, "icon"))
        assertEquals("48dp", account.getAttributeNS(android, "minHeight"))
        assertEquals("@null", account.getAttributeNS(app, "iconTint"))
    }
}
