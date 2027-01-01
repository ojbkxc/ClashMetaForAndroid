package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Source/layout contract only: device rendering is checked independently. */
class HomeFirstSetupLayoutTest {
    @Test fun emptyInventoryOffersLoginThenDirectImportWithoutHidingOtherProfiles() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val xml = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/design_main.xml"))
        val nodes = xml.getElementsByTagName("*")
        val ns = "http://schemas.android.com/apk/res/android"
        fun byId(id: String) = (0 until nodes.length).map { nodes.item(it) as Element }
            .single { it.getAttributeNS(ns, "id") == "@+id/$id" }
        val signIn = byId("status_action_pill")
        val add = byId("status_setup_import")
        val globe = byId("status_icon")
        assertEquals(signIn.parentNode, add.parentNode)
        assertEquals(signIn.parentNode, globe.parentNode)
        val children = (0 until signIn.parentNode.childNodes.length)
            .map { signIn.parentNode.childNodes.item(it) }.filterIsInstance<Element>()
        assertTrue(children.indexOf(globe) < children.indexOf(signIn))
        assertTrue(children.indexOf(signIn) < children.indexOf(add))
        for (button in listOf(signIn, add)) {
            assertEquals("match_parent", button.getAttributeNS(ns, "layout_width"))
            assertEquals("48dp", button.getAttributeNS(ns, "minHeight"))
        }
        assertTrue(add.getAttributeNS(ns, "onClick").contains("onFirstSetupImportClicked"))
        assertTrue(add.getAttributeNS(ns, "visibility").contains("showFirstSetup"))
        assertTrue(byId("card_profile").getAttributeNS(ns, "visibility").contains("homeLoaded && !showFirstSetup"))

        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(design.contains("binding.statusTitle.visibility = if (firstSetup) View.GONE else View.VISIBLE"))
        assertTrue(design.contains("state.isFirstSetup(noSavedProfiles)"))
        assertTrue(design.contains("state.usesPowerControl || firstSetup"))
        assertTrue(design.contains("if (firstSetup) emptyList() else globeRegions"))
        val directImport = design.substringAfter("fun onFirstSetupImportClicked()").substringBefore("private fun onHeroClicked")
        assertTrue(directImport.contains("request(Request.AddSubscription)"))
        assertFalse(directImport.contains("Request.OpenProfiles"))
        val app = repo.resolve("app/src/main/java/com/github/kr328/clash/MainActivity.kt").readText()
        assertTrue(app.contains("val empty = if (selected != null) false else try"))
        assertTrue(app.contains("queryAll().isEmpty()"))
        assertTrue(app.contains("noSavedProfiles = noSavedProfiles"))
    }
}
