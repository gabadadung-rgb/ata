package id.ata.kasir

import java.nio.charset.StandardCharsets
import org.json.JSONException
import org.json.JSONObject

/** Isi terverifikasi dari 1 QR atau 1 baris teks cadangan pendaftaran (`1A`, `ADR-0029`). */
data class DataQrDaftar(
    val versi: Int,
    val serverUrl: String,
    val tenantId: String,
    val tenantIdBytes: ByteArray,
    val enrollmentCode: String,
)

/**
 * Parser dan validator ketat untuk format pendaftaran JSON satu baris (`1A`):
 * `{"v":1,"url":"https://...","tenant_id":"<uuid>","code":"<32 hex>"}`.
 *
 * Isi mentah dan `code` tidak pernah dimasukkan ke pesan kesalahan agar tidak bocor ke log.
 */
object ParserQrDaftar {
    const val MAKS_UKURAN_BYTE: Int = 1_024
    const val VERSI_DIDUKUNG: Int = 1

    fun parse(raw: String): DataQrDaftar {
        if (raw.any { it.isISOControl() }) {
            throw IllegalArgumentException("Teks pendaftaran mengandung karakter kontrol.")
        }
        val bersih = raw.trim()
        require(bersih.isNotEmpty()) { "Teks pendaftaran tidak boleh kosong." }
        val ukuranByte = bersih.toByteArray(StandardCharsets.UTF_8).size
        require(ukuranByte <= MAKS_UKURAN_BYTE) {
            "Teks pendaftaran melebihi batas $MAKS_UKURAN_BYTE byte."
        }
        require(bersih.startsWith("{") && bersih.endsWith("}")) {
            "Teks pendaftaran harus berupa objek JSON."
        }

        val obj = try {
            JSONObject(bersih)
        } catch (_: JSONException) {
            throw IllegalArgumentException("Format JSON pendaftaran tidak valid.")
        }

        if (!obj.has("v") || obj.isNull("v")) {
            throw IllegalArgumentException("Field versi pendaftaran wajib ada.")
        }
        val versiAny = obj.opt("v")
        val versi = when (versiAny) {
            is Int -> versiAny
            is Long -> if (versiAny in Int.MIN_VALUE..Int.MAX_VALUE) versiAny.toInt() else -1
            else -> throw IllegalArgumentException("Field versi pendaftaran harus berupa angka.")
        }
        require(versi == VERSI_DIDUKUNG) { "Versi format pendaftaran tidak didukung." }

        val urlMentah = bacaStringWajib(obj, "url")
        val serverUrl = KlienSinkronHttps.validasiBaseUrlHttps(urlMentah)

        val tenantId = bacaStringWajib(obj, "tenant_id").trim().lowercase()
        val tenantBytes = KlienSinkronHttps.parseUuidKeBytes(tenantId)
            ?: throw IllegalArgumentException("Field tenant_id bukan UUID valid.")

        val code = bacaStringWajib(obj, "code").trim().lowercase()
        require(code.length == 32 && code.all { it.digitToIntOrNull(16) != null }) {
            "Field code wajib tepat 32 karakter hex."
        }

        return DataQrDaftar(
            versi = versi,
            serverUrl = serverUrl,
            tenantId = tenantId,
            tenantIdBytes = tenantBytes,
            enrollmentCode = code,
        )
    }

    private fun bacaStringWajib(obj: JSONObject, nama: String): String {
        if (!obj.has(nama) || obj.isNull(nama)) {
            throw IllegalArgumentException("Field '$nama' pada teks pendaftaran wajib ada.")
        }
        val nilai = obj.opt(nama)
        if (nilai !is String || nilai.isBlank()) {
            throw IllegalArgumentException("Field '$nama' pada teks pendaftaran tidak valid.")
        }
        return nilai
    }
}
