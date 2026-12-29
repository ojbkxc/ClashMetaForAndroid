package com.github.kr328.clash.service

/** Applied TUN family policy, not evidence of IPv6 internet access. */
internal data class VpnIpv6Plan private constructor(
    val enabled: Boolean,
    val advertiseIpv6Dns: Boolean,
) {
    companion object {
        fun create(enabled: Boolean, rust: Boolean): VpnIpv6Plan =
            // Meow's Android in-TUN DNS listener intercepts IPv4 UDP/53.
            // AAAA answers can be returned over that IPv4 DNS transport.
            VpnIpv6Plan(enabled, enabled && !rust)
    }
}
