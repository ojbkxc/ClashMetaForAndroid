package com.github.kr328.clash.service

import android.content.Context
import com.github.kr328.clash.core.rust.RustGeoSeedDecoder
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Gate both native profile consumers, including when Android cold-starts only the service process. */
internal suspend fun Context.ensureBundledGeo() = withContext(Dispatchers.IO) {
    val dir = filesDir.resolve("clash")
    if (!BuildConfig.GEO_SEED_EXPERIMENT) {
        if (BuildConfig.CORE_ENGINE == "rust") {
            GeoDatabaseFiles.prepareRust(dir) { name -> assets.open(name) }
        } else {
            GeoDatabaseFiles.prepare(dir) { name -> assets.open(name) }
        }
    } else {
        if (!BuildConfig.PURE_RUST) throw IOException("geo:seed:unsupported")
        val seeds = GeoSeedExperiment(
            listEntries = { assets.list(GeoSeedManifest.ROOT) ?: throw IOException("geo:seed:inventory") },
            openManifest = { assets.open("${GeoSeedManifest.ROOT}/${GeoSeedManifest.NAME}") },
            openRaw = { name -> assets.open(name) },
            decode = { name, spec, output ->
                assets.openFd("${GeoSeedManifest.ROOT}/$name").use { asset ->
                    RustGeoSeedDecoder.decode(asset, output, spec.encodedBytes, spec.encodedSha,
                        spec.rawBytes, spec.rawSha)
                }
            },
        )
        GeoDatabaseFiles.prepareRustWithWriter(dir, seeds::write)
    }
}
