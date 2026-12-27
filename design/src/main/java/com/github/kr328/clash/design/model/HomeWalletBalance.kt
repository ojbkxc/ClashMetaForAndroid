package com.github.kr328.clash.design.model

/** Wallet units are integer fen, not subscription usage or a floating-point estimate. */
object HomeWalletBalance {
    fun amountText(fen: Int?): String? = fen?.takeIf { it >= 0 }?.let {
        String.format(java.util.Locale.ROOT, "¥%d.%02d", it / 100, it % 100)
    }
}
