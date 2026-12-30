package com.github.kr328.clash.design.model

/** Search and icon metadata only, mirrors the finite native purpose domains (no rule generation).
 * Keep in sync with native/config/purpose_routes.go; tested by tooling. */
internal object LocalPurposeDomains {


    fun patterns(kind: LocalPurposeKind): List<String> = com.github.kr328.clash.service.model.PurposeDomainCatalog.patterns(kind.wireName)

    fun matches(kind: LocalPurposeKind, needle: String, normalizedHost: String?): Boolean {
        return patterns(kind).any { pattern ->
            val host = pattern.removePrefix("*.")
            host.contains(needle, ignoreCase = true) ||
                normalizedHost?.let { it == host || (pattern.startsWith("*.") && it.endsWith(".$host")) } == true
        }
    }
}
