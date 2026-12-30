package com.github.kr328.clash.service

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Gate both native profile consumers, including when Android cold-starts only the service process. */
internal suspend fun Context.ensureBundledGeo() = withContext(Dispatchers.IO) {
    if (BuildConfig.PURE_RUST) return@withContext
    GeoDatabaseFiles.prepare(filesDir.resolve("clash")) { name -> assets.open(name) }
}
