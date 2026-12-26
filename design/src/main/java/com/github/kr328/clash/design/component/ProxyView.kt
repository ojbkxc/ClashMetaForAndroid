package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import com.github.kr328.clash.common.compat.getDrawableCompat
import kotlin.math.ceil

class ProxyView(
    context: Context,
    config: ProxyViewConfig,
) : View(context) {

    init {
        background = context.getDrawableCompat(config.clickableBackground)
    }

    var state: ProxyViewState? = null
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG)

    constructor(context: Context) : this(context, ProxyViewConfig(context, 2))

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val state = state ?: return super.onMeasure(widthMeasureSpec, heightMeasureSpec)

        val width = when (MeasureSpec.getMode(widthMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> resources.displayMetrics.widthPixels
            MeasureSpec.AT_MOST, MeasureSpec.EXACTLY -> MeasureSpec.getSize(widthMeasureSpec)
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        // Use FontMetrics so CJK glyphs and large system fonts are never clipped vertically
        textPaint.textSize = state.config.textSize
        val titleFm = textPaint.fontMetrics
        val titleHeight = ceil(titleFm.descent - titleFm.ascent)

        textPaint.textSize = state.config.subtitleTextSize
        val subFm = textPaint.fontMetrics
        val subHeight = ceil(subFm.descent - subFm.ascent)

        val expectedHeight = (state.config.layoutPadding * 2 +
            state.config.contentPadding * 2 +
            titleHeight +
            subHeight +
            state.config.textMargin * 0.5f).toInt()

        val height = when (MeasureSpec.getMode(heightMeasureSpec)) {
            MeasureSpec.UNSPECIFIED -> expectedHeight
            MeasureSpec.AT_MOST, MeasureSpec.EXACTLY ->
                expectedHeight.coerceAtMost(MeasureSpec.getSize(heightMeasureSpec))
            else -> throw IllegalArgumentException("invalid measure spec")
        }

        setMeasuredDimension(width, height)
    }

    override fun draw(canvas: Canvas) {
        val state = state ?: return super.draw(canvas)

        if (state.update(false)) {
            postInvalidate()
        }

        val width = width.toFloat()
        val height = height.toFloat()
        val pad = state.config.layoutPadding
        val radius = state.config.cardRadius

        val paint = state.paint
        val path = state.path
        val rectF = state.rectF

        rectF.set(pad, pad, width - pad, height - pad)
        path.reset()
        path.addRoundRect(rectF, radius, radius, Path.Direction.CW)

        paint.reset()
        paint.isAntiAlias = true
        paint.style = Paint.Style.FILL
        paint.color = state.background
        canvas.drawPath(path, paint)

        // Flat hairline border on unselected cards (ChatGPT aesthetic)
        if (!state.isSelected) {
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = state.config.strokeWidth
            paint.color = state.config.cardStrokeColor
            val halfStroke = state.config.strokeWidth / 2f
            rectF.set(pad + halfStroke, pad + halfStroke, width - pad - halfStroke, height - pad - halfStroke)
            canvas.drawRoundRect(rectF, radius, radius, paint)
        }

        canvas.save()
        canvas.clipPath(path)
        super.draw(canvas)
        canvas.restore()
    }

    fun updateState(snap: Boolean): Boolean {
        return state?.update(snap) ?: false
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)

        val state = state ?: return
        val cfg = state.config
        val width = width.toFloat()
        val height = height.toFloat()
        val pad = cfg.layoutPadding
        val cPad = cfg.contentPadding

        val innerLeft = pad + cPad
        val innerRight = width - pad - cPad

        // Draw delay pill badge on the right when delay > 0
        var reservedRight = 0f
        if (state.delayText.isNotEmpty()) {
            textPaint.textSize = cfg.delayTextSize
            textPaint.isFakeBoldText = true
            val textW = textPaint.measureText(state.delayText)
            val fm = textPaint.fontMetrics
            val badgeW = textW + cfg.badgePaddingH * 2
            val badgeH = (fm.descent - fm.ascent) + cfg.badgePaddingV * 2
            val badgeRight = innerRight
            val badgeLeft = badgeRight - badgeW
            val badgeTop = (height - badgeH) / 2f
            val badgeBottom = badgeTop + badgeH

            if (state.delayBadgeBg != 0) {
                state.paint.reset()
                state.paint.isAntiAlias = true
                state.paint.style = Paint.Style.FILL
                state.paint.color = state.delayBadgeBg
                state.rectF.set(badgeLeft, badgeTop, badgeRight, badgeBottom)
                canvas.drawRoundRect(state.rectF, cfg.badgeRadius, cfg.badgeRadius, state.paint)
            }

            textPaint.color = if (state.delayTextColor != 0) state.delayTextColor else state.controls
            val baseline = badgeTop + cfg.badgePaddingV - fm.ascent
            canvas.drawText(state.delayText, badgeLeft + cfg.badgePaddingH, baseline, textPaint)
            textPaint.isFakeBoldText = false

            reservedRight = badgeW + cfg.textMargin
        }

        val maxTextWidth = (innerRight - innerLeft - reservedRight).coerceAtLeast(0f)

        // Compute vertical layout cleanly from font metrics
        textPaint.textSize = cfg.textSize
        val titleFm = textPaint.fontMetrics
        val titleH = titleFm.descent - titleFm.ascent

        textPaint.textSize = cfg.subtitleTextSize
        val subFm = textPaint.fontMetrics
        val subH = subFm.descent - subFm.ascent

        val gap = cfg.textMargin * 0.35f
        val blockTop = (height - (titleH + gap + subH)) / 2f

        // Title with clean ellipsis
        textPaint.textSize = cfg.textSize
        textPaint.isFakeBoldText = state.isSelected
        textPaint.color = state.controls
        val ellipsizedTitle = TextUtils.ellipsize(
            state.title,
            textPaint,
            maxTextWidth,
            TextUtils.TruncateAt.END
        )
        canvas.drawText(
            ellipsizedTitle,
            0,
            ellipsizedTitle.length,
            innerLeft,
            blockTop - titleFm.ascent,
            textPaint
        )
        textPaint.isFakeBoldText = false

        // Subtitle with clean ellipsis
        textPaint.textSize = cfg.subtitleTextSize
        textPaint.color = state.subtitleColor
        val ellipsizedSubtitle = TextUtils.ellipsize(
            state.subtitle,
            textPaint,
            maxTextWidth,
            TextUtils.TruncateAt.END
        )
        canvas.drawText(
            ellipsizedSubtitle,
            0,
            ellipsizedSubtitle.length,
            innerLeft,
            blockTop + titleH + gap - subFm.ascent,
            textPaint
        )
    }
}