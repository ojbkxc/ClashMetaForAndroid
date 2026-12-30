package com.github.kr328.clash.service.route

import android.content.Context
import android.util.AtomicFile
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.rust.RustPurposeAppBinding
import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import com.github.kr328.clash.service.util.sendProfileChanged
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.*
import java.io.File
import java.io.FileNotFoundException
import java.security.MessageDigest
import java.util.UUID

/** Every storage/load operation is owned by the existing ProfileProcessor.edit
 * transaction. Runtime guard revision is unique for EACH load, unlike saved revision. */
internal object LocalAppRoutes {
    private val engine get() = if (Clash.isRust) "rust" else "go"
    private fun file(context: Context, id: UUID, engine: String = this.engine) =
        AtomicFile(File(context.filesDir, if (engine == "rust") "rust-local-app-route-policies/$id.json"
            else "local-app-route-policies/$id.json"))

    private fun read(context: Context, id: UUID, engine: String = this.engine): LocalAppPolicy {
        val file = file(context, id, engine)
        val data = try {
            file.openRead().use { input ->
                val buffer = ByteArray(LocalAppPolicy.MAX_BYTES + 1)
                var offset = 0
                while (offset < buffer.size) {
                    val n = input.read(buffer, offset, buffer.size - offset)
                    if (n < 0) break
                    offset += n
                }
                require(offset <= LocalAppPolicy.MAX_BYTES)
                buffer.copyOf(offset)
            }
        } catch (missing: FileNotFoundException) {
            if (file.baseFile.exists() || File(file.baseFile.path + ".bak").exists()) throw missing
            // A missing Rust file projects old rows as stale, not authorized Rust
            // bindings. Explicit edit/reset alone writes the isolated Rust file.
            return if (engine == "rust") RustLocalPolicyService.projectApps(read(context, id, "go"))
                else LocalAppPolicy.empty(id)
        }
        return LocalAppPolicyCodec.decode(id, data, engine)
    }

    private fun write(context: Context, id: UUID, value: LocalAppPolicy) {
        val file = file(context, id)
        val parent = requireNotNull(file.baseFile.parentFile)
        if (!parent.isDirectory) parent.mkdirs()
        check(parent.isDirectory)
        val bytes = LocalAppPolicyCodec.encode(id, value, engine)
        val out = file.startWrite()
        try {
            out.write(bytes)
            file.finishWrite(out)
        } catch (failure: Exception) {
            file.failWrite(out)
            throw failure
        }
        check(read(context, id) == value)
    }

    fun delete(context: Context, id: UUID) {
        // Never delete the other engine's bindings.
        file(context, id).delete()
    }

    private fun ByteArray.hex() = joinToString("") { "%02x".format(it.toInt() and 255) }
    private data class Input(val id: UUID, val source: String, val generation: String, val policy: LocalAppPolicy)
    private fun input(context: Context, profile: Imported): Input {
        val source = MessageDigest.getInstance("SHA-256")
            .digest("${profile.type.name}\u0000${profile.source}".toByteArray(Charsets.UTF_8)).hex()
        if (Clash.isRust) return Input(profile.uuid, source, LocalPurposePolicy.bindGeneration(source,
            LocalPurposeRoutes.configDigest(context, profile.uuid)), read(context, profile.uuid))
        val digest = MessageDigest.getInstance("SHA-256")
        context.importedDir.resolve(profile.uuid.toString()).resolve("config.yaml").inputStream().use { stream ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val n = stream.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
            }
        }
        return Input(profile.uuid, source, LocalPurposePolicy.bindGeneration(source, digest.digest().hex()),
            read(context, profile.uuid))
    }

    internal data class Plan(
        val profileId: String,
        val configGeneration: String,
        val policyRevision: String,
        val runtimeRevision: String,
        val attempted: List<LocalAppRuntimeBinding>,
    ) {
        fun payload(): JsonObject = buildJsonObject {
            put("revision", runtimeRevision)
            putJsonArray("routes") {
                attempted.forEach { route ->
                    addJsonObject {
                        put("packageName", route.binding.packageName)
                        put("uid", route.uid)
                        put("group", route.binding.group)
                        put("fingerprint", route.binding.fingerprint)
                    }
                }
            }
        }
    }

    @Volatile private var loaded: Plan? = null


    fun invalidate() {
        loaded = null
        AppPurposeIdentity.invalidate()
    }

    /** An invalid app record cannot invalidate a previously valid website
     * subscription. Bad or missing package identity is skipped per binding. */
    fun prepare(context: Context, id: UUID, source: String, generation: String,
                runtimeRevision: String = UUID.randomUUID().toString()): Plan? {
        val unwiredRust = Clash.isRust && !Clash.rustPurposeWiringEnabled
        invalidate()
        val current = try { read(context, id) } catch (error: Exception) {
            if (Clash.isRust) throw IllegalStateException("Rust 应用分流设置无法读取，原配置未修改")
            return null
        }
        if (unwiredRust) {
            // Keep the existing website-equivalent fail-closed admission:
            // missing Rust policies may project Go intent; do not start a
            // Rust tunnel while a same-source app rule would be ignored.
            current.requireUnwiredRustCompatible(source)
            return null
        }
        val candidates = current.routes.mapNotNull { binding ->
            if (binding.source != source || (Clash.isRust && binding.fingerprint == RustLocalPolicyService.STALE))
                return@mapNotNull null
            val identity = runCatching { AppPurposeIdentity.resolve(context, binding.packageName) }.getOrNull()
                ?: return@mapNotNull null
            if (identity.signingSha256 != binding.signingSha256 ||
                !runCatching { AppPurposeIdentity.isInVpnScope(context, binding.packageName) }.getOrDefault(false))
                return@mapNotNull null
            binding to identity
        }
        // Never truncate a Rust candidate to its smaller verified capacity.
        if (Clash.isRust) check(candidates.size <= RustLocalPolicyService.MAX_APPS) {
            "Rust 应用分流最多 64 个有效应用；原设置未修改"
        }
        // Install verifies candidates AGAIN under the new unique runtime guard.
        val verified = try {
            AppPurposeIdentity.install(context, id.toString(), runtimeRevision, candidates.map { it.second })
        } catch (_: Exception) {
            AppPurposeIdentity.invalidate()
            emptySet()
        }
        return Plan(id.toString(), generation, current.revision, runtimeRevision,
            candidates.filter { it.second.packageName in verified }.map { LocalAppRuntimeBinding(it.first, it.second.uid) })
    }

    fun markLoaded(plan: Plan?) { loaded = plan }

    private suspend fun active(context: Context): Input? {
        val id = ServiceStore(context).activeProfile ?: return null
        return ImportedDao().queryByUUID(id)?.let { input(context, it) }
    }

    private fun receipt(input: Input): JsonObject? {
        if (Clash.isRust || !LocalPurposeRoutes.isLoadedProfile(input.id)) return null
        return runCatching {
            Json.parseToJsonElement(Clash.queryPurposeRoutes()).jsonObject
                .takeIf { it["profileId"]?.jsonPrimitive?.content == input.id.toString() }
        }.getOrNull()
    }

    private fun activeRuleMode(input: Input): Boolean =
        !Clash.isRust && LocalPurposeRoutes.isLoadedProfile(input.id) &&
            runCatching { Clash.queryTunnelState().mode == TunnelState.Mode.Rule }.getOrDefault(false)

    private data class Observation(
        val input: Input,
        val current: Plan?,
        val rulesActive: Boolean,
        val receiptVerified: Boolean,
        val targets: Map<String, String>,
        val rows: Map<String, String>,
    )

    private fun observeRust(context: Context, input: Input): Observation {
        if (!Clash.rustPurposeWiringEnabled) return Observation(input, null, false, false, emptyMap(), emptyMap())
        val current = loaded?.takeIf {
            it.profileId == input.id.toString() && it.configGeneration == input.generation &&
                it.policyRevision == input.policy.revision
        }
        val live = current?.let { LocalPurposeRoutes.rustReceipt(context, input.id, input.generation, it.runtimeRevision) }
        val mode = live?.mode == "rule"
        val requested = current?.attempted.orEmpty().map {
            RustPurposeAppBinding(it.binding.packageName, it.uid, it.binding.group, it.binding.fingerprint)
        }
        val rows = input.policy.routes.associate { binding ->
            val identity = resolveCurrentIdentity(context, binding.packageName)
            val inScope = runCatching { AppPurposeIdentity.isInVpnScope(context, binding.packageName) }.getOrDefault(false)
            val index = requested.indexOfFirst { it.packageName == binding.packageName }
            val status = when {
                binding.source != input.source || binding.fingerprint == RustLocalPolicyService.STALE ||
                    identity?.signingSha256 != binding.signingSha256 -> "invalid"
                !inScope -> "inactive"
                live == null -> "pending"
                !mode -> "inactive"
                index !in requested.indices || requested[index].uid != identity.uid -> "invalid"
                else -> RustLocalPolicyService.appStatus(live, requested, index)
            }
            binding.packageName to status
        }
        val fingerprints = if (mode && AppPurposeIdentity.hasLiveVpn() && android.os.Build.VERSION.SDK_INT >= 29)
            live?.sourceTargetFingerprints.orEmpty().filterKeys { LocalAppPolicy.validGroup(it) } else emptyMap()
        return Observation(input, current, mode, live != null, fingerprints, rows)
    }

    private fun resolveCurrentIdentity(context: Context, packageName: String) =
        runCatching { AppPurposeIdentity.resolve(context, packageName) }.getOrNull()

    private fun observe(context: Context, input: Input): Observation {
        if (Clash.isRust) return observeRust(context, input)
        val current = loaded?.takeIf {
            it.profileId == input.id.toString() && it.configGeneration == input.generation &&
                it.policyRevision == input.policy.revision
        }
        val mode = activeRuleMode(input)
        val receipt = if (current == null) null else receipt(input)
        val attempts = current?.attempted.orEmpty().associateBy { it.binding.packageName }
        val receipts = current?.let { verifyLocalAppReceipt(it.runtimeRevision, it.attempted, receipt) }
        val verified = receipts != null
        // A catalog alone is not proof of an app-rule-capable live Android
        // tunnel. Old binaries/missing capability are fail closed for edits,
        // while existing applied bindings can still be verified and restored.
        val liveFingerprints = if (verified && mode) LocalPurposeRoutes.groupFingerprints(receipt) else emptyMap()
        // A native TUN callback alone cannot establish that the Android
        // identity observer registered successfully for this VPN session.
        val canEdit = AppPurposeIdentity.hasLiveVpn() &&
            receipt?.get("appPolicy")?.let { it as? JsonObject }?.get("canEdit") == JsonPrimitive(true)
        val targets = if (canEdit) liveFingerprints else emptyMap()
        val statuses = input.policy.routes.associate { binding ->
            val identity = runCatching { AppPurposeIdentity.resolve(context, binding.packageName) }.getOrNull()
            val status = when {
                binding.source != input.source || identity?.signingSha256 != binding.signingSha256 -> "invalid"
                !mode || !runCatching { AppPurposeIdentity.isInVpnScope(context, binding.packageName) }.getOrDefault(false) -> "inactive"
                current == null || !verified -> "pending"
                attempts[binding.packageName]?.uid != identity.uid ||
                    !AppPurposeIdentity.isPublished(current.profileId, current.runtimeRevision, identity) -> "invalid"
                receipts?.get(binding.packageName) == "applied" &&
                    liveFingerprints[binding.group] == binding.fingerprint -> "applied"
                receipts?.get(binding.packageName) == "inactive" -> "inactive"
                else -> "invalid"
            }
            binding.packageName to status
        }
        return Observation(input, current, mode, verified, targets, statuses)
    }

    private fun snapshot(context: Context, input: Input?, fail: String? = null): String {
        val observed = input?.let { observe(context, it) }
        val supported = (!Clash.isRust || Clash.rustPurposeWiringEnabled) && android.os.Build.VERSION.SDK_INT >= 29
        val canRestore = input?.policy?.routes?.isNotEmpty() == true &&
            (!Clash.isRust || supported && observed?.rulesActive == true)
        val editable = supported && observed != null && observed.rulesActive && observed.targets.isNotEmpty() &&
            observed.receiptVerified
        val status = fail ?: when {
            !supported -> "unsupported"
            input == null || observed == null -> "failed"
            observed.rows.values.any { it == "invalid" } -> "invalid"
            Clash.isRust && (observed.current == null || !observed.receiptVerified) -> "pending"
            !observed.rulesActive -> "inactive"
            observed.current == null || !observed.receiptVerified -> "pending"
            !editable -> "inactive"
            else -> "ready"
        }
        // Keep Binder below its shared buffer ceiling. No partial target list
        // or fabricated rows on an oversized response.
        fun build(includeTargets: Boolean): String = buildJsonObject {
            put("profileId", input?.id?.toString().orEmpty())
            put("revision", input?.policy?.revision.orEmpty())
            put("generation", input?.generation.orEmpty())
            put("status", if (includeTargets) status else "failed")
            put("canEdit", includeTargets && editable)
            put("canRestore", canRestore)
            putJsonArray("routes") {
                input?.policy?.routes.orEmpty().forEach { route ->
                    addJsonObject {
                        put("packageName", route.packageName)
                        put("group", route.group)
                        val rowStatus = if (!supported) "inactive" else observed?.rows?.get(route.packageName) ?: "pending"
                        put("status", rowStatus)
                        if (Clash.isRust && rowStatus == "invalid") put("reason", "needs_reselect")
                    }
                }
            }
            putJsonArray("selectableGroups") {
                if (includeTargets) observed?.targets?.keys.orEmpty().forEach { add(JsonPrimitive(it)) }
            }
        }.toString()
        val payload = build(true)
        if (payload.length <= 192 * 1024 && payload.toByteArray(Charsets.UTF_8).size <= 256 * 1024) return payload
        // Explicit unavailable catalog; preserve bounded saved rows and allow
        // recovery by deletion, rather than pretending the truncated list is valid.
        val recovery = build(false)
        check(recovery.length <= 192 * 1024 && recovery.toByteArray(Charsets.UTF_8).size <= 256 * 1024)
        return recovery
    }

    suspend fun query(context: Context): String = try {
        snapshot(context, active(context))
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) { snapshot(context, null, "failed") }

    suspend fun patch(context: Context, expectedProfileId: String, expectedRevision: String,
        expectedGeneration: String, packageName: String, group: String, reset: Boolean): String {
        if (Clash.isRust && !Clash.rustPurposeWiringEnabled) return query(context)
        val current = try { active(context) } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) { return snapshot(context, null, "failed") }
            ?: return snapshot(context, null, "failed")
        if (current.id.toString() != expectedProfileId || current.policy.revision != expectedRevision ||
            current.generation != expectedGeneration) return snapshot(context, current, "failed")
        if (Clash.isRust && !observeRust(context, current).rulesActive) return snapshot(context, current, "failed")
        val next = try {
            when {
                reset && group.isEmpty() -> current.policy.reset()
                reset -> error("invalid_reset")
                group.isEmpty() -> current.policy.edit(packageName, null)
                android.os.Build.VERSION.SDK_INT < 29 || !AppPurposeIdentity.isInVpnScope(context, packageName) ->
                    error("app_unavailable")
                else -> {
                    val observed = observe(context, current)
                    val fingerprint = observed.targets[group] ?: error("target_unavailable")
                    val identity = AppPurposeIdentity.resolve(context, packageName) ?: error("identity_unavailable")
                    check(identity.packageName == packageName)
                    current.policy.edit(packageName, LocalAppBinding(packageName, identity.signingSha256,
                        group, current.source, fingerprint),
                        reconfirm = observed.rows[packageName] == "invalid")
                }
            }
        } catch (_: Exception) { return snapshot(context, current, "failed") }
        if (next == current.policy) return snapshot(context, current)
        if (Clash.isRust && next.routes.count { it.source == current.source && it.fingerprint != RustLocalPolicyService.STALE }
                > RustLocalPolicyService.MAX_APPS) return snapshot(context, current, "failed")
        currentCoroutineContext().ensureActive()
        return withContext(NonCancellable) {
            try {
                write(context, current.id, next)
            } catch (_: Exception) {
                val actual = runCatching { read(context, current.id) }.getOrNull()
                if (actual != next) return@withContext snapshot(context, actual?.let { current.copy(policy = it) }, "failed")
            }
            // The edit is persisted but not applied until an actual native readback.
            // Invalidate old matcher immediately so a removed app cannot use it
            // in the short window before configuration reload.
            invalidate()
            try { context.sendProfileChanged(current.id) } catch (_: Exception) {}
            snapshot(context, current.copy(policy = next), "pending")
        }
    }
}
