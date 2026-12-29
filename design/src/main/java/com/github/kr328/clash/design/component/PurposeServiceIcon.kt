package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.TextView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/**
 * A local display-only cue for a catalog row. Verified offline brand vectors
 * use exact source geometry with a theme-aware monochrome tint. Other services
 * have neutral text abbreviations, not invented logos. Category defaults and custom sites have generic
 * line pictograms. The visible service name remains the authoritative label.
 *
 * This exhaustive table deliberately uses the stable purpose IDs, never an
 * editable website title, package name, favicon, URL, or network lookup.
 */
private sealed interface PurposeIconSpec {
    data class Glyph(val drawable: Int) : PurposeIconSpec
    data class Monogram(val text: String) : PurposeIconSpec
}

private fun glyph(drawable: Int) = PurposeIconSpec.Glyph(drawable)
private fun badge(text: String) = PurposeIconSpec.Monogram(text)

private fun iconSpec(purpose: LocalPurposeKind?): PurposeIconSpec = when (purpose) {
    null -> glyph(R.drawable.ic_purpose_website)
    LocalPurposeKind.Google -> badge("G")
    LocalPurposeKind.AI -> glyph(R.drawable.ic_purpose_ai)
    LocalPurposeKind.Streaming -> glyph(R.drawable.ic_purpose_video)
    LocalPurposeKind.Bilibili -> badge("BL")
    LocalPurposeKind.Douyin -> badge("DY")
    LocalPurposeKind.Baidu -> glyph(R.drawable.ic_purpose_brand_baidu)
    LocalPurposeKind.TencentVideo -> badge("TV")
    LocalPurposeKind.TencentSocial -> badge("QQ")
    LocalPurposeKind.Hongguo -> badge("HG")
    LocalPurposeKind.DeepSeek -> glyph(R.drawable.ic_purpose_brand_deepseek)
    LocalPurposeKind.Alibaba -> badge("AB")
    LocalPurposeKind.Iqiyi -> badge("IQ")
    LocalPurposeKind.Youku -> badge("YK")
    LocalPurposeKind.Migu -> badge("MG")
    LocalPurposeKind.Netease -> badge("NE")
    LocalPurposeKind.Xiaohongshu -> badge("XHS")
    LocalPurposeKind.Microsoft -> badge("MS")
    LocalPurposeKind.Apple -> badge("AP")
    LocalPurposeKind.GitHub -> glyph(R.drawable.ic_github)
    LocalPurposeKind.GitLab -> badge("GL")
    LocalPurposeKind.HuggingFace -> badge("HF")
    LocalPurposeKind.Perplexity -> badge("PX")
    LocalPurposeKind.Grok -> glyph(R.drawable.ic_purpose_brand_grok)
    LocalPurposeKind.Mistral -> badge("MI")
    LocalPurposeKind.Poe -> badge("PO")
    LocalPurposeKind.Cursor -> badge("CU")
    LocalPurposeKind.Telegram -> badge("TG")
    LocalPurposeKind.WhatsApp -> badge("WA")
    LocalPurposeKind.Facebook -> badge("FB")
    LocalPurposeKind.Instagram -> badge("IG")
    LocalPurposeKind.X -> badge("X")
    LocalPurposeKind.Reddit -> badge("RD")
    LocalPurposeKind.Discord -> badge("DC")
    LocalPurposeKind.Signal -> badge("SI")
    LocalPurposeKind.LinkedIn -> badge("LI")
    LocalPurposeKind.TikTok -> badge("TT")
    LocalPurposeKind.Spotify -> badge("SP")
    LocalPurposeKind.Twitch -> badge("TW")
    LocalPurposeKind.PrimeVideo -> badge("PV")
    LocalPurposeKind.HboMax -> badge("MAX")
    LocalPurposeKind.Hulu -> badge("HU")
    LocalPurposeKind.Steam -> badge("ST")
    LocalPurposeKind.Epic -> badge("EP")
    LocalPurposeKind.Xbox -> badge("XB")
    LocalPurposeKind.PlayStation -> badge("PS")
    LocalPurposeKind.Nintendo -> badge("NT")
    LocalPurposeKind.Zoom -> badge("ZM")
    LocalPurposeKind.Slack -> badge("SL")
    LocalPurposeKind.Notion -> badge("NO")
    LocalPurposeKind.Dropbox -> badge("DB")
    LocalPurposeKind.Amazon -> badge("AZ")
    LocalPurposeKind.Ebay -> badge("EB")
    LocalPurposeKind.PayPal -> badge("PP")
    LocalPurposeKind.Wikipedia -> badge("WK")
    LocalPurposeKind.Qwen -> glyph(R.drawable.ic_purpose_brand_qwen)
    LocalPurposeKind.Kimi -> badge("KM")
    LocalPurposeKind.Doubao -> badge("DO")
    LocalPurposeKind.Yuanbao -> badge("YB")
    LocalPurposeKind.Zhipu -> glyph(R.drawable.ic_purpose_brand_zhipu)
    LocalPurposeKind.Kuaishou -> badge("KS")
    LocalPurposeKind.Weibo -> badge("WB")
    LocalPurposeKind.Zhihu -> badge("ZH")
    LocalPurposeKind.Douban -> badge("DN")
    LocalPurposeKind.MangoTV -> badge("MT")
    LocalPurposeKind.QQMusic -> badge("QM")
    LocalPurposeKind.Kugou -> badge("KG")
    LocalPurposeKind.Kuwo -> badge("KW")
    LocalPurposeKind.Jd -> badge("JD")
    LocalPurposeKind.Pinduoduo -> badge("PDD")
    LocalPurposeKind.Meituan -> badge("ME")
    LocalPurposeKind.Eleme -> badge("EL")
    LocalPurposeKind.Alipay -> badge("AL")
    LocalPurposeKind.Amap -> badge("AM")
    LocalPurposeKind.Didi -> badge("DD")
    LocalPurposeKind.Ctrip -> badge("CT")
    LocalPurposeKind.Fliggy -> badge("FL")
    LocalPurposeKind.Railway -> badge("CR")
    LocalPurposeKind.Wps -> badge("WPS")
    LocalPurposeKind.Feishu -> badge("FS")
    LocalPurposeKind.Dingtalk -> badge("DT")
    LocalPurposeKind.TencentMeeting -> badge("TM")
    LocalPurposeKind.AliDrive -> badge("AD")
    LocalPurposeKind.Quark -> badge("QU")
    LocalPurposeKind.Xunlei -> badge("XL")
    LocalPurposeKind.Huawei -> badge("HW")
    LocalPurposeKind.Xiaomi -> badge("XM")
    LocalPurposeKind.OpenAI -> glyph(R.drawable.ic_purpose_brand_openai)
    LocalPurposeKind.Claude -> glyph(R.drawable.ic_purpose_brand_claude)
    LocalPurposeKind.Gemini -> glyph(R.drawable.ic_purpose_brand_gemini)
    LocalPurposeKind.YouTube -> badge("YT")
    LocalPurposeKind.Netflix -> badge("NF")
    LocalPurposeKind.DisneyPlus -> badge("D+")
}

/** Non-interactive fixed-size decoration; the enclosing row owns touch and TalkBack. */
internal fun purposeServiceIcon(context: Context, purpose: LocalPurposeKind?, sizeDp: Int = 36): View {
    require(sizeDp > 0)
    val density = context.resources.displayMetrics.density
    val side = (sizeDp * density).roundToInt().coerceAtLeast(1)
    val foreground = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val surface = context.resolveThemedColor(R.attr.colorSubtlePill)
    val content = iconSpec(purpose)
    return FrameLayout(context).apply {
        layoutParams = ViewGroup.LayoutParams(side, side)
        background = GradientDrawable().apply {
            cornerRadius = (sizeDp * .22f).coerceAtMost(8f) * density
            setColor(surface)
        }
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        isClickable = false
        isFocusable = false
        when (content) {
            is PurposeIconSpec.Glyph -> {
                val glyphSize = (.58f * side).roundToInt().coerceAtLeast(1)
                addView(ImageView(context).apply {
                    scaleType = ImageView.ScaleType.FIT_CENTER
                    setImageDrawable(androidx.appcompat.content.res.AppCompatResources.getDrawable(context, content.drawable))
                    imageTintList = ColorStateList.valueOf(foreground)
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }, FrameLayout.LayoutParams(glyphSize, glyphSize, Gravity.CENTER))
            }
            is PurposeIconSpec.Monogram -> addView(TextView(context).apply {
                text = content.text
                setTextColor(foreground)
                gravity = Gravity.CENTER
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                includeFontPadding = false
                setSingleLine(true)
                // Fixed decorative glyph sizing only. The enclosing service
                // label remains scalable; three-letter marks never need ellipsis.
                setTextSize(TypedValue.COMPLEX_UNIT_DIP, sizeDp * when (content.text.length) {
                    1 -> .44f
                    2 -> .37f
                    else -> .30f
                })
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        }
    }
}
