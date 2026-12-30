package org.kalangos.kalango_link

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import io.flutter.view.TextureRegistry
import org.json.JSONObject
import java.nio.ByteBuffer
import kotlin.concurrent.thread

/**
 * Mostra numa textura do Flutter a tela de um computador, vinda do núcleo.
 * [onState] recebe os avisos do núcleo (`start` e `size`) e um `end`.
 */
class ScreenPlayer(private val texture: TextureRegistry.SurfaceProducer, private val onState: (String) -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val link: LocalLink

    /** Descritor para o núcleo (`screen-view`). */
    val fd: Int
    val id get() = texture.id()

    init {
        val (ours, theirs) = LocalLink.open()
        link = ours
        fd = theirs
        thread(name = "tela-recebendo") { run() }
    }

    /** Manda um toque ou tecla (JSON de `Control::Input`). */
    fun send(input: String) {
        link.write(LocalLink.CONTROL, ByteBuffer.wrap(input.toByteArray()))
    }

    fun stop() = link.stop()

    private fun run() {
        var decoder: Decoder? = null
        try {
            while (true) {
                val packet = link.read() ?: break
                if (packet.kind == LocalLink.CONTROL) {
                    val text = String(packet.body)
                    val control = JSONObject(text)
                    if (control.optString("c") == "size") {
                        decoder?.stop()
                        decoder = Decoder(texture, control.getInt("width"), control.getInt("height"))
                    }
                    main.post { onState(text) }
                } else {
                    decoder?.push(packet.body)
                }
            }
        } catch (e: Exception) {
            Log.w("KalangOSLink", "a imagem parou", e)
            // Decodificador perdido ou vídeo estranho: termina.
        }
        decoder?.stop()
        link.close()
        main.post {
            texture.release()
            onState("""{"c":"end"}""")
        }
    }

    /** Um `MediaCodec` para um tamanho de imagem. */
    private class Decoder(texture: TextureRegistry.SurfaceProducer, width: Int, height: Int) {
        private val codec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)

        @Volatile
        private var running = true
        private val show: Thread

        init {
            texture.setSize(width, height)
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 2 * 1024 * 1024)
                setInteger(MediaFormat.KEY_PRIORITY, 0)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            }
            try {
                codec.configure(format, texture.surface, null, 0)
                codec.start()
            } catch (e: Exception) {
                codec.release()
                throw e
            }
            // Noutra thread: a imagem aparece sem esperar a próxima chegar.
            show = thread(name = "tela-mostrando") {
                val info = MediaCodec.BufferInfo()
                try {
                    while (running) {
                        val index = codec.dequeueOutputBuffer(info, 50_000)
                        if (index >= 0) codec.releaseOutputBuffer(index, true)
                    }
                } catch (_: IllegalStateException) {
                    running = false
                }
            }
        }

        fun push(image: ByteArray) {
            while (running) {
                val index = codec.dequeueInputBuffer(50_000)
                if (index < 0) continue
                requireNotNull(codec.getInputBuffer(index)).put(image)
                codec.queueInputBuffer(index, 0, image.size, System.nanoTime() / 1000, 0)
                return
            }
            error("decodificador parado")
        }

        fun stop() {
            running = false
            show.join()
            runCatching { codec.stop() }
            codec.release()
        }
    }
}
