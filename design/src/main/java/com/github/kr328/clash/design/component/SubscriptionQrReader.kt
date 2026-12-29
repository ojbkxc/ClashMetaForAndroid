package com.github.kr328.clash.design.component

import com.github.kr328.clash.common.util.normalizePastedSubscriptionLink
import com.github.kr328.clash.design.model.NodeShareImport
import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.multi.qrcode.QRCodeMultiReader

/** Offline and bounded. Never dispatch a scanned URI to Android or to the network. */
object SubscriptionQrReader {
    const val MAX_SIDE = 2048
    sealed class Result {
        data class Subscription(val source: String) : Result()
        data class Node(val source: String, val protocol: NodeShareImport.Protocol) : Result() {
            override fun toString() = "Node(redacted)"
        }
        data object NodeUnsupported : Result()
        data object Invalid : Result()
    }

    fun classify(raw: String): Result {
        if (raw.length !in 1..16384 || raw.any(Char::isISOControl)) return Result.Invalid
        normalizePastedSubscriptionLink(raw)?.let { return Result.Subscription(it) }
        NodeShareImport.protocol(raw)?.let { return Result.Node(raw, it) }
        val scheme = raw.substringBefore(':').lowercase(java.util.Locale.ROOT)
        return if (scheme in setOf("vless","vmess","ss","ssr","hysteria2","hy2","anytls","trojan","tuic"))
            Result.NodeUnsupported else Result.Invalid
    }

    fun decode(width: Int, height: Int, pixels: IntArray): Result {
        if (width !in 1..MAX_SIDE || height !in 1..MAX_SIDE || pixels.size != width * height)
            return Result.Invalid
        return runCatching {
            val source = RGBLuminanceSource(width,height,pixels)
            val codes = QRCodeMultiReader().decodeMultiple(BinaryBitmap(HybridBinarizer(source)))
            // A photo with several different codes is ambiguous; ask for a single code.
            val values = codes.map { it.text }.distinct()
            if (values.size == 1) classify(values.single()) else Result.Invalid
        }.getOrDefault(Result.Invalid)
    }
}
