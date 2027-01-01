package com.github.kr328.clash.core.rust

import android.content.Context
import android.net.ConnectivityManager
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import androidx.annotation.Keep
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.log.TunDiagnosticStage as TS
import com.github.kr328.clash.common.log.traceRustTunNativeAttach
import com.github.kr328.clash.common.log.traceTunOperation
import com.github.kr328.clash.core.ObservedTrafficWindow
import com.github.kr328.clash.core.model.TunnelState
import io.github.madeye.meow.core.MeowCore
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ServerSocket
import java.net.Socket
import java.security.SecureRandom

/** Never serialize, persist, or log a Bearer token. The service is its only consumer. */
internal class RustControllerEndpoint(val port: Int, val token: String) {
    val ranking = ObservedTrafficWindow()
}

/** JNI looks up these methods by exact JVM name on its global reference. */
@Keep
private class RustVpnCallbacks(
    private val vpn: VpnService,
    private val verifyPurposePackage: (Int, String, String) -> String?,
) {
    fun protect(fd: Int): Boolean = try {
        vpn.protect(fd)
    } catch (_: Exception) { false }

    fun connectionOwnerUid(protocol: Int, local: ByteArray, lp: Int, remote: ByteArray, rp: Int): Int {
        if (Build.VERSION.SDK_INT < 29) return -1
        return try {
            val manager = vpn.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            manager.getConnectionOwnerUid(
                protocol,
                InetSocketAddress(InetAddress.getByAddress(local), lp),
                InetSocketAddress(InetAddress.getByAddress(remote), rp),
            )
        } catch (_: Exception) { -1 }
    }

    // Native purpose lookup must never fall through to generic process labels.
    fun purposePackageForUid(uid: Int, profileId: String, revision: String): String? =
        try { verifyPurposePackage(uid, profileId, revision) } catch (_: Exception) { null }

    fun packageForUid(uid: Int): String? = try {
        vpn.packageManager.getPackagesForUid(uid)?.firstOrNull()
    } catch (_: Exception) { null }
}

/**
 * One service process owns one engine. Blocking lifecycle methods must run on a worker.
 * Ready controller != connected VPN: callers publish VPN-ready only after attachTun succeeds.
 * No reference to the Go bridge (including in error handling).
 */
object RustEngineRuntime {
    private val localhost = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
    private val random = SecureRandom()
    private const val MAX_CONFIG = 8 * 1024 * 1024
    @Volatile private var endpoint: RustControllerEndpoint? = null
    private val lifetime = RustNativeLease<ParcelFileDescriptor>()
    private var activeGeoHome: File? = null
    private var tunIpv6: Boolean? = null
    private var lastNetwork: String? = null
    private var dns = emptyList<String>()
    private var dnsObserver: Any? = null
    // Only an explicitly prepared trusted policy can arm a guard. Never retain
    // the credential-bearing prepared YAML or publish a receipt before attach.
    private var purposeStagedDigest: String? = null
    private var purposeSession: PurposeSession? = null
    private val purposeReadback = RustPurposeReadback(::controller)

    private class PurposeSession(
        val endpoint: RustControllerEndpoint,
        val plan: RustPurposePlan,
        val startMode: String,
    ) {
        var verifier: ((Int, String, String, String) -> Boolean)? = null
    }

    internal fun controller(): RustControllerEndpoint? = endpoint

    /** home must be an app-private, per-subscription *runtime* directory, not the user's profile. */
    @Synchronized
    internal fun start(home: File, yaml: String, mode: String = "", ipv6: Boolean = false): RustStartedConfigReceipt {
        check(!lifetime.stopUncertain) { "vpn:rust:runtime" }
        check(!lifetime.ownsNative) { "Rust 内核已启动，请勿重复连接" }
        require(mode in setOf("", "rule", "global", "direct")) { "Rust 内核运行模式无效" }
        require(yaml.isNotBlank() && yaml.length <= MAX_CONFIG) { "Rust 配置为空或过大" }
        RustGeoRuntimeHome.prepare(Global.application.filesDir.resolve("clash"), home)
        val bytes = yaml.toByteArray(Charsets.UTF_8)
        require(bytes.size <= MAX_CONFIG) { "Rust 配置过大" }
        val preparedDigest = RustNodeShares.digestBytes(bytes)

        // Rust reads this conventional filename during startup and retains the parsed configuration.
        // The controller token is never written here. A temp+rename prevents native fallback to a partial file.
        val config = File(home, "config.yaml")
        val temporary = File.createTempFile(".runtime-", ".yaml", home)
        var failure = "无法暂存 Rust 配置，原订阅未修改"
        try {
            temporary.outputStream().use { it.write(bytes) }
            check(temporary.renameTo(config)) { "无法暂存 Rust 配置，原订阅未修改" }
            check(RustNodeShares.digestFile(config) == preparedDigest) { "Rust 配置暂存校验失败" }
            purposeStagedDigest?.let { check(it == preparedDigest) { "Rust 分流暂存配置不一致" } }
            failure = "Rust 内核初始化失败"
            val core = MeowCore
            core.nativeSetHomeDir(home.absolutePath)
            activeGeoHome = home
            core.nativeSetSystemDns(dns.toTypedArray())
            val port = ServerSocket(0, 1, localhost).use { it.localPort }
            val secret = ByteArray(32).also(random::nextBytes).joinToString("") {
                (it.toInt() and 255).toString(16).padStart(2, '0')
            }
            // The pinned FFI must bind synchronously before it accepts this address. A port race
            // fails the start, instead of presenting our credential to an unrelated listener.
            lifetime.beginNative()
            failure = "Rust 内核无法载入配置或开启本地控制端口，请重新连接"
            check(core.nativeStartEngine("127.0.0.1:$port", secret, mode, false, ipv6, false, emptyArray()) == 0) {
                "Rust 内核无法载入配置或开启本地控制端口，请重新连接"
            }
            // The native engine synchronously loaded this private staged file.
            // Recheck its exact bytes before deleting it. The source/profile
            // generation is separately checked by the authorized caller.
            purposeStagedDigest?.let {
                check(RustNodeShares.digestFile(config) == it) { "Rust 分流配置已变更" }
            }
            failure = "Rust 内核本地鉴权失败，请重新连接"
            check(core.nativeIsRunning() && core.nativeApiSecret() == secret) { "Rust 内核本地鉴权未就绪" }
            // The actual engine mode must match the VPN builder; never advertise a family
            // the engine did not enable. This confirms configuration, not public reachability.
            failure = "Rust 内核 IPv6 配置不一致，请重新连接"
            val actualIpv6 = core.nativeTunIpv6()
            check(actualIpv6 == ipv6) { "Rust 内核 IPv6 配置不一致" }
            failure = "Rust 内核本地鉴权失败，请重新连接"
            val candidate = RustControllerEndpoint(port, secret)
            check(status(candidate, false) == 401 && status(candidate, true) == 200) {
                "Rust 内核未能验证本地控制接口"
            }
            tunIpv6 = actualIpv6
            endpoint = candidate
            return RustStartedConfigReceipt(candidate, preparedDigest)
        } catch (e: Throwable) {
            // Foreign error messages may contain complete node URLs and credentials.
            val primary = safeRustLifecyclePrimary(e,
                if (e is LinkageError) "Rust 内核组件未能载入，请检查安装包" else failure)
            failAfterRustCleanup(primary, ::stop)
        } finally {
            // The pinned FFI passes None for the controller config path, loads into
            // owned Rust structs, and deletes config.android-stripped.yaml after parsing.
            // File/remote providers are excluded by the preview compatibility gate.
            // config.yaml here is only our temporary private copy, never the original.
            bytes.fill(0)
            temporary.delete()
            config.delete()
        }
    }

    /** Dormant until the service explicitly passes a trusted compiled policy.
     * Keep the same startup receipt used by ordinary local File node sharing. */
    @Synchronized
    internal fun startWithPurpose(
        home: File, prepared: RustPurposePrepared, mode: String, ipv6: Boolean,
    ): RustStartedConfigReceipt {
        check(!lifetime.stopUncertain) { "vpn:rust:runtime" }
        check(!lifetime.ownsNative && purposeSession == null && purposeStagedDigest == null) {
            "Rust 内核已启动，请勿重复连接"
        }
        require(mode in setOf("rule", "global")) { "Rust 分流运行模式无效" }
        val plan = prepared.plan
        check(plan.apps.isEmpty() || Build.VERSION.SDK_INT >= 29) { "当前设备无法验证应用分流" }
        check(validate(prepared.yaml)) { "Rust 内核未通过分流配置校验，原配置未修改" }
        purposeStagedDigest = plan.runtimeDigest
        try {
            val startup = start(home, prepared.yaml, mode, ipv6)
            check(startup.digest == plan.runtimeDigest && controller() === startup.endpoint) {
                "Rust 分流启动配置不一致"
            }
            val session = PurposeSession(startup.endpoint, plan, mode)
            verifyPurposeEngine(session, mode)
            purposeSession = session
            return startup
        } catch (e: Throwable) {
            failAfterRustCleanup(safeRustLifecyclePrimary(e, "Rust 分流规则未能验证；原配置未修改"), ::stop)
        } finally {
            purposeStagedDigest = null
        }
    }

    private fun verifyPurposeEngine(session: PurposeSession, expectedMode: String? = null): String {
        val ep = session.endpoint
        check(controller() === ep && MeowCore.nativeIsRunning() && MeowCore.nativeApiSecret() == ep.token)
        val actualMode = purposeReadback.verify(ep, session.plan, expectedMode)
        check(controller() === ep && MeowCore.nativeIsRunning() && MeowCore.nativeApiSecret() == ep.token)
        return actualMode
    }

    /** The callback is the existing Android AppPurposeIdentity fence: it
     * revalidates package/signing/UID and VPN scope for this revision. No
     * generic owner lookup/cache is ever substituted for a failed binding. */
    private fun verifiedOwners(
        plan: RustPurposePlan, verify: (Int, String, String, String) -> Boolean,
    ): List<RustPurposeAppBinding> {
        if (Build.VERSION.SDK_INT < 29) return emptyList()
        return plan.apps.filter { binding ->
            try { verify(binding.uid, plan.profileId, plan.revision, binding.packageName) }
            catch (_: Exception) { false }
        }
    }

    /** No disk write or IPC projection here. A retired/other profile receives
     * no receipt; post-attach reads compare the actual active native state.
     * A single changed app identity is absent from verifiedApps (native AND
     * no longer matches it), without misreporting valid siblings. */
    @Synchronized
    internal fun purposeReceipt(profileId: String, revision: String, sourceDigest: String): RustPurposeLoadedReceipt? {
        val session = purposeSession ?: return null
        val plan = session.plan
        val verify = session.verifier ?: return null
        if (lifetime.ownedTun == null || plan.profileId != profileId || plan.revision != revision ||
            plan.sourceDigest != sourceDigest || controller() !== session.endpoint) return null
        try {
            val actualMode = verifyPurposeEngine(session)
            val apps = verifiedOwners(plan, verify)
            return RustPurposeLoadedReceipt(plan.profileId, plan.revision, plan.sourceDigest, plan.runtimeDigest,
                actualMode, plan.targets.mapValues { it.value.fingerprint }, plan.websiteStatus.toList(),
                plan.appStatus.toList(), plan.apps.toList(), apps)
        } catch (e: Throwable) {
            failAfterRustCleanup(safeRustLifecyclePrimary(e, "Rust 分流实时规则不一致，请重新连接"), ::stop)
        }
    }

    /** Validate with the Rust parser, not the Go parser. No raw parser error leaves this process. */
    @Synchronized
    fun validate(yaml: String): Boolean = validateCode(yaml) == 0

    @Synchronized
    internal fun validateCode(yaml: String, coldSystemDns: (() -> List<String>)? = null): Int {
        check(!lifetime.stopUncertain) { "vpn:rust:runtime" }
        if (yaml.isBlank() || yaml.length > MAX_CONFIG || yaml.toByteArray(Charsets.UTF_8).size > MAX_CONFIG) return -2
        return try {
            if (!lifetime.ownsNative) {
                val app = Global.application
                val home = app.noBackupFilesDir.resolve("rust-validation/meow")
                RustGeoRuntimeHome.prepare(app.filesDir.resolve("clash"), home)
                MeowCore.nativeSetHomeDir(home.absolutePath)
                withRustValidationSystemDns(dns, dnsObserver != null, coldSystemDns,
                    { MeowCore.nativeSetSystemDns(it.toTypedArray()) }) {
                    MeowCore.nativeValidateConfig(yaml)
                }
            } else {
                val home = activeGeoHome ?: throw RustGeoUnavailable()
                RustGeoRuntimeHome.verify(home)
                MeowCore.nativeValidateConfig(yaml)
            }
        } catch (_: LinkageError) { throw IllegalStateException("Rust 内核组件未能载入，请检查安装包") }
    }

    // Numeric loopback, no DNS, redirects, proxies, cookies, or HTTP response payload logging.
    private fun status(target: RustControllerEndpoint, authenticated: Boolean): Int =
        Socket(Proxy.NO_PROXY).use { socket ->
            socket.soTimeout = 1800
            socket.connect(InetSocketAddress(localhost, target.port), 1800)
            val auth = if (authenticated) "Authorization: Bearer ${target.token}\r\n" else ""
            socket.getOutputStream().write(
                ("GET /version HTTP/1.1\r\nHost: 127.0.0.1:${target.port}\r\n" +
                    auth + "Connection: close\r\n\r\n").toByteArray(Charsets.US_ASCII)
            )
            val input = socket.getInputStream().buffered()
            val first = StringBuilder()
            while (first.length < 128) {
                val c = input.read()
                if (c == -1 || c == 10) break
                first.append(c.toChar())
            }
            first.toString().split(' ').getOrNull(1)?.toIntOrNull() ?: -1
        }

    /** fd is borrowed: caller closes its descriptor, and this runtime closes only its own dup. */
    @Synchronized
    fun attachTun(vpnService: VpnService, fd: Int,
                  verifyPurposeBinding: (Int, String, String, String) -> Boolean = { _, _, _, _ -> false },
                  verifyPurposePackage: (Int, String, String) -> String? = { _, _, _ -> null }) {
        check(endpoint != null) { "Rust 配置未就绪，请重新连接" }
        check(lifetime.ownedTun == null) { "Rust 隧道已连接" }
        try {
            val purpose = purposeSession
            if (purpose != null) {
                check(purpose.verifier == null && verifiedOwners(purpose.plan, verifyPurposeBinding).size == purpose.plan.apps.size)
                verifyPurposeEngine(purpose, purpose.startMode)
            }
            lifetime.attach({
                traceTunOperation(TS.RUST_DUP_STARTED, TS.RUST_DUP_RETURNED, TS.RUST_DUP_EXCEPTION) {
                    ParcelFileDescriptor.fromFd(fd)
                }
            }) { duplicate ->
                val callbacks = RustVpnCallbacks(vpnService, verifyPurposePackage)
                val result = if (purpose != null && purpose.plan.apps.isNotEmpty()) {
                    val frame = purpose.plan.guardFrame()
                    check(frame.toByteArray(Charsets.UTF_8).size <= 64 * 1024)
                    traceRustTunNativeAttach {
                        MeowCore.nativeStartTunWithPurpose(callbacks, duplicate.fd, 1053, frame)
                    }
                } else traceRustTunNativeAttach {
                    MeowCore.nativeStartTun2Socks(callbacks, duplicate.fd, 1053)
                }
                check(result == 0) { "Rust 隧道未能启动，请重新连接" }
            }
            if (purpose != null) {
                // Still under the existing synchronized lifecycle/profile-edit
                // gate, before ConfigurationModule publishes service ready.
                verifyPurposeEngine(purpose, purpose.startMode)
                check(verifiedOwners(purpose.plan, verifyPurposeBinding).size == purpose.plan.apps.size)
                purpose.verifier = verifyPurposeBinding
            }
        } catch (e: Throwable) {
            failAfterRustCleanup(safeRustLifecyclePrimary(e, "Rust 隧道未能启动，请重新连接"), ::stop)
        }
    }

    @Synchronized
    fun stop() {
        purposeSession = null
        purposeStagedDigest = null
        endpoint = null
        tunIpv6 = null
        activeGeoHome = null
        lastNetwork = null
        // Native owns a separate dup across its bounded tasks. Only close our
        // Android dup; never clear unconfirmed native ownership or retry close.
        fun stopLease() = lifetime.stop {
            MeowCore.nativeStopEngine()
            check(!MeowCore.nativeIsRunning() && MeowCore.nativeApiSecret() == "") { "vpn:rust:runtime" }
        }
        try { RustControl.invalidate() }
        catch (e: Throwable) { failAfterRustCleanup(safeRustLifecyclePrimary(e, "vpn:rust:runtime"), ::stopLease) }
        stopLease()
    }

    /** Serialize mode writes with the actual purpose readback/attach gates.
     * A normal Rule/Global toggle cannot race the same controller observation;
     * no mode write is made against a candidate not yet attached. */
    @Synchronized
    internal fun setModeIfRunning(mode: TunnelState.Mode) {
        if (!isRunning()) return
        check(purposeSession?.let { it.verifier != null } != false) { "Rust 分流配置尚未就绪" }
        RustControl.setMode(mode)
    }

    @Synchronized fun configuredTunIpv6(): Boolean? = if (endpoint != null) tunIpv6 else null

    @Synchronized fun isRunning(): Boolean = endpoint != null && MeowCore.nativeIsRunning()
    @Synchronized fun trafficTotals(): Pair<Long, Long> = if (endpoint == null) 0L to 0L else
        MeowCore.nativeGetUploadTraffic() to MeowCore.nativeGetDownloadTraffic()
    fun version(): String = MeowCore.nativeVersion()

    @Synchronized fun claimSystemDnsObserver(owner: Any) {
        if (dnsObserver !== owner) {
            dnsObserver = owner
            setSystemDns(emptyList())
        }
    }

    @Synchronized fun releaseSystemDnsObserver(owner: Any) {
        if (dnsObserver !== owner) return
        dnsObserver = null
        setSystemDns(emptyList())
    }

    /** Call with literal DHCP server addresses from LinkProperties, never a subscription host. */
    @Synchronized fun setSystemDns(servers: List<String>) {
        val current = servers.toList()
        if (current == dns) return
        dns = current
        if (lifetime.canUseNative) MeowCore.nativeSetSystemDns(current.toTypedArray())
    }

    /** Label is an opaque transport/network ID, not the SSID or the user's network name. */
    @Synchronized fun networkChanged(label: String) {
        if (label == lastNetwork) return
        lastNetwork = label
        if (!lifetime.canUseNative) return
        // The controller survives a physical handoff. Retire both measurements
        // from the old path and any started while native sockets were resetting.
        RustControl.invalidateMeasurements()
        try {
            MeowCore.nativeResetOutbound("Network changed")
        } finally {
            RustControl.invalidateMeasurements()
        }
    }
}
