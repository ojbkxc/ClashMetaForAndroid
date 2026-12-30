package com.github.kr328.clash.core.rust

import android.content.res.AssetFileDescriptor
import java.io.FileOutputStream
import java.io.IOException

/** In ordinary APKs there is no compressed-seed JNI declaration or symbol.
 * Experimental pure source generation replaces only this stub. */
@Suppress("UNUSED_PARAMETER")
object RustGeoSeedDecoder {
    fun decode(asset: AssetFileDescriptor, output: FileOutputStream, encodedBytes: Long,
               encodedSha: String, rawBytes: Long, rawSha: String): Unit =
        throw IOException("geo:seed:unsupported")
}
