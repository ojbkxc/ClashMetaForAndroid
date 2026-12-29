package com.github.kr328.clash

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import com.github.kr328.clash.design.component.SubscriptionQrReader
import com.github.kr328.clash.remote.FilesClient
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.model.Profile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.IOException

internal object SubscriptionDocumentImport {
    const val MAX_BYTES = 8 * 1024 * 1024

    internal suspend fun read(context: Context, uri: Uri): ByteArray = withContext(Dispatchers.IO) {
        require(uri.scheme == "content")
        val input = context.contentResolver.openInputStream(uri) ?: throw IOException("Document unavailable")
        input.use {
            val buffer = ByteArray(32 * 1024)
            val bytes = ByteArrayOutputStream()
            var count = 0
            while (true) {
                currentCoroutineContext().ensureActive()
                val n = input.read(buffer)
                if (n < 0) break
                if (n == 0) continue
                count += n
                if (count > MAX_BYTES) throw IOException("Document too large")
                bytes.write(buffer,0,n)
            }
            bytes.toByteArray()
        }
    }

    suspend fun scanPhoto(context: Context, uri: Uri): SubscriptionQrReader.Result = withContext(Dispatchers.IO) {
        val bytes = read(context,uri)
        try {
            val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes,0,bytes.size,options)
            val width = options.outWidth
            val height = options.outHeight
            if (width !in 1..16384 || height !in 1..16384 ||
                width.toLong()*height > 64L * 1024 * 1024) return@withContext SubscriptionQrReader.Result.Invalid
            var sample = 1
            while ((width+sample-1)/sample > SubscriptionQrReader.MAX_SIDE ||
                (height+sample-1)/sample > SubscriptionQrReader.MAX_SIDE) sample *= 2
            val bitmap = BitmapFactory.decodeByteArray(bytes,0,bytes.size,
                BitmapFactory.Options().apply { inSampleSize=sample; inPreferredConfig=android.graphics.Bitmap.Config.ARGB_8888 })
                ?: return@withContext SubscriptionQrReader.Result.Invalid
            try {
                if (bitmap.width !in 1..SubscriptionQrReader.MAX_SIDE || bitmap.height !in 1..SubscriptionQrReader.MAX_SIDE)
                    return@withContext SubscriptionQrReader.Result.Invalid
                val pixels = IntArray(bitmap.width*bitmap.height)
                try {
                    bitmap.getPixels(pixels,0,bitmap.width,0,0,bitmap.width,bitmap.height)
                    SubscriptionQrReader.decode(bitmap.width,bitmap.height,pixels)
                } finally { pixels.fill(0) }
            } finally { bitmap.recycle() }
        } finally { bytes.fill(0) }
    }

    /** New local draft, existing provider write and validate/commit transaction. No overwrite of another UUID. */
    suspend fun importFile(context: Context, uri: Uri, fallbackName: String): String = withContext(Dispatchers.IO) {
        val bytes = read(context,uri)
        try {
            require(bytes.isNotEmpty())
            val displayName = runCatching {
                context.contentResolver.query(uri,arrayOf(OpenableColumns.DISPLAY_NAME),null,null,null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                }
            }.getOrNull()
            val name = displayName.orEmpty().substringBeforeLast('.').take(120)
                .filterNot(Char::isISOControl).trim().ifBlank { fallbackName }
            val resource = Remote.service.remote
            val remote = resource.get()
            check(resource.isCurrent(remote))
            val manager = remote.profile()
            // Unlike generic retrying read helpers, pin an explicit write to the current manager.
            val uuid = manager.create(Profile.Type.File,name)
            try {
                currentCoroutineContext().ensureActive()
                check(resource.isCurrent(remote))
                val target = FilesClient(context).buildDocumentUri("$uuid/config.yaml")
                val output = context.contentResolver.openOutputStream(target,"rwt") ?: throw IOException("Draft unavailable")
                output.use { it.write(bytes) }
                currentCoroutineContext().ensureActive()
                check(resource.isCurrent(remote))
                manager.commit(uuid)
                val confirmed = requireNotNull(manager.queryByUUID(uuid))
                check(resource.isCurrent(remote) && confirmed.imported &&
                    confirmed.type == Profile.Type.File && !confirmed.pending)
                confirmed.name
            } finally {
                // release removes only the pending draft, not committed data.
                withContext(NonCancellable) {
                    if (resource.isCurrent(remote)) runCatching { manager.release(uuid) }
                }
            }
        } finally { bytes.fill(0) }
    }
}
