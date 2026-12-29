package com.github.kr328.clash.core.rust

import android.system.Os
import com.github.kr328.clash.common.Global

/** Lazy and initialized only in the Rust preference path, never by Go. */
internal object RustModeOverrides {
    val store by lazy {
        RustModeOverrideStore(Global.application.filesDir.resolve("clash/override.json")) { staged, target ->
            // Android API 21 POSIX rename in the same private directory.
            // Unlike a copy/delete fallback, it never exposes a partial file.
            Os.rename(staged.path, target.path)
            true
        }
    }
}
