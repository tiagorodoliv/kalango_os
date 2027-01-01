package org.kalangos.kalango_link

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import java.util.Locale

/** Aviso de que um computador quer ver esta tela, com o app fora da tela. */
object AskNotice {
    private const val CHANNEL = "pedido"
    private const val NOTICE = 2

    /** O pedido vale 2 minutos (`PERSON_TIMEOUT` em `link/src/channel.rs`). */
    private const val LIMIT = 120_000L

    fun show(context: Context, name: String) {
        val pt = Locale.getDefault().language == "pt"
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL, if (pt) "Pedidos para ver a tela" else "Requests to see the screen",
                NotificationManager.IMPORTANCE_HIGH,
            ),
        )
        val notice = Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_tela)
            .setContentTitle(if (pt) "$name quer ver esta tela" else "$name wants to see this screen")
            .setContentText(if (pt) "Toque para responder" else "Tap to answer")
            .setContentIntent(openApp(context))
            .setAutoCancel(true)
            .setTimeoutAfter(LIMIT)
            .build()
        manager.notify(NOTICE, notice)
    }

    fun hide(context: Context) = context.getSystemService(NotificationManager::class.java).cancel(NOTICE)

    /** Traz o app como ele estava, igual ao ícone dele. */
    fun openApp(context: Context): PendingIntent = PendingIntent.getActivity(
        context, 0, context.packageManager.getLaunchIntentForPackage(context.packageName)!!, PendingIntent.FLAG_IMMUTABLE,
    )
}
