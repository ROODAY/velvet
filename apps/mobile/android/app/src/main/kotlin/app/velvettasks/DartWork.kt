package app.velvettasks

import android.content.Context
import android.os.Build
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import dev.fluttercommunity.workmanager.BackgroundWorker
import dev.fluttercommunity.workmanager.buildTaskInputData

/**
 * Starts a task of background.dart's `callbackDispatcher` from native code:
 * what `Workmanager().registerOneOffTask` does, without Dart running. The
 * worker waits for Dart to finish, and WorkManager runs it again if the
 * process is killed midway, so a task may run twice.
 */
object DartWork {
    fun enqueue(
        context: Context,
        task: String,
        policy: ExistingWorkPolicy,
        input: Map<String, Any?>? = null,
    ) {
        val request = OneTimeWorkRequestBuilder<BackgroundWorker>()
            .setInputData(buildTaskInputData(task, input))
        // Before Android 12 expedited work needs a foreground notification,
        // which the worker doesn't have.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            request.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
        }
        WorkManager.getInstance(context).enqueueUniqueWork(task, policy, request.build())
    }
}
