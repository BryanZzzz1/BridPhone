package dev.phonebridge

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException

/** Pregunta por difusión qué equipos tienen PhoneBridge en la red local. */
object Discovery {
    class Pc(val host: String, val pin: String, val name: String)

    /** Tarda algo más de un segundo: llamar fuera del hilo principal. */
    fun search(): List<Pc> {
        val found = LinkedHashMap<String, Pc>()
        runCatching {
            DatagramSocket().use { socket ->
                socket.broadcast = true
                socket.soTimeout = 300
                val targets = NetworkInterface.getNetworkInterfaces().asSequence()
                    .filter { it.isUp && !it.isLoopback }
                    .flatMap { it.interfaceAddresses.asSequence() }
                    .mapNotNull { it.broadcast }
                    .toMutableSet()
                targets.add(InetAddress.getByName("255.255.255.255"))
                val question = "PB?1".toByteArray()
                val buffer = ByteArray(256)
                repeat(2) {
                    targets.forEach {
                        runCatching { socket.send(DatagramPacket(question, question.size, it, PORT)) }
                    }
                    val end = System.currentTimeMillis() + 600
                    while (System.currentTimeMillis() < end) {
                        val packet = DatagramPacket(buffer, buffer.size)
                        try {
                            socket.receive(packet)
                        } catch (e: SocketTimeoutException) {
                            continue
                        }
                        val parts = String(packet.data, 0, packet.length).split('|', limit = 3)
                        val host = packet.address.hostAddress ?: continue
                        if (parts.size == 3 && parts[0] == "PB!") {
                            found[host] = Pc(host, parts[1], parts[2].take(40))
                        }
                    }
                }
            }
        }
        return found.values.toList()
    }
}
