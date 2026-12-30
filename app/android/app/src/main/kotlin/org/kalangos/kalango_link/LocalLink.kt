package org.kalangos.kalango_link

import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer

/**
 * Ligação com o núcleo durante uma tela remota, com os pacotes de
 * `link/src/screen.rs`: tamanho (4 bytes), tipo (1 byte) e conteúdo.
 *
 * [stop] pode vir de qualquer thread; só quem lê chama [close], no fim, para o
 * número do descritor não ser reaproveitado durante uma leitura.
 */
class LocalLink private constructor(private val fd: ParcelFileDescriptor) {
    private val input = DataInputStream(BufferedInputStream(FileInputStream(fd.fileDescriptor), 256 * 1024))
    private val output = FileOutputStream(fd.fileDescriptor)
    private var closed = false

    /** Um pacote: tipo e conteúdo. */
    class Packet(val kind: Int, val body: ByteArray)

    /** O próximo pacote, ou nulo quando o outro lado fechou. */
    fun read(): Packet? = try {
        val size = input.readInt()
        val kind = input.readUnsignedByte()
        if (size !in 0..MAX_UNIT) null else Packet(kind, ByteArray(size).also(input::readFully))
    } catch (_: IOException) {
        null
    }

    /** Escreve um pacote; `false` se a ligação acabou. */
    @Synchronized
    fun write(kind: Int, vararg parts: ByteBuffer): Boolean {
        if (closed) return false
        val size = parts.sumOf { it.remaining() }
        val packet = ByteBuffer.allocate(5 + size).putInt(size).put(kind.toByte())
        parts.forEach(packet::put)
        return try {
            output.write(packet.array())
            true
        } catch (_: IOException) {
            false
        }
    }

    fun write(control: JSONObject): Boolean = write(CONTROL, ByteBuffer.wrap(control.toString().toByteArray()))

    /** Acorda quem lê e avisa o núcleo. */
    @Synchronized
    fun stop() {
        if (!closed) runCatching { Os.shutdown(fd.fileDescriptor, OsConstants.SHUT_RDWR) }
    }

    @Synchronized
    fun close() {
        stop()
        closed = true
        runCatching { fd.close() }
    }

    companion object {
        const val VIDEO = 0
        const val VIDEO_KEY = 1
        const val CONTROL = 2
        private const val MAX_UNIT = 2 * 1024 * 1024

        /** A ponta deste lado e o descritor da outra, que passa a ser do núcleo. */
        fun open(): Pair<LocalLink, Int> {
            val (ours, theirs) = ParcelFileDescriptor.createSocketPair()
            return LocalLink(ours) to theirs.detachFd()
        }
    }
}
