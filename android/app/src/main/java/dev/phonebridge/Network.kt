package dev.phonebridge

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.Socket

/** Red del teléfono y alcance del PC. Las funciones que prueban conexiones no van en el hilo principal. */
object Network {
    private class Local(val kind: String, val address: Inet4Address, val prefix: Int)

    @Suppress("DEPRECATION")
    private fun locals(context: Context): List<Local> {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        return manager.allNetworks.flatMap { network ->
            val caps = manager.getNetworkCapabilities(network) ?: return@flatMap emptyList()
            val kind = when {
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "Wi-Fi"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "Cable (LAN)"
                else -> return@flatMap emptyList()
            }
            manager.getLinkProperties(network)?.linkAddresses.orEmpty().mapNotNull {
                (it.address as? Inet4Address)?.let { ip -> Local(kind, ip, it.prefixLength) }
            }
        }
    }

    private fun sameSubnet(local: Local, ip: String): Boolean {
        fun number(bytes: List<Int>) = bytes.fold(0L) { total, b -> total * 256 + b }
        val mine = number(local.address.address.map { it.toInt() and 0xff })
        val other = number(ip.split('.').map { it.toIntOrNull() ?: return false })
        val shift = 32 - local.prefix
        return mine shr shift == other shr shift
    }

    fun reachable(ip: String) = runCatching {
        Socket().use { it.connect(InetSocketAddress(ip, PORT), 1500) }
    }.isSuccess

    /** La primera dirección que responde; si ninguna, la de la misma red. */
    fun choose(context: Context, addresses: List<String>): String =
        addresses.firstOrNull { reachable(it) }
            ?: addresses.firstOrNull { ip -> locals(context).any { sameSubnet(it, ip) } }
            ?: addresses.first()

    fun report(context: Context, pc: String): String {
        val mine = locals(context)
        if (mine.isEmpty()) {
            return "✗ El teléfono no tiene Wi-Fi ni cable de red. Conéctate al mismo router que el PC, o usa USB."
        }
        val lines = mine.joinToString("\n") { "Teléfono: ${it.kind} ${it.address.hostAddress}/${it.prefix}" }
        if (pc.isEmpty()) return "$lines\nEscanea el QR o escribe la IP del PC."
        val same = mine.any { sameSubnet(it, pc) }
        val verdict = when {
            reachable(pc) && same -> "✓ Misma red y el PC responde."
            reachable(pc) -> "✓ El PC responde, aunque está en otra subred."
            same -> "✗ Misma red, pero el PC no responde. Revisa el servicio, el firewall (TCP y UDP 8765) " +
                "y el aislamiento de clientes del router."
            else -> "✗ No están en la misma red. Conecta el teléfono al mismo router que el PC."
        }
        return "$lines\nPC: $pc\n$verdict"
    }
}
