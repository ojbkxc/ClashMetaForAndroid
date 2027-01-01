package com.github.kr328.clash.core.bridge

// Only needed to compile the real RustNodeShares.digestBytes implementation.
// No share operation is invoked; unexpected use fails rather than faking it.
internal object Bridge {
    @Suppress("UNUSED_PARAMETER")
    fun nativeQueryRustNodeShare(path: String, group: String, name: String, digest: String): String =
        error("unexercised node share")
    @Suppress("UNUSED_PARAMETER")
    fun nativeExportRustNodeShare(path: String, group: String, name: String, digest: String, row: String): String =
        error("unexercised node share")
}
