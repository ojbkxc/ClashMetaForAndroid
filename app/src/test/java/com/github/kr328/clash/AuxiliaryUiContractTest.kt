package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

class AuxiliaryUiContractTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val android = "http://schemas.android.com/apk/res/android"

    private fun elements(name: String): List<Element> {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/$name.xml"))
        val nodes = doc.getElementsByTagName("*")
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }

    @Test fun fileActionsRemainIndividuallyAccessibleAndScrollable() {
        val views = elements("dialog_files_menu")
        assertTrue(views.any { it.tagName == "ScrollView" })
        val actions = views.filter { it.getAttributeNS(android, "onClick").contains("master.request") }
        assertEquals(4, actions.size)
        for (action in actions) {
            assertEquals("52dp", action.getAttributeNS(android, "minHeight"))
            assertEquals("wrap_content", action.getAttributeNS(android, "layout_height"))
            assertEquals("true", action.getAttributeNS(android, "focusable"))
        }
        val deletion = actions.single { it.getAttributeNS(android, "onClick").contains("requestDelete") }
        assertEquals("?attr/colorStatusError", deletion.getAttributeNS(android, "textColor"))
        assertTrue(views.any { it.tagName == "View" && it.getAttributeNS(android, "layout_height") == "1dp" })
    }

    @Test fun appSearchKeepsAnExplicitEmptyStateWithoutRemovingList() {
        val views = elements("dialog_search")
        fun byId(id: String) = views.single { it.getAttributeNS(android, "id") == "@+id/$id" }
        assertEquals("@string/ui_app_search_hint", byId("keyword_view").getAttributeNS(android, "hint"))
        assertEquals("@string/ui_app_search_hint", byId("empty_message").getAttributeNS(android, "text"))
        assertEquals(byId("empty_message").parentNode, byId("main_list").parentNode)
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/AccessControlDesign.kt").readText()
        assertTrue(source.contains("binding.emptyMessage.visibility = if (apps.isEmpty()) View.VISIBLE else View.GONE"))
        assertTrue(source.contains("trim().orEmpty() != keyword) continue"))
    }
}
