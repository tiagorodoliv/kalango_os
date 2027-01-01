package org.kalangos.kalango_link

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.provider.Settings
import androidx.lifecycle.Lifecycle
import io.flutter.embedding.android.FlutterActivity
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry

/** Canal `kalangos/screen`: ver a tela de um computador e mostrar a deste celular. */
class Screens(private val activity: FlutterActivity, messenger: BinaryMessenger, private val textures: TextureRegistry) {
    private val channel = MethodChannel(messenger, "kalangos/screen").apply { setMethodCallHandler(::onCall) }
    private var player: ScreenPlayer? = null

    /** Pedido esperando a pessoa responder às perguntas do sistema. */
    private var asking: Pair<String, MethodChannel.Result>? = null

    init {
        ScreenShareService.onControl = { on -> channel.invokeMethod("control", on) }
    }

    private fun onCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "view" -> {
                player?.stop()
                lateinit var opened: ScreenPlayer
                opened = ScreenPlayer(textures.createSurfaceProducer()) { state ->
                    // Os avisos de uma tela já trocada não interessam.
                    if (player === opened) channel.invokeMethod("state", state)
                }
                player = opened
                result.success(mapOf("texture" to opened.id, "fd" to opened.fd))
            }
            "input" -> {
                player?.send(call.arguments as String)
                result.success(null)
            }
            "leave" -> {
                player?.stop()
                player = null
                result.success(null)
            }
            "share" -> share(call.arguments as String, result)
            "stop" -> {
                ScreenShareService.stop()
                result.success(null)
            }
            // Na tela, a pergunta já aparece no app.
            "asked" -> {
                val visible = activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)
                if (!visible) AskNotice.show(activity, call.arguments as String)
                result.success(null)
            }
            "askClosed" -> {
                AskNotice.hide(activity)
                result.success(null)
            }
            "controlActive" -> result.success(ControlService.active)
            "openControlSettings" -> {
                activity.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    // ------------------------------------------------------------- mostrar

    private fun share(name: String, result: MethodChannel.Result) {
        asking?.second?.success(null)
        asking = name to result
        val permission = Manifest.permission.POST_NOTIFICATIONS
        // Sem as notificações a pessoa não teria o "Parar" fora do app. Recusar
        // não impede: o Android mostra o próprio aviso.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            activity.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED
        ) {
            activity.requestPermissions(arrayOf(permission), NOTIFICATIONS)
        } else {
            askSystem()
        }
    }

    /** Resposta sobre as notificações (qualquer uma): segue. */
    fun onPermission(code: Int) {
        if (code == NOTIFICATIONS && asking != null) askSystem()
    }

    private fun askSystem() {
        val manager = activity.getSystemService(MediaProjectionManager::class.java)
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // A tela toda: "um app só" deixaria os toques fora do lugar.
            manager.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
        } else {
            manager.createScreenCaptureIntent()
        }
        @Suppress("DEPRECATION")
        activity.startActivityForResult(intent, CAPTURE)
    }

    fun onResult(request: Int, code: Int, data: Intent?) {
        if (request != CAPTURE) return
        val (name, result) = asking ?: return
        asking = null
        if (code != android.app.Activity.RESULT_OK || data == null) {
            result.success(null)
        } else {
            ScreenShareService.start(activity, ScreenShareService.Request(code, data, name, result::success))
        }
    }

    /** A tela do app acabou; a captura, se houver, continua no serviço. */
    fun dispose() {
        AskNotice.hide(activity)
        player?.stop()
        player = null
        asking?.second?.success(null)
        asking = null
        channel.setMethodCallHandler(null)
    }

    private companion object {
        const val CAPTURE = 2
        const val NOTIFICATIONS = 3
    }
}
