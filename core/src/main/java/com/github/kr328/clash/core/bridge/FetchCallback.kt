package com.github.kr328.clash.core.bridge

import androidx.annotation.Keep

@Keep
interface FetchCallback {
    fun report(statusJson: String)
    fun complete(error: String?)
}

// Android-only cancellation handle. Keep the JNI callback signatures intact.
internal interface OwnedFetch : FetchCallback {
    val owner: kotlinx.coroutines.Job?
}
