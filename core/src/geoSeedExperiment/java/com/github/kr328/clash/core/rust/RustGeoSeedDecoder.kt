package com.github.kr328.clash.core.rust

import android.content.res.AssetFileDescriptor
import android.os.ParcelFileDescriptor
import com.github.kr328.clash.core.BuildConfig
import io.github.madeye.meow.core.MeowCore
import java.io.FileOutputStream
import java.io.IOException

/** Experimental bundled static asset adapter. No paths, installer or runtime start.
 * The caller owns the existing private staging FileOutputStream and installer lock. */
object RustGeoSeedDecoder {
    fun decode(asset: AssetFileDescriptor, output: FileOutputStream, encodedBytes: Long,
               encodedSha: String, rawBytes: Long, rawSha: String) {
        if (!BuildConfig.PURE_RUST || !BuildConfig.GEO_SEED_EXPERIMENT)
            throw IOException("geo:seed:unsupported")
        // openFd guarantees a stored asset span; no unknown length or whole APK fallback.
        if (asset.declaredLength != encodedBytes || asset.startOffset < 0 ||
            encodedBytes !in 4L..(32L * 1024 * 1024) ||
            rawBytes !in 1L..(32L * 1024 * 1024)) throw IOException("geo:seed:span")
        val rc = try {
            // Native duplicates these short-lived raw descriptors, owns no originals.
            ParcelFileDescriptor.dup(output.fd).use { pending ->
                MeowCore.nativeDecodeGeoSeed(asset.parcelFileDescriptor.fd, pending.fd,
                    asset.startOffset, encodedBytes, encodedSha, rawBytes, rawSha)
            }
        } catch (_: LinkageError) {
            throw IOException("geo:seed:native")
        } catch (_: Exception) {
            throw IOException("geo:seed:decode")
        }
        if (rc != 0 || output.channel.size() != rawBytes) throw IOException("geo:seed:decode")
    }
}
