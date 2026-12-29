package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeProxyCardTitle
import com.github.kr328.clash.design.model.LayoutGeometry
import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.model.RouteGrid
import org.junit.Assert.*
import org.junit.Test

/** Calls production geometry and presentation helpers. All dimensions are
 * synthetic dp/measurement fixtures, not Android Canvas or IME measurements. */
class ResponsiveUiMatrixTest {
    private val portraitWidths = listOf(320, 360, 393, 412)
    private val fonts = listOf(1f, 1.3f, 1.5f)

    @Test fun portraitAndLandscapeKeepGridPreferenceAndReserveListViewport() {
        for (shortEdge in portraitWidths) for (scale in fonts) {
            val longEdge = shortEdge * 2
            for ((width, height) in listOf(shortEdge to longEdge, longEdge to shortEdge)) {
                val window = "$width x $height dp / $scale"
                val gutters = LayoutGeometry.readableGutters(width, 600, 16, 16)
                val readable = width - gutters.start - gutters.end
                assertTrue(window, readable >= 288 && readable <= 568)
                assertTrue(window, kotlin.math.abs(gutters.start - gutters.end) <= 1)

                // ProxyPageFactory uses a measured pane minus 24dp. Preserve
                // the actual 2/3-column preference, not a fabricated one-column mode.
                val pane = (width - 24).toFloat()
                val chosen = RouteGrid.columns(3, pane, scale)
                assertTrue(window, chosen in 2..3)
                assertEquals(window, 2, RouteGrid.columns(2, pane, scale))
                assertTrue(window, (pane - (chosen - 1) * 8f) / chosen >= 48f)
                assertEquals(window, 3, RouteGrid.preferred(3))

                // The control-area budget leaves at least half the short
                // viewport (capped at the preferred 160dp) for the scrolling list.
                val available = height - 96
                val allowed = LayoutGeometry.proxyControlsLimit(available, 160)
                assertTrue(window, allowed in 0..available)
                assertEquals(window, minOf(available / 2, 160), available - allowed)
            }
        }
    }

    @Test fun representativeCanvasFooterBudgetsUseTheRealStackAndBadgeModels() {
        for (shortEdge in portraitWidths) for (width in listOf(shortEdge, shortEdge * 2))
            for (scale in fonts) for (preference in listOf(2, 3)) {
                val pane = width - 24f
                val columns = RouteGrid.columns(preference, pane, scale)
                val innerWidth = (pane - (columns - 1) * 8f) / columns - 20f
                // Conservative illustrative widths for AnyTLS and a long
                // latency/status string; actual font rendering belongs to Android.
                val protocol = 46f * scale
                val compactBadge = 66f * scale
                val gap = 6f
                val stacked = RouteCardLayout.stackCompactFooter(innerWidth, protocol, compactBadge, gap)
                if (!stacked) assertTrue(innerWidth >= protocol + compactBadge + gap)
                for (latencyWidth in listOf(0f, 32f * scale, 88f * scale, 160f * scale)) {
                    val slot = RouteCardLayout.compactBadgeSlot(innerWidth, latencyWidth, protocol, gap, stacked)
                    val padding = RouteCardLayout.horizontalPadding(slot, 6f)
                    assertTrue(slot in 0f..innerWidth)
                    assertTrue(2f * padding <= slot)
                    if (!stacked) assertTrue(protocol + gap + slot <= innerWidth + .01f)
                }
            }
    }

    @Test fun longConfirmedPlanMovesBelowNodeAndUnknownPlanRemainsAbsent() {
        val node = "fixture 美国洛杉矶 4096"
        val plan = "fixture 超长套餐名称月卡"
        for (shortEdge in portraitWidths) for (scale in fonts) {
            // Independent title budget after arrow, icon, and latency. The
            // injected width models fit decisions only, without claiming glyph sizes.
            val budget = (shortEdge - 32 - 124).toFloat()
            val measure: (String) -> Float = { it.length * 10f * scale }
            val presentation = HomeProxyCardTitle.present(plan, node, budget, measure)
            if (measure(HomeProxyCardTitle.full(plan, node)) > budget) {
                assertEquals(node, presentation.primary)
                assertEquals(plan, presentation.secondary)
            } else {
                assertEquals(HomeProxyCardTitle.full(plan, node), presentation.primary)
                assertNull(presentation.secondary)
            }
            val absent = HomeProxyCardTitle.present(null, node, budget, measure)
            assertEquals(node, absent.primary)
            assertNull(absent.secondary)
            assertTrue(absent.primary.endsWith("4096"))
        }
    }
}
