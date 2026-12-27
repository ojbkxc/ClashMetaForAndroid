package com.github.kr328.clash.design.component

import com.github.kr328.clash.design.model.NodeShareUri
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel

/** Fully offline. The caller owns the pixels and must not save or transmit them implicitly. */
object NodeShareQrEncoder {
    class Pixels(val width: Int, val height: Int, val argb: IntArray)

    fun encode(uri: String, size: Int = 640): Pixels? {
        if (!NodeShareUri.valid(uri) || size !in 256..1024) return null
        return runCatching {
            val matrix = QRCodeWriter().encode(uri, BarcodeFormat.QR_CODE, size, size,
                mapOf(EncodeHintType.CHARACTER_SET to "UTF-8", EncodeHintType.MARGIN to 4,
                    EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M))
            val pixels = IntArray(matrix.width * matrix.height)
            for (y in 0 until matrix.height) for (x in 0 until matrix.width)
                pixels[y * matrix.width + x] = if (matrix[x, y]) 0xff000000.toInt() else 0xffffffff.toInt()
            Pixels(matrix.width, matrix.height, pixels)
        }.getOrNull()
    }
}
