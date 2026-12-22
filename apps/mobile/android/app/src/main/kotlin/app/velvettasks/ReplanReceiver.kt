package app.velvettasks

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.work.ExistingWorkPolicy
import app.velvettasks.android.VelvetAndroidPlugin
import java.time.LocalDate
import java.time.ZoneId

/**
 * Plans the reminders again with no app open, when an occurrence of a task that
 * keeps reminding has ended (velvet_android's `replanAt`), after a restart
 * (Android forgets that alarm), and on a new day while a widget is placed: its
 * labels change, and a missed repeat moves on.
 */
class ReplanReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // The labels at once; the tasks follow when Dart has run.
        if (intent.action == ACTION_NEW_DAY) VelvetAndroidPlugin.refreshWidgets(context)
        DartWork.enqueue(context, "velvet.replan", ExistingWorkPolicy.REPLACE)
    }

    companion object {
        private const val ACTION_NEW_DAY = "app.velvettasks.NEW_DAY"

        /** Doesn't wake the phone: it comes when the screen next goes on. */
        fun atNewDay(context: Context) {
            val midnight = LocalDate.now().plusDays(1).atStartOfDay(ZoneId.systemDefault())
            val intent = PendingIntent.getBroadcast(
                context, 0, Intent(context, ReplanReceiver::class.java).setAction(ACTION_NEW_DAY),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val alarms = context.getSystemService(Context.ALARM_SERVICE) as AlarmManager
            // The shortest window Android allows; an exact alarm needs a permission.
            alarms.setWindow(AlarmManager.RTC, midnight.toInstant().toEpochMilli(), 10 * 60_000L, intent)
        }
    }
}
