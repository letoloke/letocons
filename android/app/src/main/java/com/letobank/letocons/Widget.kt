package com.letobank.letocons

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews
import java.time.LocalDate

/** Home-screen widget: one tap opens the app with the quick "add reading" dialog. */
class LetoconsWidgetProvider : AppWidgetProvider() {

    override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
        for (id in appWidgetIds) appWidgetManager.updateAppWidget(id, buildViews(context))
    }

    companion object {
        fun refreshAll(context: Context) {
            try {
                val mgr = AppWidgetManager.getInstance(context)
                val ids = mgr.getAppWidgetIds(ComponentName(context, LetoconsWidgetProvider::class.java))
                if (ids.isEmpty()) return
                for (id in ids) mgr.updateAppWidget(id, buildViews(context))
            } catch (_: Exception) {
            }
        }

        private fun buildViews(context: Context): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget_letocons)
            val data = Store.load(context)
            val lang = loadLanguage(context)
            setProtectedStrings(buildList {
                for (m in data.meters) { add(m.name); m.serial?.let { add(it) }; m.location?.let { add(it) } }
                for (p in data.photos) add(p.originalName)
            })
            val meter = data.meters.filter { !it.archived }.sortedBy { it.sortOrder }.firstOrNull { m ->
                m.registers.any { it.enabled && it.readings.isNotEmpty() }
            } ?: data.meters.firstOrNull { !it.archived }
            val summary = if (meter == null) {
                trIn(lang, context.getString(R.string.widget_empty))
            } else {
                val reg = Store.defaultRegister(meter)
                val last = reg?.readings?.maxByOrNull { it.date }
                val valText = if (last != null) "${fmtQty(last.value, meter.readingDecimals)} ${kindUnit(meter.kind)}" else trIn(lang, "sin lecturas")
                val dateText = last?.let { parseDateLoose(it.date)?.let { d -> fmtDm(d) } } ?: ""
                val days = last?.let { parseDateLoose(it.date)?.let { d -> java.time.temporal.ChronoUnit.DAYS.between(d, LocalDate.now()).toInt() } } ?: 0
                val status = if (last == null) "" else if (days >= 2) trIn(lang, " · ⚠ $days días") else trIn(lang, " · al día")
                "${meter.name}: $valText $dateText$status"
            }
            views.setTextViewText(R.id.widget_summary, trIn(lang, summary))
            views.setTextViewText(R.id.widget_action, trIn(lang, context.getString(R.string.widget_action)))
            val intent = Intent(context, MainActivity::class.java).apply {
                action = MainActivity.ACTION_QUICK_READING
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            }
            val pending = PendingIntent.getActivity(
                context, 1001, intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            views.setOnClickPendingIntent(R.id.widget_root, pending)
            views.setOnClickPendingIntent(R.id.widget_action, pending)
            return views
        }
    }
}
