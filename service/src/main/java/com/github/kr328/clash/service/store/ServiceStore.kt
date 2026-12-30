package com.github.kr328.clash.service.store

import android.content.Context
import com.github.kr328.clash.common.store.Store
import com.github.kr328.clash.common.store.asStoreProvider
import com.github.kr328.clash.service.PreferenceProvider
import com.github.kr328.clash.service.RustVpnStartIssue
import com.github.kr328.clash.service.model.AccessControlMode
import java.util.*

class ServiceStore(context: Context) {
    private val preferences = PreferenceProvider.createSharedPreferencesFromContext(context)
    private val store = Store(preferences.asStoreProvider())

    fun saveAppRouting(mode: AccessControlMode, packages: Set<String>): Boolean =
        preferences.edit()
            .putString("access_control_mode", mode.name)
            .putStringSet("access_control_packages", packages.toSet())
            .commit()


    val needsRustNetworkRepair: Boolean
        get() = RustVpnStartIssue.needsRepair(dnsHijacking, systemProxy, tunStackMode)

    fun repairRustNetwork(): Boolean = preferences.edit()
        .putBoolean("dns_hijacking", true)
        .putBoolean("system_proxy", false)
        .putString("tun_stack_mode", "system")
        .commit()

    var activeProfile: UUID? by store.typedString(
        key = "active_profile",
        from = { if (it.isBlank()) null else UUID.fromString(it) },
        to = { it?.toString() ?: "" }
    )

    var bypassPrivateNetwork: Boolean by store.boolean(
        key = "bypass_private_network",
        defaultValue = true
    )

    var accessControlMode: AccessControlMode by store.enum(
        key = "access_control_mode",
        defaultValue = AccessControlMode.AcceptAll,
        values = AccessControlMode.values()
    )

    var accessControlPackages by store.stringSet(
        key = "access_control_packages",
        defaultValue = emptySet()
    )

    var dnsHijacking by store.boolean(
        key = "dns_hijacking",
        defaultValue = true
    )

    var systemProxy by store.boolean(
        key = "system_proxy",
        // The Rust VpnService does not create an HTTP listener. Honor any
        // explicitly stored preference; never advertise a nonexistent proxy.
        defaultValue = com.github.kr328.clash.service.BuildConfig.CORE_ENGINE != "rust"
    )

    var allowBypass by store.boolean(
        key = "allow_bypass",
        defaultValue = true
    )

    var allowIpv6 by store.boolean(
        key = "allow_ipv6",
        defaultValue = false
    )

    var tunStackMode by store.string(
        key = "tun_stack_mode",
        defaultValue = "system"
    )

    var dynamicNotification by store.boolean(
        key = "dynamic_notification",
        defaultValue = true
    )

    // Persist uncertainty before a privileged mutation; a killed UI must not hide residue.
    var rootCleanupPending by store.stringSet(
        key = "root_cleanup_pending",
        defaultValue = emptySet()
    )

    var rootTransparentProxy by store.boolean(
        key = "root_transparent_proxy",
        defaultValue = false
    )

    var rootLockBackground by store.boolean(
        key = "root_lock_background",
        defaultValue = false
    )

    var rootDnsHijack by store.boolean(
        key = "root_dns_hijack",
        defaultValue = false
    )
}