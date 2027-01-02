package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.OptionalPluginPresentation as P
import java.security.MessageDigest

/**
 * Strict projection decoder, shared with a future Android companion via the
 * presentation model. The supplied receipt MUST originate at a verified store,
 * independently of the untrusted projection. Neither this class nor a digest
 * match authenticates a Binder or grants access. No actions or runtime state.
 */
object PluginInventoryPayload {
    const val MAX_BYTES = 65536
    private const val MAX_PACKAGE = 16L * 1024 * 1024 + 64 * 1024 + 80
    data class ExpectedReceipt(val owner: String, val session: String, val viewRevision: Long,
                               val inventory: P.Stamp, val projectionSha256: String)

    fun decode(raw: ByteArray, receipt: ExpectedReceipt): P.Snapshot? {
        if (raw.size !in 1..MAX_BYTES) return null
        // All schema fields are ASCII identifiers, enumerations or decimal
        // strings. The Rust producer emits them unescaped. Reject alternate
        // escape spellings, malformed UTF-8 and noncanonical scalar types.
        val bytes = raw.copyOf()
        if (bytes.any { it.toInt() !in 0..127 }) return null
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
            .joinToString("") { (it.toInt() and 255).toString(16).padStart(2, '0') }
        if (digest != receipt.projectionSha256) return null
        return try {
            val root = Parser(String(bytes, Charsets.US_ASCII)).parse()
                .obj("schema","owner","session","revision","inventory","capability","rows")
            require(root["schema"] == IntOne && root["capability"] == "read_only")
            val owner = root["owner"].str()
            val session = root["session"].str()
            val revision = root["revision"].decimal()
            val stamp = root["inventory"].obj("revision","digest").let {
                P.Stamp(it["revision"].decimal(), it["digest"].str())
            }
            require(owner == receipt.owner && session == receipt.session &&
                revision == receipt.viewRevision && stamp == receipt.inventory)
            val rows = root["rows"].arr().map(::row)
            val snap = P.Snapshot(owner, session, revision, stamp, P.Capability.ReadOnly, rows)
            // Reuse all model validation and return the frozen, validated view.
            P(owner, session).let { if (it.observe(snap)) it.snapshot else null }
        } catch (_: IllegalArgumentException) { null }
    }

    private fun row(raw: Any?): P.Row {
        val r = raw.obj("id","kind","catalog","installed","activation","management_only","actions")
        require(r["management_only"] == true && r["activation"] == null && r["actions"].arr().isEmpty())
        val kind = kind(r["kind"])
        val catalog = r["catalog"]?.obj("offer","package")?.let {
            P.Catalog(when (it["offer"]) {
                "install" -> P.Offer.Install; "update" -> P.Offer.Update
                "current" -> P.Offer.Current; "unavailable" -> P.Offer.Unavailable
                else -> invalid()
            }, pack(it["package"], kind))
        }
        val installed = r["installed"]?.obj("state","package")?.let {
            val state = when (it["state"]) {
                "installed" -> P.Installation.Installed; "disabled" -> P.Installation.Disabled
                "needs_recovery" -> P.Installation.NeedsRecovery; else -> invalid()
            }
            require((state == P.Installation.NeedsRecovery) == (it["package"] == null))
            P.Installed(state, it["package"]?.let { p -> pack(p, kind) })
        }
        return P.Row(r["id"].str(), kind, catalog, installed, null, emptyList(), true)
    }

    private fun kind(v: Any?) = when (v) {
        "data_pack" -> P.Kind.DataPack; "core_wasm" -> P.Kind.CoreWasm; else -> invalid()
    }
    private fun perms(v: Any?): List<P.Permission> = v.arr().also {
        require(it.size <= P.Permission.values().size)
    }.map {
        when (it) {
            "rank_hint" -> P.Permission.RankHint
            "read_reviewed_status" -> P.Permission.ReadReviewedStatus
            "propose_set_mode" -> P.Permission.ProposeSetMode
            "propose_select_target" -> P.Permission.ProposeSelectTarget
            "request_configured_aigx" -> P.Permission.RequestConfiguredAigx
            "smart_route_advice" -> P.Permission.SmartRouteAdvice
            else -> invalid()
        }
    }
    private fun pack(raw: Any?, expectedKind: P.Kind): P.PackageRef {
        val p = raw.obj("kind","abi","version","pack_sha","manifest_sha","signer_id",
            "capabilities","required_capabilities","optional_capabilities","bytes")
        val kind = kind(p["kind"])
        require(kind == expectedKind)
        val abi = when (p["abi"]) {
            "core1_v1" -> P.Abi.Core1V1; "data_v1" -> P.Abi.DataV1; else -> invalid()
        }
        val bytes = p["bytes"].decimal()
        require(bytes in 1..MAX_PACKAGE)
        return P.PackageRef(kind, abi, p["version"].str(), p["pack_sha"].str(),
            p["manifest_sha"].str(), p["signer_id"].str(), perms(p["capabilities"]), bytes,
            perms(p["required_capabilities"]), perms(p["optional_capabilities"]))
    }
    private fun invalid(): Nothing = throw IllegalArgumentException("invalid inventory projection")
    private fun Any?.str(): String = this as? String ?: invalid()
    private fun Any?.decimal(): Long = str().let {
        val n = it.toLongOrNull() ?: invalid()
        require(n >= 0 && n.toString() == it); n
    }
    private fun Any?.arr(): List<*> = this as? List<*> ?: invalid()
    private fun Any?.obj(vararg keys: String): Map<*, *> =
        (this as? Map<*, *> ?: invalid()).also { require(it.keys == keys.toSet()) }

    private object IntOne
    /** Tiny bounded parser for the unescaped canonical wire subset. */
    private class Parser(private val s: String) {
        private var i = 0
        fun parse(): Any? = value(0).also { ws(); require(i == s.length) }
        private fun ws() { while (i < s.length && s[i] in " \t\r\n") i++ }
        private fun take(c: Char): Boolean { ws(); return if (i < s.length && s[i] == c) { i++; true } else false }
        private fun need(c: Char) { require(take(c)) }
        private fun value(depth: Int): Any? {
            require(depth <= 8); ws(); require(i < s.length)
            return when (s[i]) {
                '"' -> string()
                '{' -> {
                    i++; val m = linkedMapOf<String, Any?>()
                    if (!take('}')) {
                        do {
                            require(m.size < 16)
                            val key = string(); require(!m.containsKey(key)); need(':')
                            m[key] = value(depth + 1)
                        } while (take(','))
                        need('}')
                    }; m
                }
                '[' -> {
                    i++; val a = arrayListOf<Any?>()
                    if (!take(']')) {
                        do { require(a.size < 128); a.add(value(depth + 1)) } while (take(','))
                        need(']')
                    }; a
                }
                'n' -> literal("null", null)
                't' -> literal("true", true)
                'f' -> literal("false", false)
                '1' -> literal("1", IntOne)
                else -> invalid()
            }
        }
        private fun literal(word: String, v: Any?): Any? {
            require(s.startsWith(word, i)); i += word.length; return v
        }
        private fun string(): String {
            need('"'); val start = i
            while (i < s.length && s[i] != '"') {
                require(s[i] in ' '..'~' && s[i] != '\\' && i - start < 128); i++
            }
            require(i < s.length); return s.substring(start, i++)
        }
    }
}
