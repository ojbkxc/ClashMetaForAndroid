package com.github.kr328.clash.service.root

import org.junit.Assert.*
import org.junit.Test

class RootFirewallCleanupTest {
    private val prefix = "iptables -t mangle"
    private val hook = RootFirewallCleanup.Hook("OUTPUT", "", "CLASH_LOCAL")
    private val ownBody = "-A CLASH_LOCAL -m owner --uid-owner 10001 -j RETURN"

    private fun run(rows: MutableList<String>, calls: MutableList<String>, owned: Boolean = true): Boolean =
        RootFirewallCleanup.cleanup("iptables", "mangle", listOf("CLASH_LOCAL"), listOf(hook), { command ->
            calls += command
            when (command) {
                "$prefix -S" -> 0 to rows.joinToString("\n")
                "$prefix -D OUTPUT -j CLASH_LOCAL" -> if (rows.remove("-A OUTPUT -j CLASH_LOCAL")) 0 to "" else 1 to ""
                "$prefix -F CLASH_LOCAL" -> { rows.removeAll { it.startsWith("-A CLASH_LOCAL ") }; 0 to "" }
                "$prefix -X CLASH_LOCAL" -> if (rows.remove("-N CLASH_LOCAL")) 0 to "" else 1 to ""
                else -> error("unexpected mutation: $command")
            }
        }) { owned && ownBody in it }

    @Test fun duplicateHooksAndOwnedChainAreRemovedAndReadBack() {
        val foreign = "-A OUTPUT -j NETD_OTHER"
        val rows = mutableListOf("-N CLASH_LOCAL", ownBody, "-A OUTPUT -j CLASH_LOCAL",
            "-A OUTPUT -j CLASH_LOCAL", foreign)
        val calls = mutableListOf<String>()
        assertTrue(run(rows, calls))
        assertEquals(2, calls.count { it == "$prefix -D OUTPUT -j CLASH_LOCAL" })
        assertEquals(listOf(foreign), rows)
        assertEquals("$prefix -S", calls.last())
        assertTrue(run(rows, calls))
    }

    @Test fun ambiguousChainAndForeignReferenceAreUntouched() {
        for (rows in listOf(
            mutableListOf("-N CLASH_LOCAL", "-A CLASH_LOCAL -j DROP", "-A OUTPUT -j CLASH_LOCAL"),
            mutableListOf("-N CLASH_LOCAL", ownBody, "-A FORWARD -j CLASH_LOCAL")
        )) {
            val original = rows.toList()
            val calls = mutableListOf<String>()
            assertFalse(run(rows, calls))
            assertEquals(listOf("$prefix -S"), calls)
            assertEquals(original, rows)
        }
    }

    @Test fun deniedInspectionIsNotSuccessfulCleanup() {
        assertFalse(RootFirewallCleanup.cleanup("iptables", "mangle", listOf("CLASH_LOCAL"), listOf(hook),
            { -1 to "permission denied" }) { true })
    }
    @Test fun legacyRouteNeedsOwnershipAndPreservesForeignEntries() {
        var rule = true
        var route = true
        var foreign = true
        val mutations = mutableListOf<String>()
        val execute: (String) -> Pair<Int, String> = { command ->
            when (command) {
                "ip rule show" -> 0 to listOfNotNull(
                    "0: from all lookup local",
                    if (rule) "100: from all fwmark 0x1 lookup 100" else null,
                    if (foreign) "99: from all fwmark 0x2 lookup 100" else "99: from all fwmark 0x2 lookup 200"
                ).joinToString("\n")
                "ip route show table 100" -> 0 to listOfNotNull(
                    if (route) "local default dev lo scope host" else null,
                    "10.0.0.0/8 dev wlan0"
                ).joinToString("\n")
                "ip rule del fwmark 0x1 table 100 pref 100" -> { mutations += command; rule = false; 0 to "" }
                "ip route del local default dev lo table 100" -> { mutations += command; route = false; 0 to "" }
                else -> error("unexpected command $command")
            }
        }
        assertFalse(RootFirewallCleanup.cleanupLegacyRoute("ip", false, execute))
        assertTrue(mutations.isEmpty())
        assertFalse(RootFirewallCleanup.cleanupLegacyRoute("ip", true, execute))
        assertTrue(mutations.isEmpty())
        foreign = false
        assertTrue(RootFirewallCleanup.cleanupLegacyRoute("ip", true, execute))
        assertEquals(2, mutations.size)
        assertTrue(RootFirewallCleanup.cleanupLegacyRoute("ip", false, execute))
    }
}
