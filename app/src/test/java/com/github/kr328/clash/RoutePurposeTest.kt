package com.github.kr328.clash

import com.github.kr328.clash.design.model.RoutePurpose
import org.junit.Assert.assertEquals
import org.junit.Test

class RoutePurposeTest {
    @Test fun onlyConfirmedManualGroupsCanHavePurposes() {
        for (name in listOf("Google", "AI 服务", "流媒体")) assertEquals(RoutePurpose.Other, RoutePurpose.of(name, false))
    }

    @Test fun handlesCaseEmojiWhitespaceAndKnownLocalizedNames() {
        assertEquals(RoutePurpose.Google, RoutePurpose.of(" 🔍 Ｇｏｏｇｌｅ Services ", true))
        assertEquals(RoutePurpose.AI, RoutePurpose.of("🤖 AI-服务", true))
        assertEquals(RoutePurpose.Streaming, RoutePurpose.of("🎬 流媒體", true))
        assertEquals(RoutePurpose.AI, RoutePurpose.of("OPENAI", true))
    }

    @Test fun optionalSocialAndDomesticCategoriesAreExactAndManual() {
        assertEquals(RoutePurpose.Social, RoutePurpose.of("📱 Telegram", true))
        assertEquals(RoutePurpose.Domestic, RoutePurpose.of("国内服务", true))
        assertEquals(RoutePurpose.Other, RoutePurpose.of("国内服务", false))
        assertEquals(RoutePurpose.Other, RoutePurpose.of("DIRECT", true))
        assertEquals(RoutePurpose.Other, RoutePurpose.of("Telegram AI", true))
    }

    @Test fun ambiguousAndUnknownNamesNeverBorrowACategory() {
        for (name in listOf("Google / Netflix", "Google AI", "NotGoogle", "USA-ChatGPT-01", "All services", "", "🇯🇵 Japan"))
            assertEquals(RoutePurpose.Other, RoutePurpose.of(name, true))
    }
}
