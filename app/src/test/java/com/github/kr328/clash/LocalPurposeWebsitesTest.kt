package com.github.kr328.clash

import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.LocalPurposeBrowse
import com.github.kr328.clash.design.model.LocalPurposeFilter
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeTargets
import com.github.kr328.clash.design.model.LocalPurposeWebsites
import com.github.kr328.clash.design.model.PurposeIconCatalog
import org.junit.Assert.*
import org.junit.Test

class LocalPurposeWebsitesTest {
    private val empty = LocalPurposeRoutes("p", "r", "g", emptyMap(), listOf("Node A", "Node B"),
        LocalPurposeStatus.FollowSubscription)
    private val hk = "website:www.hsbc.com.hk"
    private val assigned = empty.copy(status = LocalPurposeStatus.Applied,
        customRoutes = mapOf(hk to "Node B", "website:example.org" to "Node A"))

    private fun sites(snapshot: LocalPurposeRoutes = empty, filter: LocalPurposeFilter = LocalPurposeFilter.All,
                      query: String = "", recovery: Boolean = false) =
        LocalPurposeWebsites.visible(snapshot, filter, query, recovery) { it.host }

    @Test fun groupedByMainlandHongKongAndOverseasWithoutInstallingRules() {
        val all = sites()
        val banks = sites(filter = LocalPurposeFilter.Banks)
        val websites = sites(filter = LocalPurposeFilter.Websites)
        assertEquals(listOf(LocalPurposeSection.Domestic, LocalPurposeSection.HongKong,
            LocalPurposeSection.Overseas), all.map { it.section }.distinct())
        assertEquals(all.size, all.map { it.id }.distinct().size)
        assertEquals(all.toSet(), (banks + websites).toSet())
        assertTrue(banks.intersect(websites.toSet()).isEmpty())
        for (region in LocalPurposeSection.values()) {
            assertTrue(banks.any { it.section == region })
            assertTrue(websites.any { it.section == region })
            assertTrue(sites(filter = LocalPurposeFilter.Common).any { it.section == region })
        }
        assertTrue(sites(filter = LocalPurposeFilter.Configured).isEmpty())
        assertTrue(sites(filter = LocalPurposeFilter.AI).isEmpty())
        assertTrue(empty.customRoutes.isEmpty())
        assertFalse(empty.canResetAll)
        for (site in all) {
            assertEquals(site.host, CustomWebsiteRoute.host(site.id))
            assertSame(site.artwork, PurposeIconCatalog.resolve(null, site.id))
            assertTrue(empty.canChange(site.id, "Node A"))
            assertFalse(empty.canChange(site.id, "unlisted"))
        }
    }

    @Test fun searchFindsAliasesAndTheExactHostAcrossCategories() {
        assertTrue(sites(query = "工行").any { it.host == "www.icbc.com.cn" })
        assertTrue(sites(query = "滙豐香港").any { it.id == hk })
        assertTrue(sites(query = "中銀香港").any { it.host == "www.bochk.com" })
        assertTrue(sites(query = "ChAsE").any { it.host == "www.chase.com" })
        assertEquals(hk, sites(filter = LocalPurposeFilter.Media,
            query = "https://WWW.HSBC.COM.HK/page?q=ignored").single().id)
        assertTrue(sites(query = "www.hsbc.com.hk.example.org").isEmpty())
        assertTrue(sites(query = "node B", snapshot = assigned).any { it.id == hk })
        val generic = PurposeIconCatalog.resolve(null, "website:example.org")
        for (id in listOf("website:www.hsbc.com.hk.example.org", "website:login.www.hsbc.com.hk",
            "website:fakehsbc.com.hk", "website:WWW.HSBC.COM.HK", "website:www.hsbc.com.hk/")) {
            assertNull(LocalPurposeWebsites.find(id))
            assertSame(generic, PurposeIconCatalog.resolve(null, id))
        }
        assertNotSame(PurposeIconCatalog.resolve(null, hk),
            PurposeIconCatalog.resolve(null, "website:www.hsbc.com"))
    }

    @Test fun savedPresetHasOnlyOneRowAndRecoveryExposesOnlySavedHosts() {
        for (restore in listOf(false, true)) {
            val filter = if (restore) LocalPurposeFilter.All else LocalPurposeFilter.Configured
            assertEquals(listOf(hk), sites(assigned, filter, recovery = restore).map { it.id })
            assertEquals(listOf("website:example.org"),
                LocalPurposeBrowse.visibleCustom(assigned, filter, "", restore))
        }
        assertTrue(sites(assigned, query = "chase", recovery = true).isEmpty())
        assertTrue(sites(assigned.copy(revision = "")).isEmpty())
        val saved = empty.copy(customRoutes = mapOf(hk to "Node A"), revision = "r2")
        assertTrue(saved.acknowledges(empty, hk, "Node A"))
        assertTrue(empty.copy(revision = "r3").acknowledges(saved, hk, ""))
        assertTrue(LocalPurposeTargets(saved, true).choices(hk) == listOf(""))
    }

    @Test fun existingLimitAppliesOnlyToSavedWebsites() {
        val full = assigned.copy(customRoutes = assigned.customRoutes +
            (1..30).associate { "website:s$it.example.org" to "Node A" })
        val targets = LocalPurposeTargets(full, false)
        assertTrue(targets.canChoose(hk))
        assertTrue(full.canChange(hk, ""))
        assertTrue(full.canChange(hk, "Node A"))
        val newSite = sites(full).first { it.id !in full.customRoutes }
        assertFalse(targets.canChoose(newSite.id))
        assertFalse(full.canChange(newSite.id, "Node A"))
        assertEquals(32, full.customRoutes.size)
    }
}
