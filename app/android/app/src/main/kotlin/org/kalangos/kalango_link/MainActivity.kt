package org.kalangos.kalango_link

import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import android.webkit.MimeTypeMap
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors

/**
 * O que só o Android faz: nome do aparelho, escolher e publicar arquivos,
 * receber o que vem da folha de compartilhar e do QR code. A busca na rede
 * está em [Discovery] e a tela remota em [Screens].
 */
class MainActivity : FlutterActivity() {
    private val main = Handler(Looper.getMainLooper())
    private val files = Executors.newSingleThreadExecutor()
    private var channel: MethodChannel? = null
    private var picking: MethodChannel.Result? = null
    private var screens: Screens? = null

    /** O que chegou por intent antes de o app pedir. */
    private var pending: Map<String, Any?>? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        current = this
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        screens = Screens(this, messenger, flutterEngine.renderer)
        EventChannel(messenger, "kalangos/discovery").setStreamHandler(Discovery(applicationContext))
        channel = MethodChannel(messenger, "kalangos/device").apply {
            setMethodCallHandler { call, result ->
                when (call.method) {
                    "info" -> result.success(
                        mapOf(
                            "name" to (Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
                                ?: Build.MODEL),
                            "data" to File(filesDir, "link").path,
                            // No mesmo disco dos dados, fora do alcance de outros apps.
                            "incoming" to File(filesDir, "recebendo").path,
                        ),
                    )
                    "pick" -> pick(result)
                    "publish" -> inBackground(result) { publish(File(call.arguments as String)) }
                    "discard" -> inBackground(result) { discard(call.arguments as List<*>) }
                    "open" -> result.success(open(Uri.parse(call.arguments as String)))
                    "takeShared" -> {
                        result.success(pending)
                        pending = null
                    }
                    else -> result.notImplemented()
                }
            }
        }
        // Recriada pelo sistema, a tela traz o intent antigo: não repetir.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) receive(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        screens?.dispose()
        screens = null
        // Reaberto depressa, a tela nova nasce antes de esta acabar.
        if (current === this) {
            current = null
            runCatching { Core.leave() }.onFailure { Log.w("KalangOSLink", "o núcleo não soube que o app fechou", it) }
        }
        super.cleanUpFlutterEngine(flutterEngine)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        screens?.onPermission(requestCode)
    }

    private fun <T> inBackground(result: MethodChannel.Result, work: () -> T) {
        files.execute {
            val answer = runCatching(work)
            main.post {
                // O canal não aceita Unit (derruba o app): sem valor = null.
                answer.fold({ result.success(it.takeUnless { v -> v == Unit }) }, { result.error("files", it.message, null) })
            }
        }
    }

    // ------------------------------------------------------------ escolher

    private fun pick(result: MethodChannel.Result) {
        picking?.success(emptyList<String>())
        picking = result
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        @Suppress("DEPRECATION")
        startActivityForResult(intent, PICK)
    }

    @Deprecated("A FlutterActivity não oferece a API nova")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        screens?.onResult(requestCode, resultCode, data)
        if (requestCode != PICK) return
        val result = picking ?: return
        picking = null
        val clip = data?.clipData
        val uris = when {
            resultCode != Activity.RESULT_OK -> emptyList()
            clip != null -> (0 until clip.itemCount).map { clip.getItemAt(it).uri }
            else -> listOfNotNull(data?.data)
        }
        inBackground(result) { copyIn(uris) }
    }

    /**
     * Copia para a área do app: o núcleo lê arquivos, não `content://`, e a
     * permissão de leitura pode acabar antes do envio.
     */
    private fun copyIn(uris: List<Uri>): List<String> = uris.map { uri ->
        // Só content://: um file:// de outro app poderia apontar para os
        // arquivos internos deste (a chave do aparelho).
        require(uri.scheme == "content" && uri.authority?.contains(packageName) != true) { "origem não aceita" }
        val dir = File(File(cacheDir, "enviando"), UUID.randomUUID().toString()).apply { mkdirs() }
        val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
        val target = File(dir, File(name ?: "arquivo").name.ifEmpty { "arquivo" })
        contentResolver.openInputStream(uri).use { input ->
            requireNotNull(input) { "arquivo indisponível" }
            target.outputStream().use { input.copyTo(it) }
        }
        target.path
    }

    /** Apaga cópias de [copyIn] já enviadas. */
    private fun discard(paths: List<*>) {
        val root = File(cacheDir, "enviando").canonicalFile
        for (path in paths) {
            val dir = File(path as String).canonicalFile.parentFile
            if (dir?.parentFile == root) dir.deleteRecursively()
        }
    }

    // ------------------------------------------------------------- receber

    /** Move um arquivo recebido para Downloads/KalangOS Link; devolve o URI. */
    private fun publish(file: File): String {
        val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, file.name)
            put(MediaStore.Downloads.MIME_TYPE, mime)
            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/KalangOS Link")
            // Invisível para os outros apps até a cópia terminar.
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = requireNotNull(contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
        try {
            contentResolver.openOutputStream(uri).use { out ->
                file.inputStream().use { it.copyTo(requireNotNull(out)) }
            }
            contentResolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        } catch (e: Exception) {
            contentResolver.delete(uri, null, null)
            throw e
        }
        file.delete()
        file.parentFile?.delete()
        return uri.toString()
    }

    private fun open(uri: Uri): Boolean = runCatching {
        startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    }.isSuccess

    /** Folha de compartilhar ou QR code. */
    private fun receive(intent: Intent) {
        if (intent.action == Intent.ACTION_VIEW) {
            deliver(mapOf("invite" to intent.dataString))
            return
        }
        @Suppress("DEPRECATION")
        val uris = when (intent.action) {
            Intent.ACTION_SEND -> listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
            Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
            else -> return
        }
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        files.execute {
            val copies = runCatching { copyIn(uris) }
            val paths = copies.getOrDefault(emptyList())
            val content = mapOf(
                "paths" to paths,
                "text" to if (paths.isEmpty()) text else null,
                // Sem isto o app diria que enviou o que nem conseguiu ler.
                "failed" to copies.isFailure,
            )
            main.post { deliver(content) }
        }
    }

    private fun deliver(shared: Map<String, Any?>) {
        pending = shared
        channel?.invokeMethod("shared", null)
    }

    private companion object {
        /** A tela que o núcleo atende. */
        var current: MainActivity? = null
        const val PICK = 1
    }
}
