package com.github.kr328.clash

/** Only production releases with one matching APK and its checksum are eligible. */
internal object ReleasePolicy {
    const val REPOSITORY = "ojbkxc/ClashMetaForAndroid"
    private val stable = Regex("""v[1-9]\d{0,8}(?:\.(?:0|[1-9]\d{0,8})){2,3}""")
    private val numeric = Regex("""\d+(?:\.\d+)+""")

    enum class Engine(val id: String, val artifactPrefix: String, val codeMarker: String) {
        GO("go", "", "android-version-code"),
        RUST("rust", "rust-", "android-rust-version-code");

        val marker = "<!-- $codeMarker:"
        val build = Regex("""<!-- $codeMarker: ([1-9]\d{0,9}) -->""")

        companion object {
            fun fromId(id: String?) = values().firstOrNull { it.id == id }
        }
    }

    // Legacy signed Go APKs did not declare an engine. No Rust release predates this marker.
    private const val LAST_LEGACY_GO_BUILD = 200046L
    const val ENGINE_METADATA = "com.lxseek.alpha.CORE_ENGINE"
    const val PACKAGING_METADATA = "com.lxseek.alpha.CORE_PACKAGING"
    private val digest = Regex("""[0-9a-fA-F]{64}""")

    // Accept exactly the sha256sum sidecar produced by our release workflow.
    fun checksumFor(text: String, apkName: String): String? {
        val line = text.removeSuffix("\n").removeSuffix("\r")
        val checksum = line.take(64)
        if (!digest.matches(checksum)) return null
        val suffix = line.drop(64)
        return checksum.lowercase().takeIf { suffix == "  $apkName" || suffix == " *$apkName" }
    }

    data class Release(val tag: String, val code: Int?, val name: String, val url: String) {
        fun matchesArchive(version: String?, candidateCode: Long, installedCode: Long): Boolean =
            version == tag.removePrefix("v") && candidateCode > installedCode &&
                (code == null || candidateCode == code.toLong())

        fun isNewerThan(version: String, installedCode: Int): Boolean {
            val order = compare(tag, version)
            return if (code == null) order > 0 else order >= 0 && code > installedCode
        }
    }

    fun parse(tag: String, notes: String, urls: List<String>, engine: Engine, pureRust: Boolean = false): Release? {
        if (!stable.matches(tag)) return null
        if (pureRust && engine != Engine.RUST) return null
        val prefix = if (pureRust) "rust-pure-" else engine.artifactPrefix
        val legacyName = "cmfa-$tag-${prefix}alpha-arm64-v8a.apk"
        val base = "https://github.com/$REPOSITORY/releases/download/$tag/"
        val legacyUrl = base + legacyName
        // Installed older clients still require this legacy path. Never fall
        // back from a malformed/duplicate legacy pair. Short Go names are a
        // migration option for new clients, and require an explicit build marker.
        val hasLegacy = urls.any { it == legacyUrl || it == "$legacyUrl.sha256" }
        val name = if (hasLegacy || engine != Engine.GO) legacyName else "Android-Go-$tag.apk"
        val url = base + name
        if (urls.count { it == url } != 1 || urls.count { it == "$url.sha256" } != 1) return null
        // A markerless historical release may upgrade by tag. An invalid or conflicting
        // marker is not a historical release and must never trigger a mandatory prompt.
        val marker = if (pureRust) "<!-- android-rust-pure-version-code:" else engine.marker
        val build = if (pureRust) Regex("""<!-- android-rust-pure-version-code: ([1-9]\d{0,9}) -->""") else engine.build
        val code = if (marker in notes) {
            if (notes.indexOf(marker) != notes.lastIndexOf(marker)) return null
            build.find(notes)?.groupValues?.get(1)?.toIntOrNull() ?: return null
        } else if (engine == Engine.GO && name == legacyName) null else return null
        return Release(tag, code, name, url)
    }

    fun matchesPureEngine(engine: Engine?, archiveId: String?, packaging: String?, onlyMeow: Boolean): Boolean =
        engine == Engine.RUST && archiveId == Engine.RUST.id && packaging == "rust-pure" && onlyMeow

    // Called only for a hash-verified APK, in addition to exact signer, package and version
    // checks. The Rust build also carries Go helper libraries; their presence alone is
    // not an engine discriminator. Check the signed manifest AND native inventory.
    fun matchesEngine(engine: Engine, archiveId: String?, code: Long,
                      hasGoHelpers: Boolean, hasRust: Boolean): Boolean {
        if (!hasGoHelpers) return false
        return when (engine) {
            Engine.GO -> !hasRust && (archiveId == engine.id ||
                (archiveId == null && code in 1L..LAST_LEGACY_GO_BUILD))
            Engine.RUST -> hasRust && archiveId == engine.id
        }
    }

    fun compare(left: String, right: String): Int {
        fun parts(value: String) = numeric.find(value)?.value.orEmpty()
            .split('.').map { it.toIntOrNull() ?: 0 }
        val a = parts(left)
        val b = parts(right)
        for (index in 0 until maxOf(a.size, b.size)) {
            val diff = (a.getOrNull(index) ?: 0).compareTo(b.getOrNull(index) ?: 0)
            if (diff != 0) return diff
        }
        return 0
    }
}
