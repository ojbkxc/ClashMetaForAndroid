package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.ProfileAllowancePresentation
import com.github.kr328.clash.design.model.ProfileExpiryPresentation
import com.github.kr328.clash.design.model.ProfilePageState
import com.github.kr328.clash.design.model.ProfileManagementLayout
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import java.util.Locale
import javax.xml.parsers.DocumentBuilderFactory

class ProfileCardPresentationTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile }
    private val android = "http://schemas.android.com/apk/res/android"
    private val app = "http://schemas.android.com/apk/res-auto"

    @Test fun allowanceMatchesHomeCountersAndProgress() {
        val used = (162.88 * (1L shl 30)).toLong()
        val total = 500L shl 30
        val card = requireNotNull(ProfileAllowancePresentation.from(used / 2, used - used / 2, total))
        assertEquals(used, card.used)
        assertEquals(325, card.progress)
        assertEquals(32, card.percent)
        assertFalse(card.underOnePercent)
        assertEquals(ProfileAllowancePresentation.Tone.Normal, card.tone)
        assertEquals("162.88 GiB", HomeAllowanceFormat.bytes(card.used, Locale.US))
        assertEquals("500 GiB", HomeAllowanceFormat.bytes(card.total, Locale.US))
        assertEquals(SubscriptionPolicy.usedBytes(used / 2, used - used / 2), card.used)
        assertEquals(SubscriptionPolicy.progress(card.used, card.total), card.progress)
    }

    @Test fun absentAndOverflowedAllowancesNeverProduceMisleadingProgress() {
        assertNull(ProfileAllowancePresentation.from(20, 10, 0))
        assertNull(ProfileAllowancePresentation.from(20, 10, 1))
        assertNull(ProfileAllowancePresentation.from(20, 10, -1))
        val empty = requireNotNull(ProfileAllowancePresentation.from(-1, -1, 1000))
        assertEquals(0L, empty.used)
        assertEquals(0, empty.progress)
        assertFalse(empty.underOnePercent)
        val tiny = requireNotNull(ProfileAllowancePresentation.from(1, 0, 1000))
        assertTrue(tiny.underOnePercent)
        val full = requireNotNull(ProfileAllowancePresentation.from(Long.MAX_VALUE, 1, 1000))
        assertEquals(Long.MAX_VALUE, full.used)
        assertEquals(1000, full.progress)
        assertEquals(100, full.percent)
        assertEquals(ProfileAllowancePresentation.Tone.Critical, full.tone)
    }

    @Test fun warningColorsUseTheHomepageThresholds() {
        fun tone(used: Long) = requireNotNull(ProfileAllowancePresentation.from(used, 0, 1000)).tone
        assertEquals(ProfileAllowancePresentation.Tone.Normal, tone(599))
        assertEquals(ProfileAllowancePresentation.Tone.Warning, tone(600))
        assertEquals(ProfileAllowancePresentation.Tone.Warning, tone(849))
        assertEquals(ProfileAllowancePresentation.Tone.Critical, tone(850))
    }

    @Test fun expiryUsesRealDateAndKeepsSoonDistinctFromExpired() {
        val now = 1_800_000_000_000L
        val warning = ProfileExpiryPresentation.WARNING_MS
        assertEquals(ProfileExpiryPresentation.Unknown, ProfileExpiryPresentation.from(0, now))
        assertEquals(ProfileExpiryPresentation.Normal, ProfileExpiryPresentation.from(now + warning + 1L, now))
        assertEquals(ProfileExpiryPresentation.Soon, ProfileExpiryPresentation.from(now + warning, now))
        assertEquals(ProfileExpiryPresentation.Soon, ProfileExpiryPresentation.from(now + 1L, now))
        assertEquals(ProfileExpiryPresentation.Expired, ProfileExpiryPresentation.from(now, now))
        assertEquals(ProfileExpiryPresentation.Expired, ProfileExpiryPresentation.from(now - 1L, now))
        assertEquals(ProfileExpiryPresentation.Normal, ProfileExpiryPresentation.from(Long.MAX_VALUE, now))
    }

    @Test fun updateFeedbackIsPendingUntilReceiptAndIgnoresUnrelatedResult() {
        val state = ProfilePageState()
        val a = UUID.randomUUID()
        val b = UUID.randomUUID()
        state.dispatchingAll = true
        assertTrue(state.allUpdating)
        assertTrue(state.request(a, 1_000L))
        assertFalse(state.request(a, 2_000L))
        assertTrue(state.request(b, 2_000L))
        state.dispatchingAll = false
        assertTrue(state.allUpdating)
        assertFalse(state.settle(UUID.randomUUID()))
        assertTrue(state.settle(a))
        assertFalse(state.isRequested(a))
        assertTrue(state.isRequested(b))
        assertTrue(state.settle(b))
        assertFalse(state.allUpdating)
    }

    @Test fun lostObserverAndMissingRowsReleaseVisualFeedbackWithoutOutcome() {
        val state = ProfilePageState()
        val a = UUID.randomUUID()
        val b = UUID.randomUUID()
        state.request(a, 1_000L)
        state.request(b, 1_100L)
        assertEquals(setOf(a), state.expire(181_000L))
        assertTrue(state.isRequested(b))
        assertEquals(setOf(b), state.retainExisting(setOf(a)))
        assertFalse(state.allUpdating)
        state.dispatchingAll = true
        state.request(a, 190_000L)
        assertEquals(setOf(a), state.clear())
        assertFalse(state.allUpdating)
    }

    private fun elements(layout: String): List<Element> {
        val xml = repo.resolve("design/src/main/res/layout/$layout")
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(xml)
        val nodes = doc.getElementsByTagName("*")
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }

    @Test fun subscriptionCardUsesFullWidthVisibleTrackAndResponsiveDateLine() {
        val nodes = elements("adapter_profile.xml")
        fun byId(name: String) = nodes.single { it.getAttributeNS(android, "id") == "@+id/$name" }
        val bar = byId("profile_allowance_progress")
        assertEquals("match_parent", bar.getAttributeNS(android, "layout_width"))
        assertEquals("?attr/colorStatusSuccess", bar.getAttributeNS(app, "indicatorColor"))
        assertEquals("?attr/colorControlDisabled", bar.getAttributeNS(app, "trackColor"))
        assertEquals("4dp", bar.getAttributeNS(app, "trackThickness"))
        val card = byId("root_view")
        assertEquals("16dp", card.getAttributeNS(android, "layout_marginHorizontal"))
        assertEquals("5dp", card.getAttributeNS(android, "layout_marginVertical"))
        val allowance = byId("profile_allowance")
        val menu = byId("menu_view")
        assertEquals("match_parent", allowance.getAttributeNS(android, "layout_width"))
        assertEquals("48dp", menu.getAttributeNS(android, "layout_width"))
        assertEquals("48dp", menu.getAttributeNS(android, "layout_height"))
        // The check lives after the title and reserves a stable space even
        // when not selected, while the overflow menu remains 48dp.
        val check = byId("profile_selected_check")
        assertTrue(check.getAttributeNS(android, "visibility").contains("View.INVISIBLE"))
        assertSame(check.parentNode, menu.parentNode)
        val title = nodes.single { it.getAttributeNS(android, "text") == "@{profile.name}" }
        assertTrue(nodes.indexOf(title) < nodes.indexOf(check))
        assertTrue(nodes.indexOf(check) < nodes.indexOf(menu))
        assertTrue(card.getAttributeNS(android, "selected").contains("profile.active"))
        // The menu sits in the heading, no longer reserving a full-height column.
        assertSame(allowance.parentNode, menu.parentNode.parentNode)
        val info = byId("profile_allowance_info")
        val percent = byId("profile_allowance_percent")
        assertEquals("1", info.getAttributeNS(android, "layout_weight"))
        assertSame(info.parentNode, percent.parentNode)
        assertEquals("end", percent.getAttributeNS(android, "gravity"))
        val dates = byId("elapsed_view")
        assertTrue(dates.getAttributeNS(android, "text").contains("profileCardDates(profile.expire, profile.updatedAt, currentTime.value, context, updateRequested)"))
        assertFalse(dates.hasAttributeNS(android, "maxLines"))
        val adapter = repo.resolve("design/src/main/java/com/github/kr328/clash/design/adapter/ProfileAdapter.kt").readText()
        assertTrue(adapter.contains("bindAllowance(binding, current)"))
        assertTrue(adapter.contains("if (allowance == null) View.GONE else View.VISIBLE"))
        assertTrue(adapter.contains("profileAllowanceProgress.progress = 0"))
    }

    @Test fun compactAddPreservesToolbarTitleAndTouchTarget() {
        for (width in listOf(320f, 360f, 393f, 412f)) {
            val innerWidth = width - 8f // trailing toolbar gutter
            assertEquals(width < 340f, ProfileManagementLayout.useCompactAdd(innerWidth, 1f))
            assertTrue(ProfileManagementLayout.useCompactAdd(innerWidth, 1.3f))
            assertTrue(ProfileManagementLayout.useCompactAdd(innerWidth, 1.5f))
        }
        assertFalse(ProfileManagementLayout.useCompactAdd(584f, 1.5f))
        assertTrue(ProfileManagementLayout.useCompactAdd(Float.NaN, 1f))
        val nodes = elements("design_profiles.xml")
        val compact = nodes.single { it.getAttributeNS(android, "id") == "@+id/add_compact_view" }
        val full = nodes.single { it.getAttributeNS(android, "id") == "@+id/add_view" }
        assertEquals("48dp", compact.getAttributeNS(android, "layout_width"))
        assertEquals("48dp", compact.getAttributeNS(android, "layout_height"))
        assertEquals(full.getAttributeNS(android, "onClick"), compact.getAttributeNS(android, "onClick"))
        assertEquals(full.getAttributeNS(android, "contentDescription"), compact.getAttributeNS(android, "contentDescription"))
    }

    @Test fun duplicateLabelDescribesAnActualLocalCloneAndDeleteIsSeparate() {
        val items = elements("dialog_profiles_menu.xml")
        val copy = items.single { it.getAttributeNS(android, "text") == "@string/profile_ui_duplicate_as_local" }
        val remove = items.single { it.getAttributeNS(android, "text") == "@string/delete" }
        assertTrue(copy.getAttributeNS(android, "onClick").contains("requestDuplicate"))
        assertTrue(copy.getAttributeNS(android, "visibility").contains("profile.imported"))
        val divider = items.single { it.tagName == "View" }
        assertEquals("1dp", divider.getAttributeNS(android, "layout_height"))
        assertTrue(items.indexOf(copy) < items.indexOf(divider))
        assertTrue(items.indexOf(divider) < items.indexOf(remove))
        assertEquals("?attr/colorStatusError", remove.getAttributeNS(android, "textColor"))
        assertTrue(remove.getAttributeNS(android, "onClick").contains("requestDelete"))
        val manager = repo.resolve("service/src/main/java/com/github/kr328/clash/service/ProfileManager.kt").readText()
            .substringAfter("override suspend fun clone(uuid: UUID)")
            .substringBefore("override suspend fun patch(")
        assertTrue(manager.contains("type = Profile.Type.File"))
        assertTrue(manager.contains("cloneImportedFiles(uuid, newUUID)"))
        val zh = repo.resolve("design/src/main/res/values-zh/profile_card_details.xml").readText()
        assertTrue(zh.contains("复制为本地配置"))
    }
}
