package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalAppRoute
import com.github.kr328.clash.design.model.LocalAppRoutes
import org.junit.Assert.*
import org.junit.Test
class LocalAppRouteReceiptTest {
    private val route = LocalAppRoute("example.a","node1","applied")
    private val other = LocalAppRoute("example.b","node2","applied")
    private val base = LocalAppRoutes("p","r","g","ready",listOf(route,other),
        listOf("node1","node2"),true,true)
    @Test fun verifiesOnlyExactEditOrExactReset() {
        assertTrue(base.verifiesEdit(base.copy(revision="2",
            routes=listOf(route.copy(group="node2",status="pending"),other),status="pending"),"example.a","node2",false))
        assertTrue(base.verifiesEdit(base.copy(routes=listOf(other)),"example.a","",false))
        assertTrue(base.verifiesEdit(base.copy(routes=emptyList()),"","",true))
        assertFalse(base.verifiesEdit(base.copy(routes=emptyList()),"example.a","",false))
        assertFalse(base.verifiesEdit(base.copy(profileId="q",routes=listOf(other)),"example.a","",false))
        assertFalse(base.verifiesEdit(base.copy(generation="new",routes=listOf(other)),"example.a","",false))
        assertFalse(base.verifiesEdit(base.copy(status="failed",routes=listOf(other)),"example.a","",false))
    }
}
