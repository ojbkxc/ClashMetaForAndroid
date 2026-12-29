package com.github.kr328.clash.core.go

import com.github.kr328.clash.core.model.*
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID
import java.util.concurrent.CancellationException

class GoConnectionDetailsTest {
    private fun id(n: Int) = UUID(0, n.toLong())
    private val scope = ConnectionScope(ConnectionEngine.GO, id(1), id(2), 7)

    private fun row(n: Int, up: Long = 0, down: Long = 0) = buildJsonObject {
        put("id", id(n).toString())
        put("application", "com.fixture")
        put("uid", 10001)
        put("upload", up)
        put("download", down)
        putJsonObject("destination") { put("kind", "DOMAIN"); put("value", "fixture.test") }
        putJsonObject("matchedRule") { put("type", "DomainSuffix"); put("payload", "fixture.test") }
        putJsonObject("chain") {
            put("order", "LEAF_FIRST")
            putJsonArray("hops") { add("线路😀"); add("group") }
        }
    }

    private fun envelope(rows: List<JsonElement>, complete: Boolean = true) = buildJsonObject {
        put("scope", "active")
        put("complete", complete)
        // Deliberately a fixed/synthetic wall clock, never a rate input.
        put("sampledAtEpochMs", 100L)
        put("entries", JsonArray(rows))
    }

    private fun patch(original: JsonObject, vararg fields: Pair<String, JsonElement>) =
        JsonObject(original.toMutableMap().apply { putAll(fields) })

    private fun read(
        input: String?,
        elapsed: Long = 1_000_000_000L,
        previous: ActiveConnectionSnapshot? = null,
        verify: (String, Int?) -> Boolean = { name, uid -> name == "com.fixture" && uid == 10001 },
    ) = GoConnectionDetailsReader({ input }, { elapsed }).read(scope, true, { scope }, previous, verify)

    private fun snapshot(result: ConnectionSnapshotResult) = (result as ConnectionSnapshotResult.Available).snapshot

    private fun rows(sample: ActiveConnectionSnapshot): List<ActiveConnectionRow> {
        val out = ArrayList<ActiveConnectionRow>()
        var cursor: ConnectionPageCursor? = null
        do {
            val page = sample.page(scope, cursor) as ActiveConnectionsPage.Available
            assertTrue(page.rows.size <= 32)
            out.addAll(page.rows)
            cursor = page.next
        } while (cursor != null)
        return out
    }

    @Test fun exactGoEnvelopePreservesActualIdentityChainMatchAndZeroCounters() {
        val sample = snapshot(read(envelope(listOf(row(11))).toString()))
        val entry = rows(sample).single()
        assertTrue(sample.complete)
        assertEquals(id(11),entry.id)
        assertEquals("com.fixture",entry.application.value)
        assertEquals("fixture.test",entry.destination.value?.value)
        assertEquals("DomainSuffix",entry.matchedRule.value?.type)
        assertEquals("fixture.test",entry.matchedRule.value?.payload)
        assertEquals(listOf("线路😀","group"),entry.chain.value?.hops)
        assertEquals(ConnectionChainOrder.LEAF_FIRST,entry.chain.value?.order)
        assertEquals(0L,entry.counters.value?.upload)
        assertEquals(0L,entry.counters.value?.download)
        assertEquals(ConnectionRateState.UNKNOWN,entry.rate.state)
    }

    @Test fun completeEmptyAndIncompleteEmptyAreDistinctNotUnsupported() {
        for (complete in listOf(false,true)) {
            val sample = snapshot(read(envelope(emptyList(),complete).toString()))
            assertEquals(complete,sample.complete)
            assertTrue(rows(sample).isEmpty())
        }
        assertSame(ConnectionSnapshotResult.InvalidObservation,read(null))
        assertSame(ConnectionSnapshotResult.InvalidObservation,read(""))
    }

    @Test fun missingFieldsAndUnsafeValuesAreUnknownNeverInferred() {
        val minimal = buildJsonObject { put("id",id(20).toString()) }
        val bad = patch(row(21),
            "application" to JsonPrimitive("com.fixture"),
            "uid" to JsonPrimitive("10001"),
            "destination" to buildJsonObject {
                put("kind","DOMAIN"); put("value","https://private@fixture.test")
            },
            "matchedRule" to buildJsonObject {
                put("type","ProcessPath"); put("payload","/private/credential")
            },
            "chain" to buildJsonObject {
                put("order","LEAF_FIRST"); putJsonArray("hops"){ add("line"); add("vless://private") }
            },
            "upload" to JsonNull,
        )
        val result=rows(snapshot(read(envelope(listOf(minimal,bad)).toString())))
        assertTrue(result.all{it.application.value==null && it.destination.value==null &&
            it.chain.value==null && it.counters.value==null})
        assertEquals("ProcessPath",result[1].matchedRule.value?.type)
        assertNull(result[1].matchedRule.value?.payload)
        assertFalse(result.toString().contains("private"))
    }

    @Test fun verifierReceivesExactCandidateOnlyAndExplicitInvalidUidNeverDowngrades() {
        val withoutUid = JsonObject(row(2).filterKeys { it!="uid" })
        val wrongUid = patch(row(3),"uid" to JsonPrimitive(-1))
        val explicit = row(4)
        val seen = ArrayList<Pair<String,Int?>>()
        val sample=snapshot(read(envelope(listOf(withoutUid,wrongUid,explicit)).toString()) {
            name,uid -> seen.add(name to uid); uid == null
        })
        assertEquals(listOf("com.fixture" to null,"com.fixture" to 10001),seen)
        val values=rows(sample)
        assertEquals("com.fixture",values[0].application.value)
        assertNull(values[1].application.value)
        assertNull(values[2].application.value)
        assertEquals(ConnectionFieldState.UNKNOWN,values[2].application.state)
    }

    @Test fun chainsAndDestinationsCannotBeTruncatedOrReordered() {
        val bad = listOf(
            buildJsonObject{put("order","ROOT_FIRST");putJsonArray("hops"){add("a");add("b")}},
            buildJsonObject{put("order","LEAF_FIRST");putJsonArray("hops"){repeat(9){add("a")}}},
            buildJsonObject{put("order","LEAF_FIRST");putJsonArray("hops"){add("a");add("😀".repeat(65))}},
        )
        val entries=bad.mapIndexed { i, value -> patch(row(i+10),"chain" to value) }
        assertTrue(rows(snapshot(read(envelope(entries).toString()))).all { it.chain.value==null })
        val addresses = listOf("IPV4" to "192.0.2.5", "IPV6" to "2001:db8::5",
            "IPV4" to "999.0.0.1", "IPV6" to "fe80::5%wlan0", "DOMAIN" to "192.0.2.5")
        val input=addresses.mapIndexed { i, (kind,value) ->
            patch(row(i+10),"destination" to buildJsonObject{put("kind",kind);put("value",value)})
        }
        val values=rows(snapshot(read(envelope(input).toString())))
        assertEquals(ConnectionDestinationKind.IPV4,values[0].destination.value?.kind)
        assertEquals(ConnectionDestinationKind.IPV6,values[1].destination.value?.kind)
        assertNull(values[2].destination.value)
        assertNull(values[3].destination.value)
        assertNull(values[4].destination.value)
    }

    @Test fun malformedEnvelopeIdentityAndNegativeOrOverflowedCountersFailClosed() {
        val raw=envelope(listOf(row(3)))
        val malformed=listOf(
            "{}",
            """{"scope":"active","complete":"true","sampledAtEpochMs":1,"entries":[]}""",
            patch(raw,"scope" to JsonPrimitive("history")).toString(),
            patch(raw,"sampledAtEpochMs" to JsonPrimitive("1")).toString(),
            envelope(listOf(row(3),row(3))).toString(),
            envelope(listOf(row(0))).toString(),
            envelope(listOf(patch(row(3),"id" to JsonPrimitive("1-2-3-4-5")))).toString(),
            envelope(listOf(patch(row(3),"upload" to JsonPrimitive(-1)))).toString(),
            envelope(listOf(patch(row(3),"upload" to JsonPrimitive("1")))).toString(),
            envelope(listOf(patch(row(3),"upload" to JsonPrimitive(1.5)))).toString(),
            raw.toString().replace("\"upload\":0","\"upload\":9223372036854775808"),
            """{"scope":"active","complete":true,"sampledAtEpochMs":1,"entries":[{"secret":"fixture-secret" """
        )
        for (input in malformed) assertSame(ConnectionSnapshotResult.InvalidObservation,read(input))
        val exception=runCatching{GoConnectionDetailsParser.parse(malformed.last())}.exceptionOrNull()
        assertTrue(exception is GoConnectionDetailsException)
        assertFalse(exception.toString().contains("fixture-secret"))
    }

    @Test fun boundsRejectExcessRowsUtf8BytesAndNesting() {
        assertSame(ConnectionSnapshotResult.LimitExceeded,
            read(envelope(List(4097){buildJsonObject{put("id",id(it+3).toString())}}).toString()))
        assertSame(ConnectionSnapshotResult.LimitExceeded,read("[".repeat(9)+"]".repeat(9)))
        val excess="\""+ "界".repeat(GoConnectionDetailsParser.MAX_BODY_BYTES/3+1)+"\""
        assertTrue(excess.length<GoConnectionDetailsParser.MAX_BODY_BYTES)
        assertSame(ConnectionSnapshotResult.LimitExceeded,read(excess))
    }

    @Test fun actualElapsedClockRatherThanNativeWallClockDrivesRates() {
        val before=snapshot(read(envelope(listOf(row(3,10,20))).toString(),1_000_000_000L))
        val after=snapshot(read(envelope(listOf(row(3,30,60))).toString(),3_000_000_000L,before))
        val rate=rows(after).single().rate
        assertEquals(ConnectionRateState.OBSERVED,rate.state)
        assertEquals(10L,rate.uploadPerSecond)
        assertEquals(20L,rate.downloadPerSecond)
        assertNotEquals(before.token.sampleId,after.token.sampleId)
        assertEquals(3_000_000_000L,after.token.elapsedNanos)
        val reset=snapshot(read(envelope(listOf(row(3,1,2))).toString(),4_000_000_000L,after))
        assertEquals(ConnectionRateState.COUNTER_RESET,rows(reset).single().rate.state)
    }

    @Test fun staleScopeAndUnsupportedNeverInvokeNativeSupplier() {
        var called=0
        val reader=GoConnectionDetailsReader({called++;null},{0L})
        assertSame(ConnectionSnapshotResult.Stale,
            reader.read(scope,true,{null},null,{_,_->true}))
        val rust=scope.copy(engine=ConnectionEngine.RUST)
        assertSame(ConnectionSnapshotResult.Stale,
            reader.read(rust,true,{rust},null,{_,_->true}))
        assertSame(ConnectionSnapshotResult.Unsupported,
            reader.read(scope,false,{scope},null,{_,_->true}))
        assertEquals(0,called)
    }

    @Test fun generationChangesDuringReadOrVerificationNeverPublishOldSample() {
        var live: ConnectionScope?=scope
        val input=envelope(listOf(row(3))).toString()
        val reader=GoConnectionDetailsReader({
            live=scope.copy(generation=8)
            input
        },{0L})
        assertSame(ConnectionSnapshotResult.Stale,reader.read(scope,true,{live},null,{_,_->true}))
        live=scope
        val verification=GoConnectionDetailsReader({input},{0L})
        assertSame(ConnectionSnapshotResult.Stale,verification.read(scope,true,{live},null,{_,_->
            live=scope.copy(ownerEpoch=id(88));true
        }))
        live=scope
        assertSame(ConnectionSnapshotResult.InvalidObservation,verification.read(scope,true,{live},null,{_,_->
            throw IllegalStateException("private verification")
        }))
    }

    @Test fun cancellationPropagatesAndMalformedSupplierNeverLooksEmpty() {
        val cancelled=CancellationException("fixture cancelled")
        val reader=GoConnectionDetailsReader({throw cancelled},{0L})
        assertSame(cancelled,runCatching{reader.read(scope,true,{scope},null,{_,_->true})}.exceptionOrNull())
        val healthy=GoConnectionDetailsReader({envelope(listOf(row(3))).toString()},{0L})
        var checkpoints=0
        assertSame(cancelled,runCatching{
            healthy.read(scope,true,{scope},null,{_,_->true}){ if(++checkpoints>3)throw cancelled }
        }.exceptionOrNull())
        val broken=GoConnectionDetailsReader({throw IllegalStateException("private")},{0L})
        assertSame(ConnectionSnapshotResult.InvalidObservation,broken.read(scope,true,{scope},null,{_,_->true}))
    }

    @Test fun actualRowsAt20_500_4096AreBoundedPagedAndNotAggregated() {
        for (count in listOf(20,500,4096)) {
            // Same label/host/chain does not merge independent connection UUIDs.
            val source=List(count){row(it+10,5,7)}.reversed()
            val sample=snapshot(read(envelope(source).toString()))
            val records=rows(sample)
            assertTrue(sample.complete)
            assertEquals(count,records.size)
            assertEquals(List(count){id(it+10)},records.map{it.id})
            assertTrue(records.all{it.counters.value?.total==12L})
        }
    }
}
