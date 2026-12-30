package org.kalangos.kalango_link

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Bundle
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer
import kotlin.concurrent.thread

/** Codifica em H.264 o que for desenhado em [surface] e manda para o [link]. */
class ScreenEncoder(width: Int, height: Int, private val link: LocalLink, private val onFail: () -> Unit) {
    private val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    val surface: Surface

    @Volatile
    private var running = true
    private val drain: Thread

    init {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, 4_000_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, FPS)
            setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, FPS.toFloat())
            // Imagens completas só quando o núcleo pede (ou a cada 10 s).
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10)
            // Tela parada: repete, e a qualidade da imagem termina de subir.
            setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000)
            setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            setInteger(MediaFormat.KEY_LATENCY, 1)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
        }
        try {
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            surface = codec.createInputSurface()
            codec.start()
        } catch (e: Exception) {
            codec.release()
            throw e
        }
        drain = thread(name = "tela-video") { run() }
    }

    /** A próxima imagem não dependerá das anteriores. */
    fun requestKey() {
        runCatching { codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
    }

    fun stop() {
        running = false
        drain.join()
        runCatching { codec.stop() }
        codec.release()
        surface.release()
    }

    private fun run() {
        val info = MediaCodec.BufferInfo()
        var header = ByteArray(0)
        try {
            while (running) {
                val index = codec.dequeueOutputBuffer(info, 50_000)
                if (index < 0) continue
                val data = requireNotNull(codec.getOutputBuffer(index))
                data.position(info.offset).limit(info.offset + info.size)
                val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                val sent = when {
                    info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0 -> {
                        header = ByteArray(info.size).also(data::get)
                        true
                    }
                    info.size == 0 -> true
                    !key -> link.write(LocalLink.VIDEO, data)
                    // Nem todo codificador põe o cabeçalho sozinho (e alguns recusam
                    // a configuração inteira com KEY_PREPEND_HEADER_TO_SYNC_FRAMES).
                    startsWithHeader(data) -> link.write(LocalLink.VIDEO_KEY, data)
                    else -> link.write(LocalLink.VIDEO_KEY, ByteBuffer.wrap(header), data)
                }
                codec.releaseOutputBuffer(index, false)
                if (!sent) return
            }
        } catch (e: IllegalStateException) {
            Log.w("KalangOSLink", "codificador perdido", e)
            // O sistema tomou o codificador (outro app, falta de memória).
            if (running) onFail()
        }
    }

    /** A imagem já começa por um SPS (tipo 7), depois do marcador de início. */
    private fun startsWithHeader(data: ByteBuffer): Boolean {
        val at = data.position()
        val mark = (0 until minOf(8, data.remaining())).firstOrNull { data.get(at + it) == 1.toByte() } ?: return false
        if (mark + 1 >= data.remaining()) return false
        val type = data.get(at + mark + 1).toInt() and 31
        // Pode vir antes um separador de imagens (9).
        return type == 7 || type == 9
    }

    private companion object {
        const val FPS = 30
    }
}
