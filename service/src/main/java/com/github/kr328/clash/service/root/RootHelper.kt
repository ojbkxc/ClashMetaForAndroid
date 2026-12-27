package com.github.kr328.clash.service.root

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.RootChecker

object RootHelper {
    const val PREFLIGHT_REFUSED = "root_preflight_refused"
    private val mutationLock = Any()
    private const val TPROXY_PORT = 7892

    // Chain names - unified naming style (refer to Surfing)
    private const val CHAIN_EXTERNAL = "CLASH_EXTERNAL"
    private const val CHAIN_LOCAL = "CLASH_LOCAL"
    private const val CHAIN_LOCK_BG = "CLASH_LOCK_BG"
    private const val CHAIN_DNS_EXTERNAL = "CLASH_DNS_EXTERNAL"
    private const val CHAIN_DNS_LOCAL = "CLASH_DNS_LOCAL"
    private const val CHAIN_DIVERT = "CLASH_DIVERT"
    private const val CHAIN_LOCAL_IP = "CLASH_LOCAL_IP"
    private const val CHAIN_LOCAL_IP_V6 = "CLASH_LOCAL_IP_V6"
    
    // IPv6 chain names
    private const val CHAIN_EXTERNAL_V6 = "CLASH_EXTERNAL_V6"
    private const val CHAIN_LOCAL_V6 = "CLASH_LOCAL_V6"
    private const val CHAIN_DNS_EXTERNAL_V6 = "CLASH_DNS_EXTERNAL_V6"
    private const val CHAIN_DNS_LOCAL_V6 = "CLASH_DNS_LOCAL_V6"
    private const val CHAIN_DIVERT_V6 = "CLASH_DIVERT_V6"

    // Routing mark and table ID (reference Surfing)
    private const val MARK_ID = "0x1/0x1"
    private const val MARK_VALUE = "0x1"
    private const val TABLE_ID = "100"
    private const val TABLE_PREF = "100"

    // DNS hijack mode: true = use nat table REDIRECT, false = use mangle table TPROXY
    @Volatile
    private var useNatTableForDns = true

    // Cached dynamically obtained UID
    @Volatile
    private var cachedProxyUid: Int = -1
    

    /**
     * Initialize app UID (called by Activity, passing applicationInfo.uid)
     */
    fun initAppUid(uid: Int) {
        cachedProxyUid = uid
    }

    /** A passive check of the current process' authorized, live shell. */
    fun isRootAvailable(): Boolean = RootChecker.hasAuthorizedSession()

    /** Explicit permission request, never called in the background. */
    fun requestRoot(): Boolean = RootChecker.requestRoot()

    /**
     * Set DNS hijack mode
     * @param useNatTable true=use nat table REDIRECT, false=use mangle table TPROXY
     */
    fun setDnsHijackMode(useNatTable: Boolean) {
        useNatTableForDns = useNatTable
    }

    /**
     * Get app UID
     */
    private fun getAppUid(): Int {
        if (cachedProxyUid > 0) return cachedProxyUid
        try {
            val uid = Global.application.applicationInfo.uid
            if (uid > 0) {
                cachedProxyUid = uid
                return uid
            }
        } catch (_: Exception) {
            // Fall through to dumpsys lookup if Global.application is not yet initialized
        }
        val pkgName = try {
            Global.application.packageName
        } catch (_: Exception) {
            "com.lxseek.alpha"
        }
        val (code, output) = RootChecker.execute("dumpsys package $pkgName")
        if (code == 0) {
            val match = Regex("userId=(\\d+)").find(output)
            if (match != null) {
                cachedProxyUid = match.groupValues[1].toInt()
                return cachedProxyUid
            }
        }
        return -1
    }

    /**
     * Get local IPv4 address list
     */
    private fun getLocalIpv4Addresses(): List<String> {
        val (code, output) = RootChecker.execute("ip -4 a | grep inet | awk '{print \$2}' | grep -vE '^127.0.0.1'")
        if (code != 0) return emptyList()
        return output.lines().map { it.trim() }.filter { it.isNotEmpty() && !it.contains("::") }
    }

    /**
     * Get local IPv6 address list
     */
    private fun getLocalIpv6Addresses(): List<String> {
        val (code, output) = RootChecker.execute("ip -6 a | grep inet6 | awk '{print \$2}' | grep -vE '^fe80|^::1|^::/'")
        if (code != 0) return emptyList()
        return output.lines().map { it.trim() }.filter { it.isNotEmpty() }
    }

    /**
     * Get hotspot network interface list (using wildcard matching, refer to Surfing)
     */
    private fun getHotspotInterfaces(): List<String> {
        val hotspotIfaces = mutableSetOf<String>()

        val (code, output) = RootChecker.execute("ip link show | cut -d: -f2 | tr -d ' '")
        if (code != 0 || output.isEmpty()) return emptyList()

        val allInterfaces = output.lines().map { it.trim() }.filter { it.isNotEmpty() }
        val wildcardPatterns = listOf("wlan", "ap", "rndis", "ncm", "eth", "p2p")

        for (iface in allInterfaces) {
            for (pattern in wildcardPatterns) {
                if (iface.startsWith(pattern) && iface.length > pattern.length) {
                    val suffix = iface.substring(pattern.length)
                    if (suffix.matches(Regex("^[0-9].*") ) || suffix.matches(Regex("^[-_].*"))) {
                        hotspotIfaces.add(iface)
                        break
                    }
                }
            }
        }

        return hotspotIfaces.toList()
    }

    /**
     * Get hotspot interface IP subnets
     */
    private fun getHotspotSubnets(): List<String> {
        val subnets = mutableListOf<String>()
        val hotspotIfaces = getHotspotInterfaces()

        for (iface in hotspotIfaces) {
            val (code, output) = RootChecker.execute("ip -4 addr show $iface | grep inet | awk '{print \$2}'")
            if (code == 0 && output.isNotEmpty()) {
                output.lines().map { it.trim() }.filter { it.isNotEmpty() }.forEach { ip ->
                    if (!ip.contains(":")) {
                        subnets.add(ip)
                    }
                }
            }
        }

        return subnets
    }

    /**
     * Check if a subnet is contained within a parent subnet
     */
    private fun isSubnetContained(subnet: String, parentSubnet: String): Boolean {
        try {
            val (subnetIp, subnetMask) = subnet.split("/")
            val (parentIp, parentMask) = parentSubnet.split("/")

            val subnetPrefix = subnetMask.toIntOrNull() ?: return false
            val parentPrefix = parentMask.toIntOrNull() ?: return false

            if (parentPrefix >= subnetPrefix) {
                return false
            }

            val subnetIpInt = ipToInt(subnetIp)
            val parentIpInt = ipToInt(parentIp)

            val subnetMaskInt = if (subnetPrefix == 0) 0 else (0xFFFFFFFF shl (32 - subnetPrefix))
            val parentMaskInt = if (parentPrefix == 0) 0 else (0xFFFFFFFF shl (32 - parentPrefix))

            return (subnetIpInt and parentMaskInt) == (parentIpInt and parentMaskInt)
        } catch (e: Exception) {
            return false
        }
    }

    /**
     * Convert IPv4 address to integer
     */
    private fun ipToInt(ip: String): Long {
        val parts = ip.split(".")
        if (parts.size != 4) return 0
        return (parts[0].toLongOrNull() ?: 0) * 256 * 256 * 256 +
               (parts[1].toLongOrNull() ?: 0) * 256 * 256 +
               (parts[2].toLongOrNull() ?: 0) * 256 +
               (parts[3].toLongOrNull() ?: 0)
    }

    // Do not mutate global Android kernel settings. Prior releases guessed
    // defaults on disable (including ip_forward=0), breaking unrelated
    // routing and tethering. Without an original snapshot no restore is safe.

    // No verified listener contract exists between the app core and shell.
    // Never redirect traffic or change Android marks to guessed inbound ports.
    suspend fun applyTransparentProxy(): Pair<Boolean, String> =
        (false to PREFLIGHT_REFUSED).also { D.record(D.Source.ROOT, D.Event.ROOT_APPLY, D.Level.WARNING, 0) }

    // No current core contract establishes an app-owned DNS inbound at a
    // known port for both transports and address families. A wildcard socket
    // may belong to another app and is not proof. Never install interception
    // before that contract exists; legacy cleanup remains independently usable.
    @Suppress("UNUSED_PARAMETER")
    private fun applyDnsHijackV6(proxyUidStr: String): Boolean = false

    @Suppress("UNUSED_PARAMETER")
    private fun applyDnsHijackNatMode(proxyUidStr: String): Boolean = false

    @Suppress("UNUSED_PARAMETER")
    private fun applyDnsHijackMangleMode(proxyUidStr: String, dnsPort: Int): Boolean = false

    /**
     * Clear transparent proxy rules - complete cleanup
     */
    private var routeOwnedV4 = false
    private var routeOwnedV6 = false

    private fun clearTransparentProxy(): Boolean {
        if (!isRootAvailable()) return false
        val (c4, rules4) = RootChecker.execute("iptables -t mangle -S")
        val (c6, rules6) = RootChecker.execute("ip6tables -t mangle -S")
        val uid = getAppUid()
        fun body(lines: List<String>, chain: String) =
            lines.filter { it.startsWith("-A $chain ") }.map { it.removePrefix("-A $chain ") }
        val addressReturn = Regex("""-d [0-9a-fA-F.:/]+ -j RETURN""")
        val dnsReturn = Regex("""-p (tcp|udp) -m (tcp|udp) --dport 53 -j RETURN""")
        val protocolMark = Regex("""-p (tcp|udp) -j MARK --set-xmark 0x1/0x1""")
        val socketMark = Regex("""-p (tcp|udp) -m socket --transparent -j MARK --set-xmark 0x1/0x1""")
        fun standardTproxy(rule: String): Boolean {
            if (!rule.startsWith("-i ") && !rule.startsWith("-p ")) return false
            val pattern = Regex("""(?:-i [a-zA-Z0-9._:-]+ -p (?:tcp|udp)|-p (?:tcp|udp) -i [a-zA-Z0-9._:-]+) -j TPROXY (?:--on-port 7892 --on-ip (?:0\.0\.0\.0|::) --tproxy-mark 0x1/0x1|--tproxy-mark 0x1/0x1 --on-port 7892|--on-port 7892 --tproxy-mark 0x1/0x1)""")
            return pattern.matches(rule)
        }
        fun ownsTproxy(lines: List<String>, external: String, local: String, localIP: String, divert: String): Boolean {
            val ext = body(lines, external)
            val loc = body(lines, local)
            return uid > 0 && "-m owner --uid-owner $uid -j RETURN" in loc &&
                ext.any(::standardTproxy) &&
                ext.all { addressReturn.matches(it) || dnsReturn.matches(it) || socketMark.matches(it) ||
                    standardTproxy(it) || it == "-m socket -j RETURN" || it == "-j $localIP" } &&
                loc.all { addressReturn.matches(it) || dnsReturn.matches(it) || protocolMark.matches(it) ||
                    it in setOf("-m owner --uid-owner $uid -j RETURN", "-j CONNMARK --restore-mark",
                        "-m mark --mark 0x1/0x1 -j ACCEPT", "-j CONNMARK --save-mark", "-j $localIP",
                        "-j CONNMARK --restore-mark --nfmask 0xffffffff --ctmask 0xffffffff",
                        "-j CONNMARK --save-mark --nfmask 0xffffffff --ctmask 0xffffffff") } &&
                body(lines, localIP).all(addressReturn::matches) &&
                body(lines, divert).all { it in setOf("-j MARK --set-xmark 0x1/0x1", "-j ACCEPT") }
        }
        fun ownsNat(lines: List<String>): Boolean {
            val ext = body(lines, CHAIN_EXTERNAL)
            val redirect = Regex("""(?:-i [a-zA-Z0-9._:-]+ )?-p tcp -j REDIRECT --to-ports 7892""")
            return uid > 0 && "-m owner --uid-owner $uid -j RETURN" in ext && ext.any(redirect::matches) &&
                ext.all { addressReturn.matches(it) || redirect.matches(it) || it == "-m owner --uid-owner $uid -j RETURN" } &&
                body(lines, CHAIN_LOCAL).isEmpty()
        }
        // This exact legacy UID+listener signature is positive ownership
        // evidence; absence or similarly named foreign chains cannot authorize
        // deletion of Android's shared route table.
        val owns4 = routeOwnedV4 || c4 == 0 && ownsTproxy(rules4.lines().map(String::trim), CHAIN_EXTERNAL, CHAIN_LOCAL, CHAIN_LOCAL_IP, CHAIN_DIVERT)
        val owns6 = routeOwnedV6 || c6 == 0 && ownsTproxy(rules6.lines().map(String::trim), CHAIN_EXTERNAL_V6, CHAIN_LOCAL_V6, CHAIN_LOCAL_IP_V6, CHAIN_DIVERT_V6)
        val cleanup = RootFirewallCleanup
        fun hook(parent: String, target: String, args: String = "") = RootFirewallCleanup.Hook(parent, args, target)
        val v4 = cleanup.cleanup("iptables", "mangle", listOf(CHAIN_EXTERNAL, CHAIN_LOCAL, CHAIN_DIVERT, CHAIN_LOCAL_IP), listOf(
            hook("PREROUTING", CHAIN_EXTERNAL), hook("OUTPUT", CHAIN_LOCAL),
            hook("PREROUTING", CHAIN_DIVERT, "-p tcp -m socket"), hook("PREROUTING", CHAIN_DIVERT, "-p udp -m socket"),
        ), RootChecker::execute) { lines -> ownsTproxy(lines, CHAIN_EXTERNAL, CHAIN_LOCAL, CHAIN_LOCAL_IP, CHAIN_DIVERT) }
        val v6 = cleanup.cleanup("ip6tables", "mangle", listOf(CHAIN_EXTERNAL_V6, CHAIN_LOCAL_V6, CHAIN_DIVERT_V6, CHAIN_LOCAL_IP_V6), listOf(
            hook("PREROUTING", CHAIN_EXTERNAL_V6), hook("OUTPUT", CHAIN_LOCAL_V6),
            hook("PREROUTING", CHAIN_DIVERT_V6, "-p tcp -m socket"), hook("PREROUTING", CHAIN_DIVERT_V6, "-p udp -m socket"),
        ), RootChecker::execute) { lines -> ownsTproxy(lines, CHAIN_EXTERNAL_V6, CHAIN_LOCAL_V6, CHAIN_LOCAL_IP_V6, CHAIN_DIVERT_V6) }
        val nat = cleanup.cleanup("iptables", "nat", listOf(CHAIN_EXTERNAL, CHAIN_LOCAL), listOf(
            hook("OUTPUT", CHAIN_EXTERNAL), hook("PREROUTING", CHAIN_EXTERNAL), hook("OUTPUT", CHAIN_LOCAL),
        ), RootChecker::execute, ::ownsNat)
        val dns = clearDnsHijack()
        // Remove route only after app interception hooks are gone.
        if (owns4) routeOwnedV4 = true
        if (owns6) routeOwnedV6 = true
        val route4 = v4 && dns && clearOwnedRoute("", owns4)
        val route6 = v6 && dns && clearOwnedRoute(" -6", owns6)
        if (route4) routeOwnedV4 = false
        if (route6) routeOwnedV6 = false
        return v4 && v6 && nat && dns && route4 && route6
    }

    private fun clearOwnedRoute(family: String, owned: Boolean): Boolean =
        RootFirewallCleanup.cleanupLegacyRoute("ip$family", owned, RootChecker::execute)

    // Global conntrack marks overlap Android network-selection marks.
    suspend fun applyLockBackground(): Pair<Boolean, String> =
        (false to PREFLIGHT_REFUSED).also { D.record(D.Source.ROOT, D.Event.ROOT_APPLY, D.Level.WARNING, 0) }

    /**
     * Clear lock background rules
     */
    private fun clearLockBackground(): Boolean =
        isRootAvailable() && RootFirewallCleanup.cleanup("iptables", "mangle",
            listOf(CHAIN_LOCK_BG), listOf(RootFirewallCleanup.Hook("OUTPUT", "", CHAIN_LOCK_BG)), RootChecker::execute) { lines ->
                val body = lines.filter { it.startsWith("-A $CHAIN_LOCK_BG ") }
                body.size == 4 &&
                    body.any { it.endsWith("-j CONNMARK --restore-mark") || it.endsWith("-j CONNMARK --restore-mark --nfmask 0xffffffff --ctmask 0xffffffff") } &&
                    body.any { it.endsWith("-m mark ! --mark 0x0 -j RETURN") || it.endsWith("-m mark ! --mark 0x0/0xffffffff -j RETURN") } &&
                    body.any { it.endsWith("-j MARK --set-xmark $MARK_ID") } &&
                    body.any { it.endsWith("-j CONNMARK --save-mark") || it.endsWith("-j CONNMARK --save-mark --nfmask 0xffffffff --ctmask 0xffffffff") }
            }

    /**
     * Apply DNS hijack rules (independent call)
     */
    suspend fun applyDnsHijack(): Pair<Boolean, String> =
        (false to PREFLIGHT_REFUSED).also { D.record(D.Source.ROOT, D.Event.ROOT_APPLY, D.Level.WARNING, 0) } // Never clear potentially shared active DNS chains on enable.

    private fun clearDnsFamily(ipv6: Boolean): Boolean {
        val tool = if (ipv6) "ip6tables" else "iptables"
        val external = if (ipv6) CHAIN_DNS_EXTERNAL_V6 else CHAIN_DNS_EXTERNAL
        val local = if (ipv6) CHAIN_DNS_LOCAL_V6 else CHAIN_DNS_LOCAL
        val uid = getAppUid()
        val hooks = listOf(
            RootFirewallCleanup.Hook("PREROUTING", "", external),
            RootFirewallCleanup.Hook("OUTPUT", "", local),
        )
        var verified = true
        for (table in listOf("nat", "mangle")) {
            val clean = RootFirewallCleanup.cleanup(tool, table, listOf(external, local), hooks, RootChecker::execute) {
                LegacyDnsOwnership.matches(it, ipv6, table, uid)
            }
            if (!clean) verified = false
        }
        return verified
    }

    private fun clearDnsHijack(): Boolean {
        val ipv4 = clearDnsFamily(false)
        val ipv6 = clearDnsFamily(true)
        return ipv4 && ipv6
    }

    /**
     * Clear transparent proxy rules individually
     */
    suspend fun clearTransparentProxyRules(): Boolean = synchronized(mutationLock) { clearTransparentProxy() }.also { D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, if (it) D.Level.INFO else D.Level.WARNING, if (it) 1 else 0) }

    /**
     * Clear lock background rules individually
     */
    suspend fun clearLockBackgroundRules(): Boolean = synchronized(mutationLock) { clearLockBackground() }.also { D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, if (it) D.Level.INFO else D.Level.WARNING, if (it) 1 else 0) }

    /**
     * Clear DNS hijack rules individually
     */
    suspend fun clearDnsHijackRules(): Boolean = synchronized(mutationLock) { clearDnsHijack() }.also { D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, if (it) D.Level.INFO else D.Level.WARNING, if (it) 1 else 0) }

    /**
     * Clear all rules
     */
    suspend fun clearAllRules(): Boolean = synchronized(mutationLock) {
        val transparent = clearTransparentProxy()
        val lock = clearLockBackground()
        (transparent && lock).also { D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, if (it) D.Level.INFO else D.Level.WARNING, if (it) 1 else 0) }
    }

    /** Passive cleanup of exact app-owned rules; never authorize root here. */
    fun cleanupLeftoverRules(): Boolean = synchronized(mutationLock) {
        if (!isRootAvailable()) {
            D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, D.Level.WARNING, 0)
            return@synchronized false
        }
        val transparent = clearTransparentProxy()
        val lock = clearLockBackground()
        (transparent && lock).also { D.record(D.Source.ROOT, D.Event.ROOT_CLEANUP, if (it) D.Level.INFO else D.Level.WARNING, if (it) 1 else 0) }
    }
}
