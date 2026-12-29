package com.github.kr328.clash

import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.LocalPurposeBrowse
import com.github.kr328.clash.design.model.LocalPurposeFilter
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeTargets
import com.github.kr328.clash.design.model.ProxyChoiceSearchIndex
import com.github.kr328.clash.design.model.LocalPurposeEntryGate
import org.junit.Assert.*
import org.junit.Test

class LocalPurposeInteractionTest {
    private val id = "website:www.example.com"
    private val hintRow = "剩余流量: 12 GB"

    private fun snapshot(nodes: List<String>) = LocalPurposeRoutes(
        "profile-fixture", "revision-fixture", "generation-fixture",
        mapOf(LocalPurposeKind.AI to "Node 0001", LocalPurposeKind.Claude to "Node 0002"),
        nodes, LocalPurposeStatus.Applied, mapOf(id to "Node 0003"))

    @Test fun pastedWebAddressKeepsOnlyExplicitlyConfirmedExactHost() {
        listOf("WWW.Example.COM",
            "https://www.example.com/a?token=fixture#anchor",
            "https://WWW.Example.COM:8443/resource",
            "http://www.example.com/path",
            "www.example.com/path?redirect=https://another.example.com",
            "www.example.com:8443/resource").forEach {
            assertEquals(id, CustomWebsiteRoute.normalizePastedId(it))
            if (it.contains('/')) assertNull(CustomWebsiteRoute.normalizeId(it))
        }
        listOf("https://user:fixture@www.example.com",
            "https://www.example.com@not-example.com",
            "ftp://www.example.com",
            "javascript:alert(1)", "//www.example.com", "https:///www.example.com",
            "https://%77ww.example.com", "https://www.example.com\\another.example.com",
            "https://127.0.0.1", "https://[2001:db8::1]/",
            "https://host.local/", "https://www.example.com:/",
            "https://www.example.com:0/", "https://www.example.com:65536/",
            "https://*.example.com", "www.example.com\n", "a".repeat(9000)).forEach {
            assertNull(CustomWebsiteRoute.normalizePastedId(it))
        }
    }

    @Test fun searchSupportsKnownWebsiteAliasesAndActualSavedOrInheritedLine() {
        val state = snapshot(listOf("Node 0001", "Node 0002", "Node 0003"))
        fun rows(query: String, restoreOnly: Boolean = false) =
            LocalPurposeBrowse.visible(state, LocalPurposeFilter.All, query, restoreOnly) { it.wireName }.toSet()
        assertEquals(setOf(LocalPurposeKind.Gemini), rows("https://gemini.google.com/abc"))
        assertEquals(setOf(LocalPurposeKind.TencentSocial), rows("WeChat"))
        assertTrue(LocalPurposeKind.OpenAI in rows("https://api.openai.com/v1"))
        assertFalse(LocalPurposeKind.Google in rows("https://gemini.google.com/abc"))
        assertEquals(setOf(LocalPurposeKind.AI, LocalPurposeKind.OpenAI, LocalPurposeKind.Gemini), rows("Node 0001"))
        assertEquals(setOf(LocalPurposeKind.AI), rows("Node 0001", restoreOnly = true))
        assertEquals(listOf(id), LocalPurposeBrowse.visibleCustom(state, LocalPurposeFilter.All,
            "https://www.example.com/a", false))
        assertEquals(listOf(id), LocalPurposeBrowse.visibleCustom(state, LocalPurposeFilter.All, "Node 0003", false))
        assertTrue(LocalPurposeBrowse.visibleCustom(state, LocalPurposeFilter.All, "other.example.com", false).isEmpty())
    }

    @Test fun targetIndexAndSearchKeepOriginalIndicesAt20_500_4096Nodes() {
        listOf(20, 500, 4096).forEach { size ->
            val nodes = (1..size).map { "Node " + it.toString().padStart(4, '0') }
            val snapshot = snapshot(nodes)
            val start = System.nanoTime()
            val index = LocalPurposeTargets(snapshot, false)
            val purposes = LocalPurposeKind.values()
            assertEquals(92, purposes.size)
            purposes.forEach { assertTrue(index.canChoose(it.wireName)) }
            val choices = index.choices(LocalPurposeKind.AI.wireName)
            assertEquals(listOf("") + nodes, choices)
            assertFalse(index.isSelectable(LocalPurposeKind.AI.wireName, "Node 0001"))
            assertTrue(index.isSelectable(LocalPurposeKind.AI.wireName, ""))
            val enabled = choices.count { index.isSelectable(LocalPurposeKind.AI.wireName, it) }
            assertEquals(size, enabled)
            val search = ProxyChoiceSearchIndex(nodes, mapOf(size - 1 to "fixture subtitle"))
            val queries = listOf("Node", "Node 0", "Node 00", "Node 000", "Node 0001", "", nodes.last(), "fixture subtitle", "no match")
            queries.forEach { q ->
                assertEquals(nodes.indices.filter {
                    nodes[it].contains(q, ignoreCase = true) ||
                        (it == size - 1 && "fixture subtitle".contains(q, ignoreCase = true))
                }, search.match(q))
            }
            // Identical results should not cause full list rebind on duplicate edits.
            assertSame(search.match("node"), search.match(" Node "))
            println("Local purpose target/search fixture: $size nodes, " +
                ((System.nanoTime() - start) / 1_000_000.0) + " ms desktop JVM")
        }
    }

    @Test fun targetIndexRespectsCapacityHintsRestoreAndStatus() {
        val offered = listOf("Node 0001", "Node 0002", hintRow)
        val status = snapshot(offered)
        fun same(before: LocalPurposeRoutes, restoreOnly: Boolean) {
            val targets = LocalPurposeTargets(before, restoreOnly)
            for (id in listOf(LocalPurposeKind.AI.wireName, LocalPurposeKind.Google.wireName, this.id, "website:new.example.com", "bad")) {
                val saved = before.group(id)
                assertEquals(LocalPurposeBrowse.state(before, id), targets.state(id))
                val expected = (listOf("").filter { before.canChange(id, it) } +
                    if (!restoreOnly && before.canEdit) before.selectableGroups.filter {
                        (it == saved || it != hintRow) && (before.canChange(id, it) || it == saved)
                    } else emptyList()).distinct()
                assertEquals(expected, targets.choices(id))
                assertEquals(expected.any { before.canChange(id, it) }, targets.canChoose(id))
                for (candidate in offered + listOf("", "missing")) {
                    assertEquals(candidate in expected && before.canChange(id, candidate), targets.isSelectable(id, candidate))
                }
            }
        }
        for (value in LocalPurposeStatus.values()) {
            same(status.copy(status = value), false)
            same(status.copy(status = value), true)
        }
        same(status.copy(routes = status.routes + (LocalPurposeKind.AI to hintRow)), false)
        same(status.copy(customRoutes = mapOf(id to "Node 0002") +
            (1..31).associate { "website:w$it.example.com" to "Node 0001" }), false)
    }

    @Test fun noTargetAndCapacityFeedbackAreIndependentFromRecovery() {
        val noTargets = LocalPurposeTargets(snapshot(emptyList()), false)
        assertFalse(noTargets.hasNewTarget)
        assertFalse(noTargets.canAddWebsite)
        assertTrue(noTargets.canChoose(id)) // still allow restore even when target disappeared
        assertFalse(LocalPurposeTargets(snapshot(listOf(hintRow)), false).hasNewTarget)
        val ordinary = LocalPurposeTargets(snapshot(listOf("Node 0001")), false)
        assertTrue(ordinary.hasNewTarget)
        assertTrue(ordinary.canAddWebsite)
        val full = snapshot(listOf("Node 0001")).copy(
            customRoutes = (1..32).associate { "website:w$it.example.com" to "Node 0001" })
        val fullIndex = LocalPurposeTargets(full, false)
        assertTrue(fullIndex.hasNewTarget)
        assertFalse(fullIndex.canAddWebsite)
    }

    @Test fun routingEntryDropsDuplicateAndStaleTaps() {
        val gate = LocalPurposeEntryGate()
        val first = requireNotNull(gate.request())
        assertTrue(gate.pending)
        assertNull(gate.request())
        gate.invalidate()
        val second = requireNotNull(gate.request())
        assertFalse(gate.isCurrent(first))
        gate.complete(first)
        assertTrue(gate.isCurrent(second))
        gate.complete(second)
        assertFalse(gate.pending)
        assertNotNull(gate.request())
    }
}
