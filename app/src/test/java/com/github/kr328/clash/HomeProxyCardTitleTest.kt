package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeProxyCardTitle
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeProxyCardTitleTest {
    @Test fun displaysOnlyConfirmedAccountPlanAndNeverProfileName() {
        assertEquals("超巨量月卡-限购(促销)", HomeProxyCardTitle.prefix(" 超巨量月卡-限购(促销) "))
        assertEquals(null, HomeProxyCardTitle.prefix(null))
        assertEquals(null, HomeProxyCardTitle.prefix("user@example.org"))
        assertEquals(null, HomeProxyCardTitle.prefix("https://example.org/sub?token=secret"))
        assertEquals(null, HomeProxyCardTitle.prefix("bad\nname"))
    }

    private fun present(prefix: String?, node: String, width: Int) = HomeProxyCardTitle.present(
        prefix, node, width.toFloat(), measure = { it.length.toFloat() },
    )

    @Test fun inlinePlanAndNodeOnlyWhenBothFit() {
        assertEquals(HomeProxyCardTitle.Presentation("套餐 · 美国洛杉矶1", null),
            present("套餐", "美国洛杉矶1", 40))
        assertEquals(HomeProxyCardTitle.Presentation("美国洛杉矶1", "套餐长名字"),
            present("套餐长名字", "美国洛杉矶1", 12))
        assertEquals(HomeProxyCardTitle.Presentation("美国洛杉矶1", "套餐"),
            present("套餐", "美国洛杉矶1", 0))
        assertEquals(HomeProxyCardTitle.Presentation("美国洛杉矶1", null),
            present(null, "美国洛杉矶1", 10))
        assertEquals(HomeProxyCardTitle.Presentation("美国洛杉矶1", null),
            present("美国洛杉矶1", "美国洛杉矶1", 40))
    }

    @Test fun compactWidthsAndLargeFontsKeepExactNodeAndPlanSeparately() {
        // Conservative representative title widths after page gutters, icon,
        // card insets, independent latency and arrow; the device's actual Paint
        // measurement drives presentation at runtime.
        val plan = "超巨量月卡-限购(促销)"
        val names = listOf("美国洛杉矶超级长线路31", "美国洛杉矶超级长线路32")
        for (screenDp in listOf(320, 360, 393, 412)) {
            for (fontScale in listOf(1f, 1.3f, 1.5f)) {
                val width = (screenDp - 170f) / (14f * fontScale)
                for (node in names) {
                    val title = HomeProxyCardTitle.present(plan, node, width, measure = { it.length.toFloat() })
                    assertEquals(node, title.primary)
                    assertEquals(plan, title.secondary)
                    assertEquals(node, HomeProxyCardTitle.present(null, node, width) { it.length.toFloat() }.primary)
                }
            }
        }
    }
}
