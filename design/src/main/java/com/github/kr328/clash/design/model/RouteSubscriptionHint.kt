package com.github.kr328.clash.design.model

/** UI classification only: shared by the route browser and picker. */
internal object RouteSubscriptionHint {
    private val traffic = Regex(
        """^(?:剩[余餘]流量|[剩餘余]用流量|remaining (?:traffic|data))\s*[:：]\s*\d+(?:[.,]\d+)?\s*(?:[KMGTPE]i?B|B)$""",
        RegexOption.IGNORE_CASE
    )
    private val reset = Regex(
        """^(?:距离下次重置剩[余餘]|距離下次重置剩[余餘]|下次重置|days until reset)\s*[:：]\s*\d+\s*(?:天|日|days?)$""",
        RegexOption.IGNORE_CASE
    )
    private val expiry = Regex(
        """^(?:套餐到期|订阅到期|訂閱到期|subscription expires|expires on)\s*[:：]\s*\d{4}[-/]\d{1,2}[-/]\d{1,2}$""",
        RegexOption.IGNORE_CASE
    )

    private val patterns = listOf(traffic, reset, expiry)

    fun matches(name: String): Boolean {
        // All three formats require a colon separator; ordinary route names
        // without it cannot match. Avoid three regex matchers and trims per node.
        val label = name.trim()
        return (':' in label || '：' in label) && patterns.any { it.matches(label) }
    }
}
