package org.kalangos.kalango_link

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import org.json.JSONObject
import java.util.Locale
import kotlin.concurrent.thread
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Mostra a tela deste celular a um computador, depois de a pessoa aceitar no
 * app e no sistema. Enquanto roda há um aviso com "Parar", e o Android mantém
 * a conexão do app viva mesmo fora da tela.
 *
 * Termina quando: a pessoa para (aqui, no app ou no sistema), o celular é
 * bloqueado, o computador fecha a janela ou a conexão cai.
 */
class ScreenShareService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var link: LocalLink? = null
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var encoder: ScreenEncoder? = null
    private var size = 0 to 0
    private var ended = false

    private val rotation = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(id: Int) = Unit
        override fun onDisplayRemoved(id: Int) = Unit
        override fun onDisplayChanged(id: Int) {
            if (id == Display.DEFAULT_DISPLAY && !ended && videoSize().first != size) capture()
        }
    }
    private val screenOff = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = end()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val data = pending
        if (intent?.action == STOP || data == null || link != null) {
            // Quem veio de `startForegroundService` precisa virar primeiro plano.
            if (link == null) end()
            if (intent?.action == STOP) end()
            return START_NOT_STICKY
        }
        pending = null
        try {
            startForeground(NOTICE, notice(data.name), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
            val manager = getSystemService(MediaProjectionManager::class.java)
            projection = requireNotNull(manager.getMediaProjection(data.code, data.data)).apply {
                registerCallback(object : MediaProjection.Callback() {
                    override fun onStop() = end()
                }, main)
            }
            val (ours, theirs) = LocalLink.open()
            link = ours
            running = this
            thread(name = "tela-toques") { listen(ours) }
            capture()
            getSystemService(DisplayManager::class.java).registerDisplayListener(rotation, main)
            registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF))
            ControlService.onChange = { on -> main.post { tellControl(on) } }
            tellControl(ControlService.active)
            data.ready(theirs)
        } catch (e: Exception) {
            Log.w("KalangOSLink", "a captura não começou", e)
            data.ready(null)
            end()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        end()
        super.onDestroy()
    }

    /** Tamanho do vídeo, e a densidade da tela. */
    private fun videoSize(): Pair<Pair<Int, Int>, Int> {
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION") // o substituto só existe a partir do Android 11
        getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(metrics)
        val scale = (MAX_SIDE.toFloat() / max(metrics.widthPixels, metrics.heightPixels)).coerceAtMost(1f)
        // Múltiplos de 16: todo codificador aceita.
        val side = { px: Int -> max(1, (px * scale / 16).roundToInt()) * 16 }
        return (side(metrics.widthPixels) to side(metrics.heightPixels)) to metrics.densityDpi
    }

    /** Começa a captura, ou a refaz no tamanho novo quando o celular gira. */
    private fun capture() {
        val link = link ?: return
        val (now, dpi) = videoSize()
        val (width, height) = now
        val shown = display
        // A imagem de um tamanho não pode chegar depois do aviso do outro.
        shown?.surface = null
        encoder?.stop()
        encoder = null
        size = now
        link.write(JSONObject().put("c", "size").put("width", width).put("height", height))
        val next = try {
            ScreenEncoder(width, height, link) { main.post(::end) }
        } catch (e: Exception) {
            // No começo quem trata é o onStartCommand.
            if (shown == null) throw e
            Log.w("KalangOSLink", "a captura não recomeçou", e)
            return end()
        }
        encoder = next
        if (shown == null) {
            display = projection?.createVirtualDisplay(
                "KalangOS Link", width, height, dpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, next.surface, null, main,
            )
        } else {
            shown.resize(width, height, dpi)
            shown.surface = next.surface
        }
    }

    private fun tellControl(on: Boolean) {
        link?.write(JSONObject().put("c", "start").put("control", on))
        onControl?.invoke(on)
    }

    /** Toques e pedidos do computador, até ele fechar. */
    private fun listen(link: LocalLink) {
        while (true) {
            val packet = link.read() ?: break
            if (packet.kind != LocalLink.CONTROL) continue
            val control = runCatching { JSONObject(String(packet.body)) }.getOrNull() ?: continue
            main.post {
                if (ended) return@post
                when (control.optString("c")) {
                    "need-key" -> encoder?.requestKey()
                    "input" -> ControlService.apply(control)
                }
            }
        }
        link.close()
        main.post(::end)
    }

    private fun end() {
        if (ended) return
        ended = true
        if (running === this) {
            running = null
            ControlService.onChange = null
            ControlService.release()
            getSystemService(DisplayManager::class.java).unregisterDisplayListener(rotation)
            runCatching { unregisterReceiver(screenOff) }
        }
        link?.stop()
        display?.release()
        encoder?.stop()
        projection?.stop()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun notice(name: String): Notification {
        val pt = Locale.getDefault().language == "pt"
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, if (pt) "Tela sendo mostrada" else "Screen being shown", NotificationManager.IMPORTANCE_DEFAULT)
                .apply { setSound(null, null) },
        )
        val stop = PendingIntent.getService(
            this, 0, Intent(this, ScreenShareService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE,
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_tela)
            .setContentTitle(if (pt) "$name está vendo esta tela" else "$name is seeing this screen")
            .setContentIntent(open)
            .setOngoing(true)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(Notification.Action.Builder(null, if (pt) "Parar" else "Stop", stop).build())
            .build()
    }

    /** O que a pessoa autorizou no sistema, à espera do serviço. */
    class Request(val code: Int, val data: Intent, val name: String, val ready: (Int?) -> Unit)

    companion object {
        private const val STOP = "org.kalangos.link.PARAR_TELA"
        private const val CHANNEL = "tela"
        private const val NOTICE = 1
        private const val MAX_SIDE = 1600

        private var pending: Request? = null
        private var running: ScreenShareService? = null

        /** Avisa o app quando o controle é ligado ou desligado. */
        var onControl: ((Boolean) -> Unit)? = null

        /** Começa a mostrar; [Request.ready] recebe a ponta do núcleo, ou nulo. */
        fun start(context: Context, request: Request) {
            pending = request
            context.startForegroundService(Intent(context, ScreenShareService::class.java))
        }

        fun stop() {
            running?.end()
        }
    }
}
