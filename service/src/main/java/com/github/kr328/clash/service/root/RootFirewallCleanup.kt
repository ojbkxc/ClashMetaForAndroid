package com.github.kr328.clash.service.root

/**
 * Only remove known application hook rules and named application chains.
 * Never flush built-in chains or construct a command from arbitrary shell
 * output. Read back the table after deleting all duplicate registrations.
 */
internal object RootFirewallCleanup {
    data class Hook(val parent: String, val arguments: String, val target: String) {
        val deleteArguments: String get() = "$parent $arguments -j $target".replace("  ", " ")
    }

    fun cleanupLegacyRoute(ip: String, owned: Boolean, execute: (String) -> Pair<Int, String>): Boolean {
        require(ip in setOf("ip", "ip -6"))
        val rulePattern = Regex("""^100:\s+from all fwmark 0x1(?:/0xffffffff)? lookup 100\s*$""")
        val routePattern = if (ip == "ip") Regex("""^local default dev lo(?: scope host)?$""")
            else Regex("""^local (?:default|::/0) dev lo(?: metric 1024)?(?: pref medium)?$""")
        fun rules(): List<String>? {
            val (code, output) = execute("$ip rule show")
            return if (code == 0) output.lineSequence().map(String::trim).toList() else null
        }
        fun routePresent(): Boolean? {
            val (code, output) = execute("$ip route show table 100")
            if (code != 0) return if ("FIB table does not exist" in output) false else null
            val rows = output.lineSequence().map(String::trim).filter(String::isNotEmpty).toList()
            val defaultRoutes = rows.filter { it.startsWith("local default dev lo") || it.startsWith("local ::/0 dev lo") }
            // Refuse unfamiliar route attributes or multiple local defaults:
            // the legacy app created precisely one simple local route.
            if (defaultRoutes.size > 1 || defaultRoutes.any { !routePattern.matches(it) }) return null
            return defaultRoutes.isNotEmpty()
        }
        val before = rules() ?: return false
        val count = before.count(rulePattern::matches)
        val route = routePresent() ?: return false
        if (!owned) return count == 0 && !route
        // A default local route may serve another owner using table 100. If
        // there is any foreign lookup into that table do not modify it.
        val foreignLookup = Regex("""(?:^|\s)(?:lookup|table) 100(?:\s|$)""")
        if (route && before.any { !rulePattern.matches(it) && foreignLookup.containsMatchIn(it) }) return false
        repeat(count) {
            if (execute("$ip rule del fwmark 0x1 table 100 pref 100").first != 0) return false
        }
        if (route && execute("$ip route del local default dev lo table 100").first != 0) return false
        return rules()?.none(rulePattern::matches) == true && routePresent() == false
    }

    fun cleanup(
        tool: String,
        table: String,
        chains: List<String>,
        hooks: List<Hook>,
        execute: (String) -> Pair<Int, String>,
        owns: (List<String>) -> Boolean,
    ): Boolean {
        require(tool in setOf("iptables", "ip6tables"))
        require(table in setOf("mangle", "nat"))
        val prefix = "$tool -t $table"
        val (code, output) = execute("$prefix -S")
        if (code != 0) return output.contains("Table does not exist", ignoreCase = true)
        val lines = output.lineSequence().map(String::trim).toList()
        val ownedNames = chains.toSet()
        val expectedHookRules = hooks.map { "-A ${it.deleteArguments}" }.toSet()
        fun mentionsChain(line: String): Boolean = line.split(' ').windowed(2).any {
            it[0] in setOf("-j", "-g") && it[1] in ownedNames
        }
        val existing = chains.filter { "-N $it" in lines }
        val referenced = lines.any(::mentionsChain)
        if (existing.isEmpty() && !referenced) return true
        // Refuse ambiguous names/foreign references without mutating them.
        if (!owns(lines) || lines.any { line ->
                mentionsChain(line) && line !in expectedHookRules && line.split(' ').getOrNull(1) !in ownedNames
            }) return false
        // Known rules only. Count duplicates from the snapshot, not an
        // unbounded shell loop which could retry a broken command forever.
        var success = true
        for (hook in hooks) {
            val rule = "-A ${hook.deleteArguments}"
            repeat(lines.count { it == rule }) {
                if (execute("$prefix -D ${hook.deleteArguments}").first != 0) success = false
            }
        }
        // Disconnect all known external hooks before removing owned chains;
        // empty parents before children to remove intra-app references.
        existing.forEach {
            if (execute("$prefix -F $it").first != 0) success = false
        }
        existing.forEach {
            if (execute("$prefix -X $it").first != 0) success = false
        }
        val (verifyCode, verifyOutput) = execute("$prefix -S")
        if (verifyCode != 0) return false
        val remaining = verifyOutput.lineSequence().map(String::trim).toList()
        return success && chains.none { chain ->
            remaining.any { line -> line == "-N $chain" || line.startsWith("-A $chain ") || mentionsChain(line) }
        }
    }
}
