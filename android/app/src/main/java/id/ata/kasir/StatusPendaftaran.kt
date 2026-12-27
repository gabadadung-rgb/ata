package id.ata.kasir

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.charset.StandardCharsets
import org.json.JSONException
import org.json.JSONObject

/** Mode penyimpanan aktif di perangkat (`ata.db` contoh vs `ata_toko.db` terdaftar). */
enum class ModeAplikasi(val nilai: String) {
    BELUM_DIPILIH("belum_dipilih"),
    CONTOH("contoh"),
    TOKO("toko"),
    ;

    companion object {
        fun dariTeks(raw: String?): ModeAplikasi = entries.firstOrNull { it.nilai == raw } ?: BELUM_DIPILIH
    }
}

/** Status tahan-mati-mendadak proses pendaftaran perangkat (`ADR-0029`). */
enum class StatusDaftar(val nilai: String) {
    BELUM("belum"),
    MENDAFTAR("mendaftar"),
    TERDAFTAR("terdaftar"),
    ;

    companion object {
        fun dariTeks(raw: String?): StatusDaftar = entries.firstOrNull { it.nilai == raw } ?: BELUM
    }
}

/** Cuplikan status pendaftaran lokal. */
data class DataStatusDaftar(
    val modeAktif: ModeAplikasi,
    val serverUrl: String?,
    val statusDaftar: StatusDaftar,
    val fileRusak: Boolean = false,
)

/** Kontrak penyimpanan status pendaftaran agar dapat disuntik di unit test JVM. */
interface PenyimpanStatusDaftar {
    fun muat(): DataStatusDaftar
    fun simpanStatus(
        statusBaru: StatusDaftar,
        urlBaru: String? = null,
        modeBaru: ModeAplikasi? = null,
    )
}

/**
 * Penyimpan file atomik (`.tmp` + `flush` + `fd.sync()` + `renameTo`) di `noBackupFilesDir`.
 *
 * Aman terhadap mati mendadak karena file lama tidak pernah tertimpa setengah jadi.
 */
class PenyimpanStatusDaftarFile(private val noBackupDir: File) : PenyimpanStatusDaftar {
    private val fileUtama = File(noBackupDir, NAMA_FILE)
    private val fileSementara = File(noBackupDir, "$NAMA_FILE.tmp")

    override fun muat(): DataStatusDaftar {
        if (!fileUtama.exists()) {
            return DataStatusDaftar(
                modeAktif = ModeAplikasi.BELUM_DIPILIH,
                serverUrl = null,
                statusDaftar = StatusDaftar.BELUM,
                fileRusak = false,
            )
        }
        return try {
            val teks = fileUtama.readText(StandardCharsets.UTF_8)
            val obj = JSONObject(teks)
            val mode = ModeAplikasi.dariTeks(obj.optString("mode_aktif", ModeAplikasi.BELUM_DIPILIH.nilai))
            val url = obj.optString("server_url", "").takeIf { it.isNotBlank() }
            val status = StatusDaftar.dariTeks(obj.optString("status_daftar", StatusDaftar.BELUM.nilai))
            DataStatusDaftar(
                modeAktif = mode,
                serverUrl = url,
                statusDaftar = status,
                fileRusak = false,
            )
        } catch (_: IOException) {
            // Fail-closed: beri tanda jelas agar pemanggil tidak menganggap status aman.
            DataStatusDaftar(ModeAplikasi.BELUM_DIPILIH, null, StatusDaftar.BELUM, fileRusak = true)
        } catch (_: JSONException) {
            DataStatusDaftar(ModeAplikasi.BELUM_DIPILIH, null, StatusDaftar.BELUM, fileRusak = true)
        }
    }

    override fun simpanStatus(
        statusBaru: StatusDaftar,
        urlBaru: String?,
        modeBaru: ModeAplikasi?,
    ) {
        val sekarang = muat()
        val finalMode = modeBaru ?: sekarang.modeAktif
        val finalUrl = urlBaru ?: sekarang.serverUrl
        val obj = JSONObject()
            .put("mode_aktif", finalMode.nilai)
            .put("status_daftar", statusBaru.nilai)
        if (finalUrl != null) {
            obj.put("server_url", finalUrl)
        }
        val bytes = obj.toString().toByteArray(StandardCharsets.UTF_8)

        if (!noBackupDir.exists() && !noBackupDir.mkdirs()) {
            throw IOException("Gagal menyiapkan folder status pendaftaran.")
        }
        try {
            FileOutputStream(fileSementara).use { out ->
                out.write(bytes)
                out.flush()
                out.fd.sync()
            }
            if (!fileSementara.renameTo(fileUtama)) {
                throw IOException("Gagal menyimpan status pendaftaran secara atomik.")
            }
        } catch (e: IOException) {
            fileSementara.delete()
            throw e
        }
    }

    companion object {
        const val NAMA_FILE: String = "ata_enroll_state.json"
    }
}
