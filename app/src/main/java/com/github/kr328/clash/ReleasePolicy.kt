package com.github.kr328.clash

/** Only production releases with one matching APK and its checksum are eligible. */
internal object ReleasePolicy {
    const val REPOSITORY = "ojbkxc/ClashMetaForAndroid"
    private val stable = Regex("""v[1-9]\d{0,8}(?:\.(?:0|[1-9]\d{0,8})){2,3}""")
    private val build = Regex("""<!-- android-version-code: ([1-9]\d{0,9}) -->""")
    private val numeric = Regex("""\d+(?:\.\d+)+""")

    data class Release(val tag: String, val code: Int?, val name: String, val url: String) {
        fun isNewerThan(version: String, installedCode: Int): Boolean {
            val order = compare(tag, version)
            return if (code == null) order > 0 else order >= 0 && code > installedCode
        }
    }

    fun parse(tag: String, notes: String, urls: List<String>): Release? {
        if (!stable.matches(tag)) return null
        val name = "cmfa-$tag-alpha-arm64-v8a.apk"
        val url = "https://github.com/$REPOSITORY/releases/download/$tag/$name"
        if (url !in urls || "$url.sha256" !in urls) return null
        val code = build.find(notes)?.groupValues?.get(1)?.toIntOrNull()
        return Release(tag, code, name, url)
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
