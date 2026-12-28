package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeProxyCardTitle
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeProxyCardTitleTest {
    @Test fun displayConfirmedPlanOrImportedProfileWithoutInventingAPlan() {
        assertEquals("超巨量月卡", HomeProxyCardTitle.prefix(" 超巨量月卡 ", "jc.example.org"))
        assertEquals("jc.example.org", HomeProxyCardTitle.prefix(null, "jc.example.org"))
        assertEquals(null, HomeProxyCardTitle.prefix(null, "user@example.org"))
        assertEquals(null, HomeProxyCardTitle.prefix(null, "https://example.org/sub?token=secret"))
        assertEquals(null, HomeProxyCardTitle.prefix(null, "bad\nname"))
        assertEquals(null, HomeProxyCardTitle.prefix(null, null))
    }

    private fun fit(prefix: String?, node: String, width: Int) = HomeProxyCardTitle.fit(
        prefix, node, width.toFloat(), measure = { it.length.toFloat() },
        truncate = { value, available ->
            val count = available.toInt()
            when {
                count <= 0 -> ""
                count == 1 -> "…"
                count >= value.length -> value
                else -> value.take(count - 1) + "…"
            }
        },
    )

    @Test fun singleLineKeepsNodeAndFreshLatency() {
        assertEquals("套餐 · 美国洛杉矶1", fit("套餐", "美国洛杉矶1", 40))
        assertEquals("套餐… · 美国洛杉矶1", fit("套餐长名字", "美国洛杉矶1", 12))
        assertEquals("美国洛杉矶1 · 250 ms", fit("套餐长名字", "美国洛杉矶1 · 250 ms", 16))
        assertEquals("美国洛杉矶1", fit(null, "美国洛杉矶1", 30))
        assertEquals("美国洛杉矶1", fit("套餐", "美国洛杉矶1", 0))
        assertEquals("美国洛杉矶1", fit("美国洛杉矶1", "美国洛杉矶1", 40))
    }
}
