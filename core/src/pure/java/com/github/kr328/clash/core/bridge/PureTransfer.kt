package com.github.kr328.clash.core.bridge

import android.net.Uri
import android.system.Os
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.RustDnsDiagnostic
import com.github.kr328.clash.core.model.FetchStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Request
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.io.IOException
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLHandshakeException
import javax.net.ssl.SSLPeerUnverifiedException

internal object ProfilePayload {
    enum class Source { Staged, Https, Content }

    // Both URL and external-provider updates force a fresh read. Force does
    // not imply HTTPS. A staged primary may be the old profile during refresh.
    fun source(force: Boolean, hasFile: Boolean, scheme: String?): Source? = when {
        !force && hasFile -> Source.Staged
        scheme.equals("https", ignoreCase = true) -> Source.Https
        scheme == "content" -> Source.Content
        else -> null
    }

    fun read(input: InputStream, length: Long): ByteArray {
        require(length == -1L || length in 1..PureProfiles.MAX.toLong())
        // Known-size primaries are also read for home, sharing and startup.
        // Avoid an extra complete profile copy on each of those reads.
        if (length > 0) {
            val data = ByteArray(length.toInt())
            try {
                var offset = 0
                while (offset < data.size) {
                    val n = input.read(data, offset, data.size - offset)
                    require(n in 1..(data.size - offset))
                    offset += n
                }
                require(input.read(ByteArray(1)) == -1)
                return data
            } catch (error: Exception) {
                data.fill(0)
                throw error
            }
        }
        val limit = PureProfiles.MAX
        val data = ByteArrayOutputStream(8192)
        val block = ByteArray(8192)
        try {
            while (true) {
                val n = input.read(block, 0, minOf(block.size, limit - data.size() + 1))
                if (n < 0) break
                require(n > 0 && n <= limit - data.size())
                data.write(block, 0, n)
            }
            require(data.size() > 0)
            return data.toByteArray()
        } finally {
            block.fill(0)
        }
    }

    // A dedicated child completes immediately on parent cancellation, even
    // while the service must still wait for this writer to release its files.
    inline fun <T> cancellable(owner: Job?, crossinline abort: () -> Unit, block: () -> T): T {
        val live = Job(owner)
        val registration = live.invokeOnCompletion { if (it != null) abort() }
        try {
            live.ensureActive()
            return block()
        } finally {
            registration.dispose()
            live.complete()
            owner?.ensureActive()
        }
    }

    fun allowed(url: HttpUrl, origin: HttpUrl): Boolean =
        url.isHttps && url.username.isEmpty() && url.password.isEmpty() &&
            url.host == origin.host && url.port == origin.port && url.fragment == null

    fun complete(code: Int, ranged: Boolean) = code == 200 && !ranged

    // Optional quota/interval metadata must not veto a valid primary (Go
    // behaves the same way). Explicit serializers also survive minification.
    private val strings = ListSerializer(String.serializer())
    private val headerLists = ListSerializer(strings)
    fun metadataOrAbsent(headers: List<List<String>>, normalize: (String) -> String?): List<String>? =
        if (headers.all { it.isEmpty() }) null else metadata(headers, normalize)

    fun metadata(headers: List<List<String>>, normalize: (String) -> String?): List<String> {
        return try {
            val result = normalize(Json.encodeToString(headerLists, headers))
                ?.let { Json.decodeFromString(strings, it) }
            result?.takeIf { it.size == 2 } ?: listOf("", "")
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            listOf("", "")
        }
    }
}

/** Runs under ProfileProcessor's IO dispatcher and processing-directory lock.
 * Only the private candidate is replaced. The service validates it with Meow
 * and checks cancellation and the account generation before installing it.
 */
internal object PureTransfer {
    private val client by lazy { profileTransferClientBuilder().build() }

    private class Failed(val code: String) : Exception()
    private class Received(val data: ByteArray, val headers: List<String>? = null)

    private fun get(url: String, owner: Job?): Received {
        val origin = url.toHttpUrl()
        val app = Global.application
        val version = app.packageManager.getPackageInfo(app.packageName, 0).versionName ?: "unknown"
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(60)
        var next = origin
        repeat(6) {
            if (!ProfilePayload.allowed(next, origin)) throw Failed("subscription:https")
            val guard = ProfileAttemptGuard()
            val request = Request.Builder().url(next).header("User-Agent", "ClashMetaForAndroid/$version")
                .header("Connection", "close").tag(ProfileAttemptGuard::class.java, guard).build()
            val call = client.newCall(request)
            val remaining = deadline - System.nanoTime()
            if (remaining <= 0) throw Failed("subscription:network")
            call.timeout().timeout(remaining, TimeUnit.NANOSECONDS)
            ProfilePayload.cancellable(owner, call::cancel) {
                val response = try { call.execute() } catch (e: IOException) {
                    val code = guard.responseCode.get()
                    if (code in 400..599) throw Failed("subscription:http:" + code)
                    throw e
                }
                response.use { response ->
                    if (response.code in listOf(301, 302, 303, 307, 308)) {
                        val location = response.headers("Location").singleOrNull() ?: throw Failed("subscription:invalid")
                        next = next.resolve(location) ?: throw Failed("subscription:invalid")
                    } else {
                        if (!ProfilePayload.complete(response.code, response.header("Content-Range") != null)) {
                            if (response.code in 400..599) throw Failed("subscription:http:" + response.code)
                            throw Failed("subscription:invalid")
                        }
                        val body = requireNotNull(response.body)
                        val headers = listOf(response.headers("Subscription-Userinfo"), response.headers("Profile-Update-Interval"))
                        val metadata = ProfilePayload.metadataOrAbsent(headers) {
                            PureProfiles.text(PureProfiles.HEADERS, ByteArray(0), it)
                        }
                        return Received(ProfilePayload.read(body.byteStream(), body.contentLength()), metadata)
                    }
                }
            }
        }
        throw Failed("subscription:invalid")
    }

    private fun receive(file: File, url: String, force: Boolean, owner: Job?): Received {
        val uri = Uri.parse(url)
        when (ProfilePayload.source(force, file.exists(), uri.scheme)) {
            ProfilePayload.Source.Staged -> return Received(PureProfiles.read(file))
            ProfilePayload.Source.Https -> return get(url, owner)
            ProfilePayload.Source.Content -> require(!uri.authority.isNullOrEmpty())
            null -> throw Failed("subscription:invalid")
        }
        return try {
            requireNotNull(Global.application.contentResolver.openInputStream(uri)).use { input ->
                ProfilePayload.cancellable(owner, { runCatching { input.close() } }) {
                    Received(ProfilePayload.read(input, -1))
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            throw Failed("subscription:invalid")
        }
    }

    private fun stage(path: String, url: String, force: Boolean, callback: FetchCallback) {
        fun report(action: FetchStatus.Action, args: List<String> = emptyList()) {
            val progress = if (action == FetchStatus.Action.FetchConfiguration) -1 else 65535
            callback.report(Json.encodeToString(FetchStatus.serializer(), FetchStatus(action, args, progress, progress)))
        }
        val owner = (callback as? OwnedFetch)?.owner
        owner?.ensureActive()
        val primary = PureProfiles.primary(path, true)
        report(FetchStatus.Action.FetchConfiguration)
        val received = receive(primary, url, force, owner)
        val op = if (!force && url.isEmpty()) PureProfiles.LOCAL_FRAMED else PureProfiles.FETCHED_FRAMED
        val normalized = try {
            owner?.ensureActive()
            PureProfiles.call(op, received.data)
        } finally {
            received.data.fill(0)
        }
        val failure = RustDnsDiagnostic.importFailure(normalized, PureProfiles.MAX)
        if (failure != null) {
            normalized?.fill(0)
            throw Failed(failure)
        }
        // Validation above requires a nonempty success frame.
        val framed = checkNotNull(normalized)
        try {
            val temp = File.createTempFile("primary-", ".tmp", primary.parentFile)
            try {
                temp.outputStream().use { it.write(framed, 1, framed.size - 1); it.fd.sync() }
                require(PureProfiles.primary(path, true) == primary)
                owner?.ensureActive()
                Os.rename(temp.path, primary.path)
            } finally {
                temp.delete()
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            throw Failed("subscription:storage")
        } finally {
            framed.fill(0)
        }
        report(FetchStatus.Action.Verifying)
        // A present GET header owns its metadata, even if invalid; truly absent headers permit the existing HEAD compatibility read.
        received.headers?.let { report(FetchStatus.Action.SubscriptionMetadata, it) }
    }

    fun fetch(callback: FetchCallback, path: String, url: String, force: Boolean) {
        val failure = try {
            stage(path, url, force, callback)
            null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Failed) {
            failed.code
        } catch (_: SSLPeerUnverifiedException) {
            "subscription:cert"
        } catch (_: SSLHandshakeException) {
            "subscription:cert"
        } catch (_: IllegalArgumentException) {
            "subscription:invalid"
        } catch (_: Exception) {
            if (force) "subscription:network" else "subscription:storage"
        }
        callback.complete(failure)
    }
}
