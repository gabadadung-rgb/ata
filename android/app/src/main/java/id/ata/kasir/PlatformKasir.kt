package id.ata.kasir

import java.security.SecureRandom
import java.time.LocalDate
import java.time.ZoneId
import uniffi.ata_ffi.FfiPembuatId
import uniffi.ata_ffi.FfiSumberJam

/**
 * Pembuat UUIDv7 murni Kotlin (RFC 9562) sepanjang 16 byte tanpa library tambahan.
 *
 * Bagian 48 bit pertama adalah timestamp milidetik UTC, diikuti versi 7 (`0111`),
 * penghitung monotonik 12 bit untuk menjaga urutan dalam milidetik yang sama,
 * varian RFC 9562 (`10`), dan 62 bit acak.
 */
class PembuatUuidV7(
    private val sumberWaktuMs: () -> Long = System::currentTimeMillis,
    private val random: SecureRandom = SecureRandom(),
) {
    private val kunci = Any()
    private var msTerakhir: Long = -1L
    private var urutTerakhir: Int = 0

    fun buatBytes(): ByteArray = synchronized(kunci) {
        var ms = sumberWaktuMs()
        val randA: Int
        if (ms == msTerakhir) {
            val next = (urutTerakhir + 1) and 0x0FFF
            if (next == 0) {
                // Jika penghitung 12-bit penuh dalam 1 ms, geser ms ke depan agar tetap monotonik.
                ms = msTerakhir + 1
                urutTerakhir = random.nextInt(0x0800)
                randA = urutTerakhir
            } else {
                urutTerakhir = next
                randA = next
            }
        } else {
            if (ms < msTerakhir) {
                // Lindungi urutan bila jam sistem mundur sesaat.
                ms = msTerakhir
                val next = (urutTerakhir + 1) and 0x0FFF
                urutTerakhir = next
                randA = next
            } else {
                urutTerakhir = random.nextInt(0x0800)
                randA = urutTerakhir
            }
        }
        msTerakhir = ms

        val hasil = ByteArray(16)
        random.nextBytes(hasil)

        // 48-bit timestamp big-endian.
        hasil[0] = ((ms ushr 40) and 0xFF).toByte()
        hasil[1] = ((ms ushr 32) and 0xFF).toByte()
        hasil[2] = ((ms ushr 24) and 0xFF).toByte()
        hasil[3] = ((ms ushr 16) and 0xFF).toByte()
        hasil[4] = ((ms ushr 8) and 0xFF).toByte()
        hasil[5] = (ms and 0xFF).toByte()

        // 4-bit versi (7 = 0111) + 4-bit teratas rand_a.
        hasil[6] = (0x70 or ((randA ushr 8) and 0x0F)).toByte()
        // 8-bit terbawah rand_a.
        hasil[7] = (randA and 0xFF).toByte()

        // 2-bit varian RFC 9562 (10xxxxxx).
        hasil[8] = ((hasil[8].toInt() and 0x3F) or 0x80).toByte()

        hasil
    }
}

/**
 * Adaptor jam Android ke kontrak UniFFI `ata-ffi`.
 */
class SumberJamAndroid : FfiSumberJam {
    override fun sekarangMs(): Long = System.currentTimeMillis()

    override fun tanggalBisnis(): UInt {
        val hari = LocalDate.now(ZoneId.systemDefault())
        val nilai = hari.year * 10_000 + hari.monthValue * 100 + hari.dayOfMonth
        return nilai.toUInt()
    }
}

/**
 * Adaptor pembuat ID UUIDv7 ke kontrak UniFFI `ata-ffi`.
 */
class PembuatIdAndroid(
    private val pembuat: PembuatUuidV7 = PembuatUuidV7(),
) : FfiPembuatId {
    override fun idBaru(): ByteArray = pembuat.buatBytes()
}
