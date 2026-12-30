package com.github.kr328.clash.service.route

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive

/**
 * Policy files are authorization records, not last-wins JSON maps. A duplicate
 * name (including another Unicode escape spelling of the same name) must not
 * silently replace a saved revision, identity, route target or fingerprint on
 * restart. Both codecs already bound bytes and validate UTF-8; this preflight
 * checks unique object names and depth before the generated serializer handles
 * all actual schema/type validation. Never format input or field names in errors.
 */
internal object LocalPolicyJsonKeys {
    private val number = Regex("-?(0|[1-9][0-9]*)(\\.[0-9]+)?([eE][+-]?[0-9]+)?")

    fun requireUnique(text: String) {
        val scanner = Scanner(text)
        scanner.value(0)
        scanner.end()
    }

    private class Scanner(private val text: String) {
        private var pos = 0

        private fun spaces() {
            while (pos < text.length && text[pos] in " \t\r\n") pos++
        }

        private fun take(c: Char): Boolean {
            spaces()
            if (text.getOrNull(pos) != c) return false
            pos++
            return true
        }

        private fun expect(c: Char) {
            require(take(c)) { "Invalid policy JSON structure" }
        }

        fun end() {
            spaces()
            require(pos == text.length) { "Invalid policy JSON structure" }
        }

        fun value(depth: Int) {
            require(depth <= 16) { "Policy JSON nesting exceeds limit" }
            spaces()
            when (text.getOrNull(pos)) {
                '{' -> objectValue(depth + 1)
                '[' -> arrayValue(depth + 1)
                '"' -> stringToken()
                else -> {
                    // Check lexical JSON primitives only; the existing typed
                    // reader owns the value semantics and schema.
                    val start = pos
                    while (pos < text.length && text[pos] !in " \t\r\n,]}") pos++
                    val token = text.substring(start, pos)
                    require(token == "true" || token == "false" || token == "null" || number.matches(token)) {
                        "Invalid policy JSON primitive"
                    }
                }
            }
        }

        private fun objectValue(depth: Int) {
            expect('{')
            if (take('}')) return
            val seen = HashSet<String>()
            do {
                spaces()
                val start = pos
                stringToken()
                // Decode just this bounded key using the same JSON library as
                // the actual serializer, so escaped equivalent keys collide.
                val key = runCatching {
                    Json.parseToJsonElement(text.substring(start, pos)) as? JsonPrimitive
                }.getOrNull()
                require(key?.isString == true && seen.add(key.content)) { "Duplicate or invalid policy JSON field" }
                expect(':')
                value(depth)
            } while (take(','))
            expect('}')
        }

        private fun arrayValue(depth: Int) {
            expect('[')
            if (take(']')) return
            do {
                value(depth)
            } while (take(','))
            expect(']')
        }

        private fun stringToken() {
            expect('"')
            while (pos < text.length) {
                when (val c = text[pos++]) {
                    '"' -> return
                    '\\' -> {
                        val escaped = text.getOrNull(pos++) ?: throw IllegalArgumentException("Invalid policy JSON string")
                        if (escaped == 'u') {
                            repeat(4) {
                                val h = text.getOrNull(pos++) ?: throw IllegalArgumentException("Invalid policy JSON string")
                                require(h in '0'..'9' || h in 'a'..'f' || h in 'A'..'F') { "Invalid policy JSON string" }
                            }
                        } else {
                            require(escaped == '"' || escaped == '\\' || escaped == '/' ||
                                escaped in "bfnrt") { "Invalid policy JSON string" }
                        }
                    }
                    else -> require(c >= ' ') { "Invalid policy JSON string" }
                }
            }
            throw IllegalArgumentException("Invalid policy JSON string")
        }
    }
}
