package com.github.kr328.clash.service.route

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.VpnService
import android.os.Build
import android.os.Process
import android.os.UserHandle
import androidx.annotation.RequiresApi
import com.github.kr328.clash.common.compat.registerReceiverCompat
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.service.store.ServiceStore
import java.net.InetSocketAddress
import java.util.concurrent.Semaphore

/**
 * Android-only host identity boundary. A name in a subscription, process label,
 * a stale UID, or a shared UID is not an app binding. Only active VPN owner
 * receipts from ConnectivityManager, checked against the current signer set
 * and exact singleton installed package, may enter the dedicated rule path.
 */
internal object AppPurposeIdentity {
    private const val MAX_BINDINGS = 128
    private val fence = AppPurposeFence()
    private val permits = Semaphore(6)
    private var observedVpn: VpnService? = null
    private var receiver: BroadcastReceiver? = null

    @RequiresApi(29)
    private class AndroidSource(private val context: Context) : AppIdentitySource {
        private val pm = context.packageManager
        override fun eligibleUid(uid: Int): Boolean = uid > 0 && uid != Process.myUid() &&
            Process.isApplicationUid(uid) && UserHandle.getUserHandleForUid(uid) == Process.myUserHandle()

        override fun exactPackage(name: String): AppIdentityRecord? {
            val info = pm.getPackageInfo(name, PackageManager.GET_SIGNING_CERTIFICATES)
            val app = info.applicationInfo ?: return null
            return AppIdentityRecord(
                info.packageName, app.uid, info.sharedUserId,
                app.flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) != 0,
                app.flags and ApplicationInfo.FLAG_INSTALLED != 0, app.enabled,
                info.signingInfo?.apkContentsSigners?.map { it.toByteArray() },
            )
        }

        override fun packagesForUid(uid: Int): List<String>? = pm.getPackagesForUid(uid)?.toList()
    }

    fun resolve(context: Context, packageName: String): VerifiedAppIdentity? {
        if (Build.VERSION.SDK_INT < 29 || packageName == context.packageName) return null
        return try { AppIdentityVerifier.resolve(AndroidSource(context), packageName) }
        catch (_: Exception) { null }
    }

    fun isInVpnScope(context: Context, packageName: String): Boolean {
        if (!AppIdentityVerifier.validPackage(packageName) || packageName == context.packageName) return false
        return try {
            val store = ServiceStore(context)
            when (store.accessControlMode) {
                AccessControlMode.AcceptAll -> true
                AccessControlMode.AcceptSelected -> packageName in store.accessControlPackages
                AccessControlMode.DenySelected -> packageName !in store.accessControlPackages
            }
        } catch (_: Exception) { false }
    }

    /** No cache of a successful package verification survives a packet-time
     * read. Observe package changes only to revoke live bindings, never to
     * silently recreate them. Receiver failure leaves app matching unavailable. */
    @Synchronized fun bindVpn(vpn: VpnService) {
        if (observedVpn === vpn && receiver != null) return
        observedVpn?.let(::unbindVpn)
        if (Build.VERSION.SDK_INT < 29) return
        val changes = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (intent?.action !in setOf(Intent.ACTION_PACKAGE_ADDED, Intent.ACTION_PACKAGE_REMOVED,
                        Intent.ACTION_PACKAGE_CHANGED, Intent.ACTION_PACKAGE_REPLACED, Intent.ACTION_PACKAGE_FULLY_REMOVED)) return
                val uid = intent?.getIntExtra(Intent.EXTRA_UID, -1)?.takeIf { it > 0 }
                fence.invalidatePackage(vpn, intent?.data?.schemeSpecificPart, uid)
            }
        }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_PACKAGE_ADDED)
            addAction(Intent.ACTION_PACKAGE_REMOVED)
            addAction(Intent.ACTION_PACKAGE_CHANGED)
            addAction(Intent.ACTION_PACKAGE_REPLACED)
            addAction(Intent.ACTION_PACKAGE_FULLY_REMOVED)
            addDataScheme("package")
        }
        try {
            vpn.registerReceiverCompat(changes, filter)
            observedVpn = vpn
            receiver = changes
            fence.bind(vpn)
        } catch (_: Exception) {
            // Never expose a partially-observed binding.
            fence.unbind(vpn)
        }
    }

    @Synchronized fun unbindVpn(vpn: VpnService) {
        fence.unbind(vpn)
        if (observedVpn !== vpn) return
        val previous = receiver
        receiver = null
        observedVpn = null
        if (previous != null) try { vpn.unregisterReceiver(previous) } catch (_: Exception) { }
    }

    fun hasLiveVpn(): Boolean = fence.hasLiveOwner()

    fun invalidate() = fence.invalidate()

    fun isPublished(profileId: String, revision: String, identity: VerifiedAppIdentity): Boolean =
        fence.isPublished(profileId, revision, identity)

    /** Called under the host profile-edit lock. Re-resolve each app rather
     * than accepting an identity preview as a durable authorization.
     * Invalid siblings omitted; no stale candidate survives load failure. */
    fun install(context: Context, profileId: String, revision: String,
                identities: List<VerifiedAppIdentity>): Set<String> {
        val stage = fence.beginInstall()
        if (stage.owner == null || profileId.length !in 1..128 || revision.length !in 1..128 ||
            identities.size > MAX_BINDINGS) return emptySet()
        val verified = identities.filter {
            isInVpnScope(context, it.packageName) && resolve(context, it.packageName) == it
        }
        return fence.publish(stage, profileId, revision, verified)
    }

    private fun verify(vpn: VpnService, state: AppPurposeFence.State, uid: Int): String? {
        // Avoid PackageManager work for an unrelated flow. The one actual
        // owner UID lookup (Go) or the existing retained UID result (Rust)
        // is used solely as an index to the targeted app binding.
        val expected = state.policy?.byUid?.get(uid) ?: return null
        if (!fence.isCurrent(state)) return null
        // Scope was verified at install; a real socket owner receipt can only
        // come from the active VPN. Do not read cross-process preferences or
        // wait for profile-edit locks in a native rule evaluation.
        val actual = resolve(vpn, expected.packageName)
        if (actual != expected) {
            fence.revokeIfCurrent(state, uid)
            return null
        }
        return actual?.packageName?.takeIf { fence.isCurrent(state) }
    }

    fun verifiedOwnerUid(
        vpn: VpnService, protocol: Int, source: InetSocketAddress, target: InetSocketAddress,
        profileId: String, revision: String,
        lookupOwner: () -> Int,
    ): Int {
        if (Build.VERSION.SDK_INT < 29 || protocol !in setOf(6, 17) ||
            source.isUnresolved || target.isUnresolved || source.port == 0 || target.port == 0) return -1
        val state = fence.snapshot(vpn, profileId, revision) ?: return -1
        if (!permits.tryAcquire()) return -1
        try {
            if (!fence.isCurrent(state)) return -1
            val uid = lookupOwner()
            return uid.takeIf { verify(vpn, state, uid) != null } ?: -1
        } catch (_: Exception) { return -1 }
        finally { permits.release() }
    }

    /** Configuration-only receipt, not a socket owner lookup. Verify that
     * this exact published binding still has a unique installed identity
     * and is in the VPN scope before/after native attach (and on UI readback).
     * No synthetic flow UID is sent to the packet-time callback. */
    fun verifyPublishedBinding(vpn: VpnService, uid: Int, profileId: String,
                               revision: String, packageName: String): Boolean {
        if (Build.VERSION.SDK_INT < 29) return false
        val state = fence.snapshot(vpn, profileId, revision) ?: return false
        if (state.policy?.byUid?.get(uid)?.packageName != packageName || !permits.tryAcquire()) return false
        return try {
            if (!isInVpnScope(vpn, packageName)) {
                fence.revokeIfCurrent(state, uid)
                false
            } else verify(vpn, state, uid) == packageName
        } catch (_: Exception) { false }
        finally { permits.release() }
    }

    /** Called only with a real ConnectionOwnerUid receipt from the Rust VPN
     * adapter. The Rust rule path must not fall back to the generic process
     * name if this guard returns null for a candidate app. */
    fun packageForVerifiedUid(vpn: VpnService, uid: Int, profileId: String, revision: String): String? {
        val state = fence.snapshot(vpn, profileId, revision) ?: return null
        if (state.policy?.byUid?.containsKey(uid) != true || !permits.tryAcquire()) return null
        return try { verify(vpn, state, uid) } finally { permits.release() }
    }
}
