package id.ata.kasir

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.charset.StandardCharsets
import uniffi.ata_ffi.FfiDataStatusDaftar
import uniffi.ata_ffi.FfiModeAplikasi
import uniffi.ata_ffi.FfiStatusDaftar

/** Mode penyimpanan aktif di perangkat (`ata.db` contoh vs `ata_toko.db` terdaftar). */
enum class ModeAplikasi(val nilai: String) {
    BELUM_DIPILIH("belum_dipilih"),
    CONTOH("contoh"),
    TOKO("toko"),
    ;

    internal fun keFfi(): FfiModeAplikasi = when (this) {
        BELUM_DIPILIH -> FfiModeAplikasi.BELUM_DIPILIH
        CONTOH -> FfiModeAplikasi.CONTOH
        TOKO -> FfiModeAplikasi.TOKO
    }

    companion object {
        internal fun dariFfi(mode: FfiModeAplikasi): ModeAplikasi = when (mode) {
            FfiModeAplikasi.BELUM_DIPILIH -> BELUM_DIPILIH
            FfiModeAplikasi.CONTOH -> CONTOH
            FfiModeAplikasi.TOKO -> TOKO
        }

        fun dariTeks(raw: String?): ModeAplikasi = dariFfi(uniffi.ata_ffi.modeAplikasiDariTeksFfi(raw))
    }
}

/** Status tahan-mati-mendadak proses pendaftaran perangkat (`ADR-0029`). */
enum class StatusDaftar(val nilai: String) {
    BELUM("belum"),
    MENDAFTAR("mendaftar"),
    TERDAFTAR("terdaftar"),
    ;

    internal fun keFfi(): FfiStatusDaftar = when (this) {
        BELUM -> FfiStatusDaftar.BELUM
        MENDAFTAR -> FfiStatusDaftar.MENDAFTAR
        TERDAFTAR -> FfiStatusDaftar.TERDAFTAR
    }

    companion object {
        internal fun dariFfi(status: FfiStatusDaftar): StatusDaftar = when (status) {
            FfiStatusDaftar.BELUM -> BELUM
            FfiStatusDaftar.MENDAFTAR -> MENDAFTAR
            FfiStatusDaftar.TERDAFTAR -> TERDAFTAR
        }

        fun dariTeks(raw: String?): StatusDaftar = dariFfi(uniffi.ata_ffi.statusDaftarDariTeksFfi(raw))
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
 * Parsing dan serialisasi JSON dilakukan di `ata-core` lewat UniFFI.
 */
class PenyimpanStatusDaftarFile(
    private val noBackupDir: File,
    private val parseJson: (String) -> FfiDataStatusDaftar = { raw ->
        uniffi.ata_ffi.parseStatusDaftarJsonFfi(raw)
    },
    private val formatJson: (FfiModeAplikasi, FfiStatusDaftar, String?) -> String = { mode, status, url ->
        uniffi.ata_ffi.formatStatusDaftarJsonFfi(mode, status, url)
    },
) : PenyimpanStatusDaftar {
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
            val hasil = parseJson(teks)
            DataStatusDaftar(
                modeAktif = ModeAplikasi.dariFfi(hasil.modeAktif),
                serverUrl = hasil.serverUrl,
                statusDaftar = StatusDaftar.dariFfi(hasil.statusDaftar),
                fileRusak = hasil.fileRusak,
            )
        } catch (_: IOException) {
            // Fail-closed: beri tanda jelas agar pemanggil tidak menganggap status aman.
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
        val teks = formatJson(finalMode.keFfi(), statusBaru.keFfi(), finalUrl)
        val bytes = teks.toByteArray(StandardCharsets.UTF_8)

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
