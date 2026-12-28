package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeBrowse
import com.github.kr328.clash.design.model.LocalPurposeFilter
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRouteState
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import org.junit.Assert.*
import org.junit.Test

class LocalPurposeBrowseTest {
    private val catalog = LocalPurposeKind.values().toSet()
    private val categories = LocalPurposeFilter.values().filter { it !in setOf(
        LocalPurposeFilter.All, LocalPurposeFilter.Common, LocalPurposeFilter.Configured) }
    private val snapshot = LocalPurposeRoutes("id", "revision", "generation",
        mapOf(LocalPurposeKind.Zhipu to "Tokyo", LocalPurposeKind.GitHub to "Singapore"),
        listOf("Tokyo", "Singapore"), LocalPurposeStatus.Applied)

    private fun visible(filter: LocalPurposeFilter, query: String = "", recovery: Boolean = false) =
        LocalPurposeBrowse.visible(snapshot, filter, query, recovery) { it.wireName }

    @Test fun sevenCategoriesCoverEachOfThe86ExistingServicesExactlyOnce() {
        val all = categories.flatMap { category -> catalog.filter { category.includes(it, false) } }
        assertEquals(86, all.size)
        assertEquals(catalog, all.toSet())
        assertTrue(categories.all { category -> catalog.any { category.includes(it, false) } })
        assertEquals(catalog, visible(LocalPurposeFilter.All).toSet())
    }

    @Test fun scopeAndCategorySelectionAreSeparateAndGlobalSearchClearsHighlights() {
        assertEquals(listOf(LocalPurposeFilter.Common, LocalPurposeFilter.Configured, LocalPurposeFilter.All),
            LocalPurposeFilter.values().filter { it.isScope })
        assertEquals(7, LocalPurposeFilter.values().count { !it.isScope })
        for (scope in LocalPurposeFilter.values().filter { it.isScope })
            assertEquals(setOf(scope), scope.selectedChips(""))
        for (category in categories) {
            assertEquals(setOf(LocalPurposeFilter.All, category), category.selectedChips("  "))
            assertTrue(category.selectedChips("GitHub").isEmpty())
        }
    }

    @Test fun commonAndConfiguredAreDisplayFiltersAndSearchSpansAllCategories() {
        val common = visible(LocalPurposeFilter.Common)
        assertTrue(LocalPurposeKind.Google in common)
        assertTrue(LocalPurposeKind.Zhipu !in common)
        assertEquals(snapshot.routes.keys, visible(LocalPurposeFilter.Configured).toSet())
        assertEquals(listOf(LocalPurposeKind.AI), visible(LocalPurposeFilter.Gaming, "ChatGPT"))
        assertEquals(listOf(LocalPurposeKind.Zhipu), visible(LocalPurposeFilter.Common, "zhipu"))
        assertTrue(visible(LocalPurposeFilter.All, "no-such-product").isEmpty())
        assertEquals(setOf(LocalPurposeKind.GitHub, LocalPurposeKind.Zhipu), snapshot.routes.keys)
    }

    @Test fun recoveryNeverLetsSearchExposeUnsavedPurposeAndPrioritizesSavedRows() {
        assertEquals(snapshot.routes.keys, visible(LocalPurposeFilter.Common, recovery = true).toSet())
        assertTrue(visible(LocalPurposeFilter.All, "ChatGPT", recovery = true).isEmpty())
        assertEquals(listOf(LocalPurposeKind.GitHub),
            visible(LocalPurposeFilter.Common, "github", recovery = true))
        val sameSection = visible(LocalPurposeFilter.AI)
        assertEquals(LocalPurposeKind.Zhipu, sameSection.first())
    }

    @Test fun perRowStateNeverConfusesSavedWithLoadedOrLoadedWithTrafficMatch() {
        val item = LocalPurposeKind.Zhipu
        assertEquals(LocalPurposeRouteState.Loaded, LocalPurposeBrowse.state(snapshot, item))
        assertEquals(LocalPurposeRouteState.Reselect, LocalPurposeBrowse.state(
            snapshot.copy(selectableGroups = emptyList()), item))
        val statuses = mapOf(
            LocalPurposeStatus.Pending to LocalPurposeRouteState.Pending,
            LocalPurposeStatus.Inactive to LocalPurposeRouteState.Inactive,
            LocalPurposeStatus.Invalid to LocalPurposeRouteState.Reselect,
            LocalPurposeStatus.Conflict to LocalPurposeRouteState.Unverified,
            LocalPurposeStatus.Failed to LocalPurposeRouteState.Unverified,
            LocalPurposeStatus.Unavailable to LocalPurposeRouteState.Unverified,
            LocalPurposeStatus.FollowSubscription to LocalPurposeRouteState.Unverified)
        for ((status, expected) in statuses) {
            val state = snapshot.copy(status = status)
            assertEquals(expected, LocalPurposeBrowse.state(state, item))
            assertEquals(LocalPurposeRouteState.Follow, LocalPurposeBrowse.state(state, LocalPurposeKind.AI))
        }
    }
}
