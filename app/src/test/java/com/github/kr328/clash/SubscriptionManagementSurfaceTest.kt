package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

class SubscriptionManagementSurfaceTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile }
    private val ns = "http://schemas.android.com/apk/res/android"

    @Test fun newMenuActionsRemainRealAndConditionedOnAvailableProfile() {
        val file=repo.resolve("design/src/main/res/layout/dialog_profiles_menu.xml")
        val doc=DocumentBuilderFactory.newInstance().apply {isNamespaceAware=true}.newDocumentBuilder().parse(file)
        val nodes=doc.getElementsByTagName("TextView")
        val rows=(0 until nodes.length).map { nodes.item(it) as Element }
        val share=rows.single {it.getAttributeNS(ns,"text")=="@string/subscription_share_title"}
        assertTrue(share.getAttributeNS(ns,"visibility").contains("profile.type == Type.Url"))
        assertTrue(share.getAttributeNS(ns,"visibility").contains("!profile.pending"))
        assertTrue(share.getAttributeNS(ns,"onClick").contains("requestShare"))
        for (label in listOf("subscription_details","subscription_config_export","subscription_config_view"))
            assertEquals("48dp", rows.single {it.getAttributeNS(ns,"text")=="@string/"+label}.getAttributeNS(ns,"minHeight"))
    }

    @Test fun homeAndProfileImportSheetBothReachRealPickerAndDraftValidation() {
        val import=repo.resolve("app/src/main/java/com/github/kr328/clash/CustomSubscriptionDialog.kt").readText()
        assertTrue(import.contains("chooseDocument(ProfilesActivity.IMPORT_FILE"))
        assertTrue(import.contains("chooseDocument(ProfilesActivity.IMPORT_PHOTO_QR"))
        val screen=repo.resolve("app/src/main/java/com/github/kr328/clash/ProfilesActivity.kt").readText()
        assertTrue(screen.contains("ActivityResultContracts.OpenDocument()"))
        assertTrue(screen.contains("SubscriptionDocumentImport.importFile"))
        assertTrue(screen.contains("SubscriptionDocumentImport.scanPhoto"))
        assertTrue(screen.contains("SubscriptionQrReader.Result.Subscription -> showImport"))
        val shared = screen.substringAfter("is SubscriptionQrReader.Result.Node ->")
            .substringBefore("SubscriptionQrReader.Result.NodeUnsupported")
        assertTrue(shared.indexOf("NodeShareImport.supports") < shared.indexOf("confirmNodeImport"))
        assertTrue(shared.indexOf("confirmNodeImport") < shared.indexOf("SubscriptionDocumentImport.importNode"))
        assertFalse(shared.contains("setActive("))
        val confirmation = screen.substringAfter("private suspend fun confirmNodeImport")
            .substringBefore("private suspend fun readDownloadedConfig")
        assertTrue(confirmation.contains("override fun onStop"))
        assertFalse(confirmation.contains(".source"))
        val transaction=repo.resolve("app/src/main/java/com/github/kr328/clash/SubscriptionDocumentImport.kt").readText()
        assertTrue(transaction.indexOf("manager.create(Profile.Type.File") < transaction.indexOf("manager.commit(uuid)"))
        assertTrue(transaction.indexOf("manager.commit(uuid)") < transaction.indexOf("manager.queryByUUID(uuid)"))
        assertTrue(transaction.contains("manager.release(uuid)"))
        assertTrue(transaction.contains("it.source.isBlank()"))
        assertTrue(transaction.contains("NodeShareImport.bytes"))
        assertTrue(transaction.contains("LocalDraftImportTransaction.run"))
        assertFalse(transaction.contains("manager.setActive"))
        assertFalse(transaction.contains("Log."))
        assertTrue(transaction.contains("count > MAX_BYTES"))
        assertFalse(transaction.contains("manager.delete("))
    }
}
