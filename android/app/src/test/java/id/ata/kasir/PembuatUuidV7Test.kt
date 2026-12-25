package id.ata.kasir

import java.security.SecureRandom
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PembuatUuidV7Test {
    @Test
    fun uuidv7_berukuran_16_byte_dengan_versi_7_dan_varian_rfc9562() {
        val pembuat = PembuatUuidV7(
            sumberWaktuMs = { 1_766_672_000_123L },
            random = SecureRandom(),
        )

        val bytes = pembuat.buatBytes()
        assertEquals(16, bytes.size)

        // Nibble versi di byte ke-6 harus bernilai 7 (0111xxxx).
        val versi = (bytes[6].toInt() and 0xF0) ushr 4
        assertEquals(7, versi)

        // Dua bit tertinggi di byte ke-8 harus bernilai 10xxxxxx (RFC 9562).
        val varian = (bytes[8].toInt() and 0xC0) ushr 6
        assertEquals(2, varian)
    }

    @Test
    fun uuidv7_selalu_berurutan_meski_dalam_milidetik_yang_sama() {
        var waktu = 1_766_672_000_000L
        val pembuat = PembuatUuidV7(
            sumberWaktuMs = { waktu },
            random = SecureRandom(),
        )

        val hasil = mutableListOf<ByteArray>()
        repeat(100) {
            hasil.add(pembuat.buatBytes())
        }
        waktu += 10L
        repeat(10) {
            hasil.add(pembuat.buatBytes())
        }

        for (i in 1 until hasil.size) {
            assertTrue(
                "ID ke-$i harus lebih besar secara leksikografis dari ID ke-${i - 1}",
                bandingkanUnsigned(hasil[i - 1], hasil[i]) < 0,
            )
        }
    }

    private fun bandingkanUnsigned(a: ByteArray, b: ByteArray): Int {
        for (i in a.indices) {
            val va = a[i].toInt() and 0xFF
            val vb = b[i].toInt() and 0xFF
            if (va != vb) return va.compareTo(vb)
        }
        return a.size.compareTo(b.size)
    }
}
