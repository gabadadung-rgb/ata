package id.ata.kasir

import uniffi.ata_ffi.FfiUiException

/** Isi terverifikasi dari 1 QR atau 1 baris teks cadangan pendaftaran (`1A`, `ADR-0029`). */
data class DataQrDaftar(
    val versi: Int,
    val serverUrl: String,
    val tenantId: String,
    val tenantIdBytes: ByteArray,
    val enrollmentCode: String,
)

/**
 * Penerus tipis ke `ata-core` (`parse_qr_daftar_ffi`) untuk parsing JSON, versi,
 * UUID `tenant_id`, dan 32 karakter hex `code`.
 *
 * Validasi URL HTTPS tetap dilakukan satu tempat di `KlienSinkronHttps.validasiBaseUrlHttps`
 * agar tidak ada salinan aturan URL di `ata-core`.
 */
object ParserQrDaftar {
    const val MAKS_UKURAN_BYTE: Int = 1_024
    const val VERSI_DIDUKUNG: Int = 1

    fun parse(raw: String): DataQrDaftar {
        val hasil = try {
            uniffi.ata_ffi.parseQrDaftarFfi(raw)
        } catch (e: FfiUiException.Kode) {
            throw IllegalArgumentException(e.detail ?: "Format JSON pendaftaran tidak valid.")
        }
        val serverUrl = KlienSinkronHttps.validasiBaseUrlHttps(hasil.serverUrl)
        return DataQrDaftar(
            versi = hasil.versi,
            serverUrl = serverUrl,
            tenantId = hasil.tenantId,
            tenantIdBytes = hasil.tenantIdBytes,
            enrollmentCode = hasil.enrollmentCode,
        )
    }
}
