package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteNodePresentation
import org.junit.Assert.*
import org.junit.Test

class RouteNodePresentationTest {
    private val usage = "剩余流量：346.87 GB"
    private val reset = "距离下次重置剩余：4天"
    private val expiry = "套餐到期：2029-11-03"
    private val japan = "日本2"
    private val us = "美国洛杉矶"
    private val all = listOf(usage, japan, reset, expiry, us)
    private fun arrange(show: Boolean = false, search: Boolean = false, selected: String? = null,
        items: List<String> = all) = RouteNodePresentation.arrange(items, show, search,
        { RouteNodePresentation.isSubscriptionHint(it, false) }, { it == selected })

    @Test fun preciseValueLabelsOnly() {
        for (name in listOf(usage, reset, expiry, "剩餘流量：4.77 GB", "Remaining traffic: 2 GiB")) {
            assertTrue(name, RouteNodePresentation.isSubscriptionHint(name, false))
            assertFalse(name, RouteNodePresentation.isSubscriptionHint(name, true))
        }
        for (name in listOf(japan, us, "套餐到期-日本", "日本 剩余流量：3 GB", "剩余流量：3 GB 日本", "套餐到期：未知"))
            assertFalse(name, RouteNodePresentation.isSubscriptionHint(name, false))
    }

    @Test fun foldedHintsDoNotRemoveOrReorderOrdinaryNodes() {
        val folded = arrange()
        assertEquals(listOf(japan, us), folded.visible)
        assertEquals(3, folded.hintCount)
        assertTrue(folded.collapsible)
        val expanded = arrange(show = true)
        assertEquals(listOf(japan, us, usage, reset, expiry), expanded.visible)
        assertEquals(all.toSet(), expanded.visible.toSet())
    }

    @Test fun selectedHintSearchAndHintsOnlyGroupStayReachable() {
        assertEquals(listOf(usage, japan, us), arrange(selected = usage).visible)
        assertEquals(all, arrange(search = true).visible)
        val hintsOnly = arrange(items = listOf(usage, expiry))
        assertFalse(hintsOnly.collapsible)
        assertEquals(listOf(usage, expiry), hintsOnly.visible)
    }
}
