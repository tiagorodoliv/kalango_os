package org.kalangos.kalango_link

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Path
import android.os.Build
import android.os.Bundle
import android.util.DisplayMetrics
import android.view.KeyEvent
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.max

/**
 * Toca e escreve neste celular no lugar da pessoa, com o que vem de um
 * computador enquanto o [ScreenShareService] mostra a tela. A pessoa o liga na
 * Acessibilidade do Android. Não lê nem guarda nada da tela: só usa o campo em
 * foco para escrever nele.
 *
 * Tudo roda na thread principal.
 */
class ControlService : AccessibilityService() {
    override fun onServiceConnected() {
        instance = this
        onChange?.invoke(true)
    }

    override fun onDestroy() {
        if (instance === this) {
            instance = null
            onChange?.invoke(false)
        }
        super.onDestroy()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit
    override fun onInterrupt() = Unit

    private fun input(event: JSONObject) {
        val screen = DisplayMetrics()
        @Suppress("DEPRECATION")
        getSystemService(android.hardware.display.DisplayManager::class.java)
            .getDisplay(android.view.Display.DEFAULT_DISPLAY).getRealMetrics(screen)
        val x = (event.optDouble("x", 0.0) * (screen.widthPixels - 1)).toFloat()
        val y = (event.optDouble("y", 0.0) * (screen.heightPixels - 1)).toFloat()
        when (event.optString("i")) {
            "touch" -> when (event.optString("phase")) {
                "down" -> finger.down(x, y)
                "move" -> finger.move(x, y)
                "up" -> finger.up(x, y)
            }
            // O toque longo do Android.
            "secondary" -> finger.hold(x, y)
            "scroll" -> scroll.add(
                x, y,
                (event.optDouble("dx", 0.0) * screen.widthPixels).toFloat(),
                (event.optDouble("dy", 0.0) * screen.heightPixels).toFloat(),
                screen,
            )
            "text" -> write(event.optString("text"))
            "key" -> key(event.optString("key"), screen)
        }
    }

    // --------------------------------------------------------------- toques

    private val finger = Finger()

    /**
     * Um dedo acompanhando o mouse. O Android só aceita gestos prontos, então
     * cada trecho do caminho é um pedaço que continua o anterior.
     */
    private inner class Finger {
        private var stroke: GestureDescription.StrokeDescription? = null
        private var at = 0f to 0f
        private var target: Pair<Float, Float>? = null
        private var lifting = false
        private var busy = false

        val active get() = stroke != null

        fun down(x: Float, y: Float) {
            // Sobra de um toque que não terminou: o novo o substitui.
            reset()
            at = x to y
            send(GestureDescription.StrokeDescription(path(at, at), 0, STEP, true))
        }

        fun move(x: Float, y: Float) {
            if (stroke == null) return
            target = x to y
            next()
        }

        fun up(x: Float, y: Float) {
            if (stroke == null) return
            target = x to y
            lifting = true
            next()
        }

        /** Solta onde estiver. */
        fun lift() = (target ?: at).let { (x, y) -> up(x, y) }

        fun hold(x: Float, y: Float) {
            if (active) return
            val time = ViewConfiguration.getLongPressTimeout() + 200L
            dispatchGesture(
                GestureDescription.Builder()
                    .addStroke(GestureDescription.StrokeDescription(path(x to y, x to y), 0, time)).build(),
                null, null,
            )
        }

        fun reset() {
            stroke = null
            target = null
            lifting = false
            busy = false
        }

        /** O próximo pedaço, se o anterior já terminou. */
        private fun next() {
            val to = target ?: return
            val last = stroke ?: return
            if (busy) return
            target = null
            val part = last.continueStroke(path(at, to), 0, STEP, !lifting)
            at = to
            send(part)
            if (lifting) {
                stroke = null
                lifting = false
            }
        }

        private fun send(part: GestureDescription.StrokeDescription) {
            stroke = part
            busy = true
            val sent = dispatchGesture(
                GestureDescription.Builder().addStroke(part).build(),
                object : GestureResultCallback() {
                    override fun onCompleted(description: GestureDescription) {
                        if (stroke === part || stroke == null) busy = false
                        if (stroke === part) next()
                    }

                    // A pessoa tocou na tela: o dedo dela vale mais.
                    override fun onCancelled(description: GestureDescription) {
                        if (stroke === part || stroke == null) reset()
                    }
                },
                null,
            )
            if (!sent) reset()
        }
    }

    private fun path(from: Pair<Float, Float>, to: Pair<Float, Float>) = Path().apply {
        moveTo(from.first, from.second)
        lineTo(to.first, to.second)
    }

    private val scroll = Scroll()

    /** Roda do mouse: junta os passos e os faz com um dedo. */
    private inner class Scroll {
        private var dx = 0f
        private var dy = 0f
        private var busy = false

        fun add(x: Float, y: Float, moreX: Float, moreY: Float, screen: DisplayMetrics) {
            dx += moreX
            dy += moreY
            run(x, y, screen)
        }

        private fun run(x: Float, y: Float, screen: DisplayMetrics) {
            val slop = ViewConfiguration.get(this@ControlService).scaledTouchSlop * 1.5f
            if (busy || finger.active || max(abs(dx), abs(dy)) < slop) return
            // Um sentido por vez: na diagonal muitos apps não rolam.
            val across = abs(dx) > abs(dy)
            // Longe das bordas, que são dos gestos do sistema.
            val edgeX = screen.widthPixels * 0.08f
            val edgeY = screen.heightPixels * 0.08f
            val from = x.coerceIn(edgeX, screen.widthPixels - edgeX) to y.coerceIn(edgeY, screen.heightPixels - edgeY)
            val to = if (across) {
                (from.first - dx).coerceIn(edgeX, screen.widthPixels - edgeX) to from.second
            } else {
                from.first to (from.second - dy).coerceIn(edgeY, screen.heightPixels - edgeY)
            }
            dx = 0f
            dy = 0f
            busy = dispatchGesture(
                GestureDescription.Builder()
                    .addStroke(GestureDescription.StrokeDescription(path(from, to), 0, 120)).build(),
                object : GestureResultCallback() {
                    override fun onCompleted(description: GestureDescription) = done()
                    override fun onCancelled(description: GestureDescription) = done()
                    private fun done() {
                        busy = false
                        run(x, y, screen)
                    }
                },
                null,
            )
        }

        fun reset() {
            dx = 0f
            dy = 0f
            busy = false
        }
    }

    // -------------------------------------------------------------- teclado

    private fun write(text: String) {
        if (text.isEmpty()) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val connection = inputMethod?.currentInputConnection
            if (connection != null) {
                connection.commitText(text, 1, null)
                return
            }
        }
        edit { content, start, end -> content.replaceRange(start, end, text) to start + text.length }
    }

    /** Troca o texto do campo em foco; recebe o texto e a seleção. */
    private fun edit(change: (String, Int, Int) -> Pair<String, Int>) {
        val field = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
        // O conteúdo de uma senha vem mascarado: regravá-lo a estragaria.
        if (!field.isEditable || field.isPassword) return
        val content = if (field.isShowingHintText) "" else field.text?.toString().orEmpty()
        val from = field.textSelectionStart.let { if (it in 0..content.length) it else content.length }
        val to = field.textSelectionEnd.let { if (it in 0..content.length) it else content.length }
        val (text, cursor) = change(content, minOf(from, to), maxOf(from, to))
        field.performAction(
            AccessibilityNodeInfo.ACTION_SET_TEXT,
            Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) },
        )
        field.performAction(
            AccessibilityNodeInfo.ACTION_SET_SELECTION,
            Bundle().apply {
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, cursor)
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, cursor)
            },
        )
    }

    /** Teclas de `docs/dispositivos.md`. */
    private fun key(name: String, screen: DisplayMetrics) {
        when (name) {
            "back", "escape" -> performGlobalAction(GLOBAL_ACTION_BACK)
            "home" -> performGlobalAction(GLOBAL_ACTION_HOME)
            "recents" -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            "page-up", "page-down" -> {
                val page = screen.heightPixels * if (name == "page-up") -0.7f else 0.7f
                val y = screen.heightPixels * if (name == "page-up") 0.15f else 0.85f
                scroll.add(screen.widthPixels / 2f, y, 0f, page, screen)
            }
            else -> if (!sendKey(name)) editKey(name)
        }
    }

    private fun sendKey(name: String): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
        val connection = inputMethod?.currentInputConnection ?: return false
        val code = when (name) {
            "enter" -> {
                // "Pesquisar", "Enviar"...: o que o botão do teclado faria.
                val options = inputMethod?.currentInputEditorInfo?.imeOptions ?: 0
                val action = options and EditorInfo.IME_MASK_ACTION
                val plain = options and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0
                if (!plain && action > EditorInfo.IME_ACTION_NONE) {
                    connection.performEditorAction(action)
                    return true
                }
                KeyEvent.KEYCODE_ENTER
            }
            "tab" -> KeyEvent.KEYCODE_TAB
            "backspace" -> KeyEvent.KEYCODE_DEL
            "delete" -> KeyEvent.KEYCODE_FORWARD_DEL
            "up" -> KeyEvent.KEYCODE_DPAD_UP
            "down" -> KeyEvent.KEYCODE_DPAD_DOWN
            "left" -> KeyEvent.KEYCODE_DPAD_LEFT
            "right" -> KeyEvent.KEYCODE_DPAD_RIGHT
            "line-start" -> KeyEvent.KEYCODE_MOVE_HOME
            "line-end" -> KeyEvent.KEYCODE_MOVE_END
            else -> return true
        }
        connection.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
        connection.sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
        return true
    }

    /** Antes do Android 13 não há como mandar teclas: muda o texto. */
    private fun editKey(name: String) {
        when (name) {
            "enter" -> {
                val field = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
                val done = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                    field.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
                if (!done) write("\n")
            }
            "backspace" -> edit { text, start, end ->
                val from = if (start == end && start > 0) text.offsetByCodePoints(start, -1) else start
                text.removeRange(from, end) to from
            }
            "delete" -> edit { text, start, end ->
                val to = if (start == end && end < text.length) text.offsetByCodePoints(end, 1) else end
                text.removeRange(start, to) to start
            }
            "left" -> edit { text, start, _ -> text to if (start > 0) text.offsetByCodePoints(start, -1) else 0 }
            "right" -> edit { text, _, end -> text to if (end < text.length) text.offsetByCodePoints(end, 1) else end }
            "line-start" -> edit { text, _, _ -> text to 0 }
            "line-end" -> edit { text, _, _ -> text to text.length }
        }
    }

    companion object {
        /** Duração de cada pedaço de um movimento, em ms. */
        private const val STEP = 15L

        private var instance: ControlService? = null

        /** A pessoa ligou (ou desligou) o serviço no sistema. */
        var onChange: ((Boolean) -> Unit)? = null

        val active get() = instance != null

        /** Um [`Input`] de `link/src/screen.rs`. Só o [ScreenShareService] chama. */
        fun apply(event: JSONObject) {
            instance?.input(event)
        }

        /** Solta o que ficou apertado. */
        fun release() {
            instance?.run {
                finger.lift()
                scroll.reset()
            }
        }
    }
}
