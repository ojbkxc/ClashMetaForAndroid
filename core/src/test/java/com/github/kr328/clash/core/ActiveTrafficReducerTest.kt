package com.github.kr328.clash.core

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class ActiveTrafficReducerTest {
    private val id = "00000000-0000-0000-0000-000000000001"
    private fun row(app: String = "com.fixture.app", host: String = "fixture.test",
                    node: String = "fixture node", up: Long = 1, down: Long = 2,
                    uid: Int? = 10001): JsonObject = buildJsonObject {
        put("application", app); put("host", host); put("node", node)
        put("upload", up); put("download", down); uid?.let { put("uid", it) }
    }
    private fun sample(rows: List<JsonObject>, complete: Boolean = true): String = buildJsonObject {
        put("scope", "active"); put("complete", complete); put("entries", JsonArray(rows))
    }.toString()
    private fun reduce(rows: List<JsonObject>, complete: Boolean = true) =
        ActiveTrafficReducer.reduce(sample(rows, complete), id, 7) { app, uid -> app == "com.fixture.app" && uid == 10001 }

    @Test fun emptyAndZeroTrafficAreNotInvented() {
        assertEquals(emptyList<ActiveTrafficRankRow>(), reduce(emptyList()).nodes)
        assertTrue(reduce(emptyList()).complete)
        assertTrue(reduce(listOf(row(up=0, down=0))).websites.isEmpty())
    }

    @Test fun fixtures20_500_4096StayBoundedAndAggregateWithoutDoubleCounting() {
        for (n in listOf(20, 500, 4096)) {
            val rows = List(n) { row() }
            val r = reduce(rows)
            assertEquals(id, r.profileId)
            assertEquals(7L, r.generation)
            assertTrue(r.complete)
            for (rank in listOf(r.applications, r.websites, r.nodes)) {
                assertEquals(1, rank.size)
                assertEquals(n.toLong(), rank.single().upload)
                assertEquals(2L * n, rank.single().download)
            }
            val distinct = reduce(List(n) { row(host = "h$it.fixture.test", node = "n$it") })
            assertEquals(minOf(20, n), distinct.nodes.size)
            assertEquals(minOf(20, n), distinct.websites.size)
            val serialized = Json.encodeToString(ActiveTrafficRanking.serializer(), distinct)
            assertTrue(serialized.toByteArray().size <= 65536)
        }
    }

    @Test fun stableOrderAndSaturatingTotals() {
        val rows = listOf(row(node="b", up=1, down=0),row(node="a", up=0, down=1),
            row(node="z", up=Long.MAX_VALUE, down=Long.MAX_VALUE), row(node="z", up=2,down=10))
        val result = reduce(rows)
        assertEquals(listOf("z","a","b"), result.nodes.map { it.name })
        assertEquals(Long.MAX_VALUE, result.nodes.first().upload)
        assertEquals(Long.MAX_VALUE, result.nodes.first().download)
        assertEquals(Long.MAX_VALUE, result.nodes.first().bytes)
        assertEquals(result, reduce(rows.reversed()))
    }

    @Test fun privateUrlsAndUnknownIdentityAreNeverExposed() {
        val result = reduce(listOf(
            row(app="com.shared.app", host="https://user:secret@fixture.test?q=private", node="vless://secret"),
            row(uid=null, host="secret@fixture.test", node="x\u0000y"),
            row(host="Fixture.Test.", node="日本洛杉矶1")
        ))
        assertEquals(setOf("", "com.fixture.app"), result.applications.map { it.name }.toSet())
        assertEquals(setOf("", "fixture.test"), result.websites.map { it.name }.toSet())
        assertEquals(setOf("", "日本洛杉矶1"), result.nodes.map { it.name }.toSet())
        val raw = Json.encodeToString(ActiveTrafficRanking.serializer(), result)
        assertFalse(raw.contains("secret")); assertFalse(raw.contains("private"))
    }

    @Test fun packageVerificationIsMemoizedAndBudgetedAndPartialBitPropagates() {
        var calls = 0
        val rows = List(4096) { row() }
        val same = ActiveTrafficReducer.reduce(sample(rows, false),id,7) { _,_ -> calls++;true }
        assertFalse(same.complete)
        assertEquals(1, calls)
        calls = 0
        val distinct = ActiveTrafficReducer.reduce(sample(List(500) { row(app="com.fixture.app$it", uid=10001+it) }),id,7) { _,_ -> calls++;true }
        assertEquals(128, calls)
        assertFalse(distinct.complete)
        assertTrue(distinct.applications.any { it.name.isEmpty() })
    }

    @Test fun malformedSamplesAndOversizedInputsMustFailClosed() {
        fun rejects(raw: String) {
            assertTrue(runCatching { ActiveTrafficReducer.reduce(raw,id,7) { _,_ -> true } }.isFailure)
        }
        rejects("not json")
        rejects("""{"scope":"history","complete":true,"entries":[]}""")
        rejects("""{"scope":"active","complete":"true","entries":[]}""")
        rejects("""{"scope":"active","complete":true,"entries":[{"upload":-1,"download":0}]}""")
        rejects("""{"scope":"active","complete":true,"entries":[{"upload":"1","download":1}]}""")
        rejects(sample(List(4097){row()}))
        rejects("a".repeat(2 * 1024 * 1024 + 1))
    }

    @Test fun sessionDimensionsAreIndependentAndUnknownPackagesStayUnattributed() {
        val raw = """{"scope":"session","complete":true,"entries":[
            {"dimension":"site","name":"example.org","upload":50,"download":10},
            {"dimension":"app","name":"org.synthetic.one","uid":101,"upload":42,"download":10},
            {"dimension":"app","name":"org.synthetic.shared","uid":102,"upload":8,"download":0},
            {"dimension":"node","name":"DIRECT","upload":50,"download":10}
        ]}"""
        val value = ActiveTrafficReducer.reduce(raw, id, 9) { name, uid -> name == "org.synthetic.one" && uid == 101 }
        assertFalse(value.sampled)
        assertEquals("example.org", value.websites.single().name)
        assertEquals("DIRECT", value.nodes.single().name)
        assertEquals(listOf("org.synthetic.one", ""), value.applications.map { it.name })
        for (rows in listOf(value.applications, value.websites, value.nodes)) {
            assertEquals(60L, rows.sumOf { it.bytes })
        }
        assertThrows(IllegalStateException::class.java) {
            ActiveTrafficReducer.reduce(raw.replace("site", "invalid"), id, 9) { _, _ -> true }
        }
    }
}
