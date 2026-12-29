package com.github.kr328.clash.service.route

import android.content.Context
import android.util.AtomicFile
import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.isLocalNodeShareProfile
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import com.github.kr328.clash.service.util.sendProfileChanged
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import com.github.kr328.clash.service.StatusProvider
import com.github.kr328.clash.service.canApplyManualSelection
import kotlinx.serialization.json.*
import java.io.File
import java.io.FileNotFoundException
import java.security.MessageDigest
import java.util.UUID

/** Every operation is invoked in the background service under ProfileProcessor.edit.
 * The file is outside pending/imported/processing, and never contains provider credentials.
 */
internal object LocalPurposeRoutes {
    private val json = Json { encodeDefaults = true; ignoreUnknownKeys = false }
    private val fingerprintPattern = Regex("[0-9a-f]{64}")
    private data class Input(val profile: Imported, val source: String, val generation: String, val policy: LocalPurposePolicy)
    private data class Loaded(val profileId: String, val generation: String, val revision: String)
    @Volatile private var loaded: Loaded? = null
    @Volatile private var rejected: Loaded? = null

    fun invalidate() { loaded = null; LocalAppRoutes.invalidate() }

    // Called under ProfileProcessor.edit. An active preference alone is not
    // proof that the core has loaded that profile.
    fun isLoadedProfile(id: UUID): Boolean =
        canApplyManualSelection(id.toString(), loaded?.profileId, StatusProvider.currentProfile != null)

    private fun atomic(context: Context, id: UUID): AtomicFile =
        AtomicFile(File(context.filesDir, "local-route-policies/$id.json"))

    private fun read(context: Context, id: UUID): LocalPurposePolicy {
        val file = atomic(context, id)
        val bytes = try {
            file.openRead().use { input ->
                val bytes = ByteArray(LocalPurposePolicy.MAX_POLICY_BYTES + 1)
                var count = 0
                while (count < bytes.size) {
                    val n = input.read(bytes, count, bytes.size - count)
                    if (n < 0) break
                    count += n
                }
                require(count < bytes.size)
                bytes.copyOf(count)
            }
        } catch (missing: FileNotFoundException) {
            if (file.baseFile.exists() || File(file.baseFile.path + ".bak").exists()) throw missing
            // No committed file (or recoverable legacy backup) exists. A lone
            // .new is an interrupted first write, never an authoritative policy.
            // All readers/writers share ProfileProcessor.edit, so no live write
            // can own this temporary file.
            val unfinished = File(file.baseFile.path + ".new")
            if (unfinished.exists() && !unfinished.delete() && unfinished.exists()) throw missing
            return LocalPurposePolicy(id.toString())
        }
        return LocalPurposePolicyCodec.decode(id, bytes)
    }

    private fun write(context: Context, id: UUID, policy: LocalPurposePolicy) {
        val file = atomic(context, id)
        val parent = requireNotNull(file.baseFile.parentFile)
        if (!parent.isDirectory) parent.mkdirs()
        check(parent.isDirectory)
        val bytes = LocalPurposePolicyCodec.encode(id, policy)
        val stream = file.startWrite()
        try {
            stream.write(bytes)
            file.finishWrite(stream)
        } catch (failure: Exception) {
            file.failWrite(stream)
            throw failure
        }
        check(read(context, id) == policy) // AtomicFile finishWrite does not expose all I/O failures.
    }

    fun delete(context: Context, id: UUID) {
        atomic(context, id).delete()
        LocalAppRoutes.delete(context, id)
    }

    private fun ByteArray.hex(): String = joinToString("") { "%02x".format(it.toInt() and 255) }

    private fun generation(path: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        path.inputStream().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val size = input.read(buffer)
                if (size < 0) break
                digest.update(buffer, 0, size)
            }
        }
        return digest.digest().hex()
    }

    private fun input(context: Context, profile: Imported): Input {
        val source = MessageDigest.getInstance("SHA-256").digest(
            "${profile.type.name}\u0000${profile.source}".toByteArray(Charsets.UTF_8)
        ).hex()
        val configGeneration = generation(context.importedDir.resolve(profile.uuid.toString()).resolve("config.yaml"))
        return Input(profile, source, LocalPurposePolicy.bindGeneration(source, configGeneration),
            read(context, profile.uuid))
    }

    suspend fun load(context: Context, profile: Imported) {
        invalidate()
        val current = input(context, profile)
        val path = context.importedDir.resolve(profile.uuid.toString())
        val candidate = Loaded(current.policy.profileId, current.generation, current.policy.revision)
        rejected = null
        // Source identity cannot inherit a previous choice. For a normal refresh of
        // the same source, native validates the saved exact static group fingerprint
        // before applying, independent of unrelated raw YAML bytes.
        if (!current.policy.validFor(current.source)) {
            rejected = candidate
            diagnostic(11, true)
            error("purpose_routes_needs_reselect")
        }
        val routes = current.policy.routes
        val appPlan = LocalAppRoutes.prepare(context, profile.uuid, current.source, current.generation)
        val payload = buildJsonObject {
            appPlan?.let { put("appPolicy", it.payload()) }
            put("profileId", current.policy.profileId)
            put("revision", current.policy.revision)
            putJsonArray("routes") {
                routes.forEach { route -> addJsonObject {
                    put("purpose", route.purpose)
                    put("group", route.group)
                    put("fingerprint", route.fingerprint)
                } }
            }
        }.toString()
        try {
            // JNI has no cancellation; drain the load before unlocking the profile files.
            withContext(NonCancellable) {
                if (Clash.isRust) {
                    check(routes.isEmpty()) { "Rust 版暂不支持本地补充分流；原分流未修改，请使用原内核" }
                    Clash.startRustProfile(path, ServiceStore(context).allowIpv6,
                        shareLocalFile = isLocalNodeShareProfile(profile.type, profile.source))
                } else Clash.loadWithPurposeRoutes(path, payload).await()
            }
            loaded = candidate
            LocalAppRoutes.markLoaded(appPlan)
            if (current.policy.revision != "0") diagnostic(10)
        } catch (cancelled: CancellationException) {
            LocalAppRoutes.invalidate()
            throw cancelled
        } catch (error: Exception) {
            LocalAppRoutes.invalidate()
            if (routes.isNotEmpty()) rejected = candidate
            if (current.policy.revision != "0") diagnostic(11, true)
            throw error
        }
    }

    private suspend fun active(context: Context): Input? {
        val id = ServiceStore(context).activeProfile ?: return null
        return ImportedDao().queryByUUID(id)?.let { input(context, it) }
    }

    private fun receipt(input: Input): JsonObject? {
        val live = loaded ?: return null
        if (StatusProvider.currentProfile == null || live.profileId != input.policy.profileId ||
            live.generation != input.generation) return null
        return try {
            json.parseToJsonElement(Clash.queryPurposeRoutes()).jsonObject.takeIf {
                it["profileId"]?.jsonPrimitive?.content == live.profileId &&
                    it["revision"]?.jsonPrimitive?.content == live.revision
            }
        } catch (_: Exception) { null }
    }

    private fun groupFingerprints(input: Input): Map<String, String> = groupFingerprints(receipt(input))

    internal fun groupFingerprints(result: JsonObject?): Map<String, String> {
        if (result == null) return emptyMap()
        val fingerprints = result["groupFingerprints"] as? JsonObject ?: return emptyMap()
        return (result["availableGroups"] as? JsonArray).orEmpty().mapNotNull {
            val name = (it as? JsonPrimitive)?.takeIf { value -> value.isString }?.content
                ?: return@mapNotNull null
            if (name.isBlank() || name.length > 256 || name.toByteArray(Charsets.UTF_8).size > 512 || name.any { it.isISOControl() || it == ',' } || name == "GLOBAL")
                return@mapNotNull null
            val fingerprint = (fingerprints[name] as? JsonPrimitive)?.takeIf { it.isString }?.content
                ?.takeIf { value -> fingerprintPattern.matches(value) }
                ?: return@mapNotNull null
            name to fingerprint
        }.toMap()
    }

    private fun snapshot(context: Context, input: Input?, error: String? = null, failure: Int? = null): String {
        val live = loaded
        // A native receipt validates installed rule identity and each selected
        // group, then serializes the full catalog. Read it once under this
        // ProfileProcessor.edit transaction, including null results, so the UI
        // status and candidate names refer to the same verified observation.
        val result by lazy(LazyThreadSafetyMode.NONE) { input?.let(::receipt) }
        val status = error ?: when {
            input == null -> "unavailable"
            !input.policy.validFor(input.source) ||
                rejected == Loaded(input.policy.profileId, input.generation, input.policy.revision) -> "invalid"
            input.policy.routes.isEmpty() && (live == null || StatusProvider.currentProfile == null) -> "follow_subscription"
            live == null || StatusProvider.currentProfile == null ||
                live.profileId != input.policy.profileId || live.generation != input.generation ||
                live.revision != input.policy.revision -> "pending"
            input.policy.routes.isEmpty() -> "follow_subscription"
            Clash.queryTunnelState().mode != TunnelState.Mode.Rule -> "inactive"
            else -> receiptStatus(input, result)
        }
        return buildJsonObject {
            put("profileId", input?.policy?.profileId ?: "")
            put("revision", input?.policy?.revision ?: "")
            put("generation", input?.generation ?: "")
            put("status", status)
            failure?.let { put("failure", it) }
            putJsonArray("routes") { input?.policy?.routes.orEmpty().forEach { route -> addJsonObject {
                put("purpose", route.purpose)
                put("group", route.group)
                put("status", if (route.source == input?.source && route.fingerprint.isNotEmpty()) status else "invalid")
            } } }
            putJsonArray("selectableGroups") { groupFingerprints(result).keys.forEach { add(JsonPrimitive(it)) } }
        }.toString()
    }

    private fun receiptStatus(input: Input, result: JsonObject?): String = try {
        val policy = input.policy
        if (result == null || result["revision"]?.jsonPrimitive?.content != policy.revision) "pending"
        else {
            val actual = result["routes"]?.jsonArray.orEmpty().map {
                val row = it.jsonObject
                Triple(row.getValue("purpose").jsonPrimitive.content, row.getValue("group").jsonPrimitive.content,
                    row.getValue("fingerprint").jsonPrimitive.content)
            }
            val expected = policy.routes.map { Triple(it.purpose, it.group, it.fingerprint) }
            if (actual.size != expected.size || actual.toSet() != expected.toSet()) "invalid"
            else when (result["status"]?.jsonPrimitive?.content) {
                "applied" -> "applied"
                "inactive" -> "inactive"
                else -> "invalid"
            }
        }
    } catch (_: Exception) { "invalid" }

    private fun diagnostic(stage: Int, warning: Boolean = false) {
        D.record(D.Source.PROFILE, D.Event.PURPOSE_ROUTE_STAGE,
            if (warning) D.Level.WARNING else D.Level.INFO, stage)
    }

    suspend fun query(context: Context): String = try {
        snapshot(context, active(context))
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        diagnostic(1, true)
        snapshot(context, null, "unavailable", 1)
    }

    suspend fun patch(context: Context, profileId: String, revision: String, generation: String,
                      purpose: String, group: String): String {
        if (Clash.isRust) throw IllegalStateException("Rust 版暂不支持修改本地补充分流，原设置未变更")
        diagnostic(2)
        val reset = purpose == "__reset_all__" && group.isEmpty()
        val current = try { active(context) } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) { null }
        if (current == null) {
            diagnostic(1, true)
            return snapshot(context, null, "unavailable", 1)
        }
        if (current.policy.profileId != profileId || current.policy.revision != revision ||
            current.generation != generation) {
            diagnostic(3, true)
            return snapshot(context, current, "conflict", 3)
        }
        // Assignments are a rule-mode feature; an offline clear remains
        // permitted for recovery. Recheck under the same profile lock.
        if (group.isNotEmpty() && Clash.queryTunnelState().mode != TunnelState.Mode.Rule) {
            diagnostic(3, true)
            return snapshot(context, current, "conflict", 3)
        }
        if (!reset && !LocalPurposePolicy.acceptsPurpose(purpose)) {
            diagnostic(4, true)
            return snapshot(context, current, "failed", 4)
        }
        val fingerprint = if (group.isEmpty()) "" else groupFingerprints(current)[group]
        if (fingerprint == null) {
            diagnostic(5, true)
            return snapshot(context, current, "failed", 5)
        }
        val next = try {
            if (reset) current.policy.reset()
            else current.policy.edit(purpose, group, current.source, current.generation, fingerprint)
        } catch (_: Exception) {
            diagnostic(4, true)
            return snapshot(context, current, "failed", 4)
        }
        if (next == current.policy) return snapshot(context, current)

        // Once storage starts, finish the write/readback and enqueue the reload even
        // if the calling activity leaves the screen. Never automatically retry a write.
        currentCoroutineContext().ensureActive()
        return withContext(NonCancellable) {
            try {
                write(context, current.profile.uuid, next)
            } catch (_: Exception) {
                // AtomicFile can report a failure after committing. Read back before
                // deciding whether the write failed; only the exact intended policy
                // is accepted. An unreadable record never gets overwritten.
                val actual = runCatching { read(context, current.profile.uuid) }.getOrNull()
                if (actual != next) {
                    diagnostic(6, true)
                    return@withContext snapshot(context, actual?.let { current.copy(policy = it) } ?: current, "failed", 6)
                }
            }
            diagnostic(7)
            try {
                context.sendProfileChanged(current.profile.uuid)
                diagnostic(8)
            } catch (_: Exception) {
                diagnostic(9, true)
                // Persistence is confirmed, even if notifying the runtime fails.
                return@withContext snapshot(context, current.copy(policy = next), "pending", 9)
            }
            snapshot(context, current.copy(policy = next))
        }
    }
}
