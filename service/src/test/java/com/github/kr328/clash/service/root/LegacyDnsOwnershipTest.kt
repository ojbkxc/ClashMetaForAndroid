package com.github.kr328.clash.service.root

import org.junit.Assert.*
import org.junit.Test

class LegacyDnsOwnershipTest {
    private val uid = 10001
    private fun rules(ipv6: Boolean, table: String): List<String> {
        val suffix = if (ipv6) "_V6" else ""
        val ext = "CLASH_DNS_EXTERNAL$suffix"
        val local = "CLASH_DNS_LOCAL$suffix"
        val target = if (table == "nat") "REDIRECT --to-ports 1053" else "TPROXY --on-port 1053 --on-ip ${if (ipv6) "::" else "0.0.0.0"} --tproxy-mark 0x1/0x1"
        val localTarget = if (table == "nat") target else "MARK --set-xmark 0x1/0x1"
        return listOf("-N $ext", "-N $local",
            "-A $local -m owner --uid-owner $uid -j RETURN",
            "-A $ext -p udp -m udp --dport 53 -j $target",
            "-A $local -p tcp -m tcp --dport 53 -j $localTarget")
    }
    @Test fun recognizesOnlyHistoricalTargetsForEachFamilyAndTable() {
        for (ipv6 in listOf(false, true)) for (table in listOf("nat", "mangle")) {
            val rows = rules(ipv6, table)
            assertTrue(LegacyDnsOwnership.matches(rows, ipv6, table, uid))
            assertFalse(LegacyDnsOwnership.matches(rows, ipv6, table, uid + 1))
            assertFalse(LegacyDnsOwnership.matches(rows.map { it.replace("--dport 53", "--dport 54") }, ipv6, table, uid))
            assertFalse(LegacyDnsOwnership.matches(rows.map { it.replace("1053", "9999") }, ipv6, table, uid))
            assertFalse(LegacyDnsOwnership.matches(rows.dropLast(1), ipv6, table, uid))
        }
    }
    @Test fun foreignReferenceAndModifiedBodyAreNotMutated() {
        val rows = rules(false, "nat") + "-A FORWARD -j CLASH_DNS_LOCAL"
        val calls = mutableListOf<String>()
        assertFalse(RootFirewallCleanup.cleanup("iptables", "nat",
            listOf("CLASH_DNS_EXTERNAL", "CLASH_DNS_LOCAL"),
            listOf(RootFirewallCleanup.Hook("PREROUTING", "", "CLASH_DNS_EXTERNAL"),
                RootFirewallCleanup.Hook("OUTPUT", "", "CLASH_DNS_LOCAL")),
            { cmd -> calls += cmd; 0 to rows.joinToString("\n") }
        ) { LegacyDnsOwnership.matches(it, false, "nat", uid) })
        assertEquals(listOf("iptables -t nat -S"), calls)
        assertFalse(LegacyDnsOwnership.matches(rows + "-A CLASH_DNS_LOCAL -j DROP", false, "nat", uid))
    }
}
