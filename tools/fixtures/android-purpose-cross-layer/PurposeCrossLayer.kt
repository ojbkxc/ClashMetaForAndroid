package com.github.kr328.clash.core.rust

import com.github.kr328.clash.service.route.AppIdentityRecord
import com.github.kr328.clash.service.route.AppIdentitySource
import com.github.kr328.clash.service.route.AppIdentityVerifier
import com.github.kr328.clash.service.route.AppPurposeFence
import io.github.madeye.meow.core.MeowCore
import kotlinx.serialization.json.*
import java.net.InetAddress
import java.net.ServerSocket
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardOpenOption.CREATE_NEW
import java.security.SecureRandom

private const val PROFILE = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
private const val REVISION = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
private const val SOURCE_SHA = "9563ec925877ae826c5a6bc038a0233ac6509c47a473d0e9a81b144a0a2d9feb"
private const val TEST = "76af0357a5219291228fa8f4b1af7483f26cfb22d10eeecd01f9cdfd5e0c411c"
private const val ROUTES = "92cbcf95269d56aedc419810d00ffe4e32295aa1a5cbbca61b19a24d9a469a2c"
private const val ALPHA = "com.example.alpha"
private const val BETA = "com.example.beta"

private class SyntheticPackages : AppIdentitySource {
    val records = mutableMapOf(
        ALPHA to AppIdentityRecord(ALPHA, 10041, null, false, true, true, listOf(byteArrayOf(1))),
        BETA to AppIdentityRecord(BETA, 10042, null, false, true, true, listOf(byteArrayOf(2))),
    )
    val packages = mutableMapOf(10041 to listOf(ALPHA), 10042 to listOf(BETA))
    override fun eligibleUid(uid: Int) = uid in 10041..10042
    override fun exactPackage(name: String) = records[name]
    override fun packagesForUid(uid: Int) = packages[uid]
}

private fun phase(stage: String) = println("ANDROID_PURPOSE_PHASE:$stage")

fun main(args: Array<String>) {
    require(args.size == 4)
    phase("JVM")
    // The runner stages a fixed synthetic Go-oracle source, not installed app data.
    val lib = Path.of(args[0]).toAbsolutePath()
    val primaryFile = Path.of(args[1])
    val home = Path.of(args[2])
    val output = Path.of(args[3])
    val primary = Files.readAllBytes(primaryFile)
    check(RustNodeShares.digestBytes(primary) == SOURCE_SHA)
    val source = SyntheticPackages()
    val alpha = checkNotNull(AppIdentityVerifier.resolve(source, ALPHA))
    val beta = checkNotNull(AppIdentityVerifier.resolve(source, BETA))
    check(AppIdentityVerifier.resolve(source, "com.example.unknown") == null)
    val fence = AppPurposeFence()
    val owner = Any()
    fence.bind(owner)
    val stage = fence.beginInstall()
    check(fence.publish(stage, PROFILE, REVISION, listOf(alpha, beta)) == setOf(ALPHA, BETA))
    phase("SOURCE_IDENTITY")

    val apps = listOf(
        RustPurposeAppBinding(alpha.packageName, alpha.uid, "Test", TEST),
        RustPurposeAppBinding(beta.packageName, beta.uid, "Routes", ROUTES),
    )
    val websites = RustPurposeWebsites(
        listOf(RustPurposeWebsites.Row("website:site.example.org", "Routes", ROUTES)),
        listOf(RustPurposeWebsites.Domain(0, "site.example.org")),
    )
    val request = buildJsonObject {
        put("profileId", PROFILE); put("revision", REVISION); put("sourceDigest", SOURCE_SHA)
        putJsonArray("websites") {
            addJsonObject { put("purpose", "website:site.example.org"); put("group", "Routes"); put("fingerprint", ROUTES) }
        }
        putJsonArray("apps") {
            apps.forEach { app ->
                addJsonObject { put("packageName", app.packageName); put("uid", app.uid)
                    put("target", app.target); put("fingerprint", app.fingerprint) }
            }
        }
    }
    System.load(lib.toString())
    phase("LIBRARY")
    val native = MeowCore()
    native.nativeInit()
    phase("INIT")
    val bytes = checkNotNull(native.nativeProfile(7, primary, request.toString().toByteArray()))
    phase("JNI_COMPOSE")
    val wire = bytes.toString(Charsets.UTF_8)
    val prepared = RustPurposePrepared.decode(wire, PROFILE, REVISION, SOURCE_SHA, apps, websites)
    val plan = prepared.plan
    check(plan.apps == apps && plan.appStatus == listOf("prepared", "prepared") &&
        plan.websiteStatus == listOf("prepared"))
    check(plan.rules.map { it.type } == listOf("DomainSuffix", "Domain", "AND", "AND", "Match"))
    check(plan.rules.map { it.proxy } == listOf("Routes", "Routes", "Test", "Routes", "REJECT"))
    phase("DECODE")

    // Compiler also rejects an erroneously passed duplicate/shared UID without
    // manufacturing any rule. The host identity gate remains the first line.
    val dupRequest = JsonObject(request + ("apps" to JsonArray(listOf(
        request["apps"]!!.jsonArray[0],
        JsonObject(request["apps"]!!.jsonArray[1].jsonObject + ("uid" to JsonPrimitive(alpha.uid))),
    ))))
    val duplicate = Json.parseToJsonElement(checkNotNull(native.nativeProfile(
        7, primary, dupRequest.toString().toByteArray())).toString(Charsets.UTF_8)).jsonObject
    check(duplicate["appStatus"]!!.jsonArray.map { it.jsonPrimitive.content } ==
        listOf("identity_unverified", "identity_unverified"))
    check(duplicate["appliedApps"]!!.jsonArray.isEmpty())
    check(duplicate["expected"]!!.jsonArray.none { it.jsonObject["type"] == JsonPrimitive("AND") })
    phase("DUPLICATE_UID")

    Files.createDirectory(home)
    native.nativeSetHomeDir(home.toString())
    native.nativeSetSystemDns(emptyArray())
    phase("HOME")
    check(native.nativeValidateConfig(prepared.yaml) == 0)
    phase("VALIDATE")
    val staged = home.resolve("config.yaml")
    Files.writeString(staged, prepared.yaml, CREATE_NEW)
    phase("STAGED")
    val port = ServerSocket(0, 1, InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))).use { it.localPort }
    val token = ByteArray(32).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it.toInt() and 255) }
    val endpoint = RustControllerEndpoint(port, token)
    var active: RustControllerEndpoint? = null
    val readback = RustPurposeReadback { active }
    var mode = ""
    try {
        check(native.nativeStartEngine("127.0.0.1:$port", token, "rule", false, false, false, emptyArray()) == 0)
        check(native.nativeIsRunning() && native.nativeApiSecret() == token)
        phase("ENGINE_START")
        active = endpoint
        mode = readback.verify(endpoint, plan, "rule")
        check(mode == "rule")
        phase("RULE_READBACK")
        // Actual controller response must reject a wrong expected target, not a
        // constructed API response. Nothing is applied to the real device.
        val wrong = RustPurposePlan(plan.profileId, plan.revision, plan.sourceDigest,
            plan.runtimeDigest, plan.mode, plan.rules.mapIndexed { i, row ->
                if (i == 2) row.copy(proxy = "REJECT") else row
            }, plan.targets, plan.websiteStatus, plan.appStatus, plan.apps)
        check(runCatching { readback.verify(endpoint, wrong, "rule") }.exceptionOrNull()
            is RustControlException)
        phase("WRONG_TARGET_REJECTED")
        val http = RustControlHttp { active }
        http.request(endpoint, "PATCH", "/configs", buildJsonObject { put("mode", "global") })
        check(readback.verify(endpoint, plan, "global") == "global")
        phase("GLOBAL_READBACK")
        http.request(endpoint, "PATCH", "/configs", buildJsonObject { put("mode", "rule") })
        check(readback.verify(endpoint, plan, "rule") == "rule")
        phase("RULE_RESTORED")
    } finally {
        active = null
        native.nativeStopEngine()
        check(!native.nativeIsRunning() && native.nativeApiSecret().isEmpty())
        check(runCatching { readback.verify(endpoint, plan) }.exceptionOrNull() is RustControlException)
        Files.deleteIfExists(staged)
        native.nativeSetHomeDir("")
    }
    phase("STOPPED")

    // Actual host identity verifier + fence. The labels below simulate the
    // documented Android callback's return, NOT a real connectionOwnerUid.
    val old = checkNotNull(fence.snapshot(owner, PROFILE, REVISION))
    val scenarios = buildJsonArray {
        fun row(name: String, uid: Int?, verified: String?, host: String, expected: String,
                generic: String = "") = addJsonObject {
            put("case", name); put("uid", uid?.let(::JsonPrimitive) ?: JsonNull)
            put("verifiedPackage", verified?.let(::JsonPrimitive) ?: JsonNull)
            put("genericPackage", generic); put("host", host); put("expected", expected)
        }
        check(fence.isPublished(PROFILE, REVISION, alpha))
        row("alpha", alpha.uid, alpha.packageName, "other.example.org", "Test")
        row("beta", beta.uid, beta.packageName, "other.example.org", "Routes")
        row("authored_before_app", alpha.uid, alpha.packageName, "node.example.invalid", "Routes")
        row("website_before_app", alpha.uid, alpha.packageName, "site.example.org", "Routes")
        row("unknown_uid", 10099, null, "other.example.org", "REJECT", ALPHA)
        row("unknown_owner", null, null, "other.example.org", "REJECT", ALPHA)
        // Shared UID: refuse identity, invalidate the observed binding; no
        // generic process cache may resurrect it. Keep valid sibling.
        source.packages[alpha.uid] = listOf(ALPHA, "com.example.shared")
        check(AppIdentityVerifier.resolve(source, ALPHA) == null)
        fence.revokeIfCurrent(old, alpha.uid)
        check(!fence.isPublished(PROFILE, REVISION, alpha) && fence.isPublished(PROFILE, REVISION, beta))
        row("shared_uid", alpha.uid, null, "other.example.org", "REJECT", ALPHA)
        row("sibling_after_revoke", beta.uid, beta.packageName, "other.example.org", "Routes")
        row("wrong_package", alpha.uid, "com.example.shared", "other.example.org", "REJECT", ALPHA)
        // Package update/uninstall or changed signer and a retired owner must
        // never silently recreate live binding authorization.
        fence.invalidatePackage(owner, BETA, beta.uid)
        check(!fence.isPublished(PROFILE, REVISION, beta))
        source.records[BETA] = source.records.getValue(BETA).copy(signingCertificates = listOf(byteArrayOf(3)))
        check(AppIdentityVerifier.resolve(source, BETA) != beta)
        row("changed_signer", beta.uid, null, "other.example.org", "REJECT", BETA)
        fence.unbind(owner)
        check(fence.snapshot(owner, PROFILE, REVISION) == null)
        check(fence.publish(stage, PROFILE, REVISION, listOf(alpha, beta)).isEmpty())
        row("revoked_owner", alpha.uid, null, "other.example.org", "REJECT", ALPHA)
    }
    phase("IDENTITY_MATRIX")
    val receipt = buildJsonObject {
        put("wire", Json.parseToJsonElement(wire)); put("guard", plan.guardFrame())
        put("modeReadback", mode); put("scenarios", scenarios)
    }
    check(Files.readAllBytes(primaryFile).contentEquals(primary))
    Files.writeString(output, receipt.toString(), CREATE_NEW)
    bytes.fill(0)
    phase("RECEIPT")
    println("ANDROID_PURPOSE_HOST_JNI_AND_TYPED_READBACK_OK: synthetic only; no TUN")
}
