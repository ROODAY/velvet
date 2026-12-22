package app.velvettasks

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.work.ExistingWorkPolicy

/**
 * An occurrence of a task that keeps reminding has ended (velvet_android's
 * `replanAt`): plan the reminders again, with no app open.
 */
class ReplanReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) =
        DartWork.enqueue(context, "velvet.replan", ExistingWorkPolicy.REPLACE)
}
