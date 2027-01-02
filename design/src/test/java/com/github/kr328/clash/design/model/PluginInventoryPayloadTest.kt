package com.github.kr328.clash.design.model

import org.junit.Assert.*
import org.junit.Test
import java.security.MessageDigest

class PluginInventoryPayloadTest {
    private val sha = "a".repeat(64)
    private val pkg = """{"kind":"core_wasm","abi":"core1_v1","version":"1.0.0","pack_sha":"$sha","manifest_sha":"$sha","signer_id":"test","capabilities":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"bytes":"42"}"""
    private val row = """{"id":"blueplanet.rank","kind":"core_wasm","catalog":null,"installed":{"state":"installed","package":$pkg},"activation":null,"management_only":true,"actions":[]}"""
    private fun json(rows: String = row) = """{"schema":1,"owner":"owner","session":"session","revision":"1","inventory":{"revision":"2","digest":"$sha"},"capability":"read_only","rows":[$rows]}"""
    private fun receipt(b: ByteArray) = PluginInventoryPayload.ExpectedReceipt("owner","session",1,
        OptionalPluginPresentation.Stamp(2,sha),MessageDigest.getInstance("SHA-256").digest(b)
            .joinToString("") { (it.toInt() and 255).toString(16).padStart(2,'0') })
    private fun parse(s: String) = s.toByteArray().let { PluginInventoryPayload.decode(it,receipt(it)) }
    @Test fun metadataOnlyNoActions() {
        val p = parse(json())!!
        assertEquals(OptionalPluginPresentation.Capability.ReadOnly,p.capability)
        assertEquals(OptionalPluginPresentation.State.InstalledMetadataOnly,OptionalPluginPresentation.state(p.rows.single()))
        assertTrue(p.rows.single().actions.isEmpty())
        assertNotNull(parse(json("")))
        val model = OptionalPluginPresentation("owner","session")
        assertTrue(model.observe(p))
        assertNull(model.review("blueplanet.rank",OptionalPluginPresentation.Action.Enable))
    }
    @Test fun smartRouteMetadataOnlyAndExclusive() {
        val route = json().replace("rank_hint", "smart_route_advice")
        val parsed = parse(route)!!
        assertEquals(listOf(OptionalPluginPresentation.Permission.SmartRouteAdvice), parsed.rows.single().installed!!.pack!!.permissions)
        assertTrue(parsed.rows.single().managementOnly)
        assertNull(parse(route.replace("\"smart_route_advice\"", "\"rank_hint\",\"smart_route_advice\"")))
    }
    @Test fun rejectsBadReceipt() {
        val b = json().toByteArray(); val r = receipt(b)
        for (bad in listOf(r.copy(owner="other"),r.copy(session="other"),r.copy(viewRevision=2),
            r.copy(inventory=r.inventory.copy(revision=1)),r.copy(projectionSha256=sha),
            r.copy(inventory=r.inventory.copy(digest="b".repeat(64)))))
            assertNull(PluginInventoryPayload.decode(b,bad))
    }
    @Test fun malformedAndUnsafe() {
        val valid = json()
        for (bad in listOf(valid+"{}",valid.replace("\"schema\":1","\"schema\":1,\"schema\":1"),
            valid.replace("\"read_only\"","\"manage\""),valid.replace("\"actions\":[]","\"actions\":[\"remove\"]"),
            valid.replace("\"activation\":null","\"activation\":{}"),valid.replace("\"management_only\":true","\"management_only\":false"),
            valid.replace("\"revision\":\"1\"","\"revision\":\"01\""), valid.replace("\"bytes\":\"42\"","\"bytes\":\"999999999\""),
            valid.replace("\"optional_capabilities\":[]","\"optional_capabilities\":[\"rank_hint\"]"),
            valid.replace("\"state\":\"installed\"","\"state\":\"needs_recovery\""),
            valid.replace("\"catalog\":null,",""),valid.replace("\"schema\":1","\"schema\":1,\"extra\":null"),
            json("$row,$row"),json(List(129){row}.joinToString(",")),
            valid.replace("\"owner\"","\"中文\""),valid.replace("\"owner\":\"owner\"","\"owner\":\"\\u006fwner\"")))
            assertNull(bad.take(180),parse(bad))
    }
}
