package org.kalangos.kalango_link

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Handler
import android.os.Looper
import io.flutter.plugin.common.EventChannel
import java.net.Inet4Address

/** Procura computadores KalangOS na rede (mDNS) enquanto o app escuta. */
class Discovery(context: Context) : EventChannel.StreamHandler {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private var sink: EventChannel.EventSink? = null
    private var listener: NsdManager.DiscoveryListener? = null

    /** O Android antigo só resolve um serviço por vez. */
    private val queue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false

    override fun onListen(arguments: Any?, events: EventChannel.EventSink) {
        onCancel(null)
        sink = events
        listener = object : NsdManager.DiscoveryListener {
            override fun onServiceFound(service: NsdServiceInfo) {
                main.post {
                    queue.add(service)
                    next()
                }
            }

            override fun onServiceLost(service: NsdServiceInfo) {
                main.post { sink?.success(mapOf("lost" to service.serviceName)) }
            }

            override fun onStartDiscoveryFailed(type: String, code: Int) {
                main.post { sink?.error("discovery", "código $code", null) }
            }

            override fun onStopDiscoveryFailed(type: String, code: Int) = Unit
            override fun onDiscoveryStarted(type: String) = Unit
            override fun onDiscoveryStopped(type: String) = Unit
        }.also { nsd.discoverServices("_kalango._tcp", NsdManager.PROTOCOL_DNS_SD, it) }
    }

    override fun onCancel(arguments: Any?) {
        listener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        listener = null
        sink = null
        queue.clear()
    }

    private fun next() {
        if (resolving) return
        val service = queue.removeFirstOrNull() ?: return
        resolving = true
        @Suppress("DEPRECATION")
        nsd.resolveService(service, object : NsdManager.ResolveListener {
            override fun onServiceResolved(info: NsdServiceInfo) = done {
                val host = info.host ?: return@done
                val address = host.hostAddress ?: return@done
                sink?.success(
                    mapOf(
                        "found" to info.serviceName,
                        "id" to info.attributes["id"]?.decodeToString(),
                        "address" to if (host is Inet4Address) "$address:${info.port}" else "[$address]:${info.port}",
                    ),
                )
            }

            override fun onResolveFailed(info: NsdServiceInfo, code: Int) = done {}
        })
    }

    private fun done(work: () -> Unit) {
        main.post {
            work()
            resolving = false
            next()
        }
    }
}
