package id.ata.kasir

import android.content.Context
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.ata_ffi.FfiAction
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiViewState
import uniffi.ata_ffi.formatRupiahRibuanFfi
import uniffi.ata_ffi.parseRupiahNonNegatifFfi

data class KeadaanLayarKasir(
    val viewState: FfiViewState? = null,
    val dataTerenkripsi: Boolean = false,
    val sedangModeLatihan: Boolean = false,
    val pesanErrorLayar: String? = null,
    val pesanErrorPin: String? = null,
    val pesanErrorModalAwal: String? = null,
    val kodeErrorFatal: FfiUiErrorCode? = null,
    val sedangMemuat: Boolean = false,
)

/**
 * Pengelola tipis antara Compose UI dan `FfiMesinKasir` (Rust).
 *
 * Seluruh aturan bisnis (PIN, batas percobaan, kunci akun, validasi dan format uang,
 * serta status koneksi/perangkat) berasal dari Rust.
 */
class PengelolaSesiKasir(private val appContext: Context) {
    private var mesin: FfiMesinKasir? = null
    private var modeLatihanAktif: Boolean = false

    private val _keadaan = MutableStateFlow(KeadaanLayarKasir(sedangMemuat = true))
    val keadaan: StateFlow<KeadaanLayarKasir> = _keadaan.asStateFlow()

    fun bukaMode(modeLatihan: Boolean) {
        val pakaiLatihan = modeLatihan && ModeLatihanKonfig.TERSEDIA
        tutupMesin()
        modeLatihanAktif = pakaiLatihan

        val namaDb = if (pakaiLatihan) NAMA_DB_LATIHAN else NAMA_DB_TOKO
        val aliasKey = if (pakaiLatihan) ALIAS_PEMBUNGKUS_LATIHAN else ALIAS_PEMBUNGKUS_TOKO
        val namaBerkasKey = if (pakaiLatihan) NAMA_BERKAS_LATIHAN else NAMA_BERKAS_TOKO
        val dirDb = File(appContext.noBackupFilesDir, "db")
        if (!dirDb.exists()) {
            dirDb.mkdirs()
        }
        val fileDb = File(dirDb, namaDb)

        val hasilKunci = KunciDbKeystore.ambilAtauBuatKunci(
            context = appContext,
            aliasKeystore = aliasKey,
            namaBerkasKunci = namaBerkasKey,
            fileDb = fileDb,
        )
        val kunciBytes = when (hasilKunci) {
            is KunciDbKeystore.HasilKunci.Siap -> hasilKunci.kunciBytes
            is KunciDbKeystore.HasilKunci.Gagal -> {
                _keadaan.value = KeadaanLayarKasir(
                    viewState = null,
                    dataTerenkripsi = false,
                    sedangModeLatihan = pakaiLatihan,
                    pesanErrorLayar = hasilKunci.pesanAwam,
                    kodeErrorFatal = FfiUiErrorCode.DEVICE_NOT_READY,
                    sedangMemuat = false,
                )
                return
            }
        }

        try {
            val baru = FfiMesinKasir.buka(
                jalurDb = fileDb.absolutePath,
                kunciDb = kunciBytes,
                catalogVersion = 1uL,
            )
            ModeLatihanKonfig.isiDataContohBilaPerlu(baru, pakaiLatihan)
            val state = baru.stateSaatIni()
            mesin = baru
            _keadaan.value = KeadaanLayarKasir(
                viewState = state,
                dataTerenkripsi = true,
                sedangModeLatihan = pakaiLatihan,
                pesanErrorLayar = null,
                pesanErrorPin = null,
                pesanErrorModalAwal = null,
                kodeErrorFatal = null,
                sedangMemuat = false,
            )
        } catch (err: FfiUiException) {
            _keadaan.value = KeadaanLayarKasir(
                viewState = null,
                dataTerenkripsi = false,
                sedangModeLatihan = pakaiLatihan,
                pesanErrorLayar = TeksPesanAwam.untukError(err),
                kodeErrorFatal = TeksPesanAwam.kodeDari(err),
                sedangMemuat = false,
            )
        } catch (_: Throwable) {
            _keadaan.value = KeadaanLayarKasir(
                viewState = null,
                dataTerenkripsi = false,
                sedangModeLatihan = pakaiLatihan,
                pesanErrorLayar = TeksPesanAwam.PESAN_DB_GAGAL,
                kodeErrorFatal = FfiUiErrorCode.DEVICE_NOT_READY,
                sedangMemuat = false,
            )
        } finally {
            kunciBytes.fill(0)
        }
    }

    fun segarState() {
        val aktif = mesin ?: return
        try {
            val terbaru = aktif.stateSaatIni()
            val lama = _keadaan.value
            _keadaan.value = lama.copy(
                viewState = terbaru,
                kodeErrorFatal = null,
                pesanErrorLayar = null,
            )
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorLayar = TeksPesanAwam.untukError(err),
                kodeErrorFatal = TeksPesanAwam.kodeDari(err),
            )
        }
    }

    fun kirimLogin(userId: ByteArray, pin: String): Boolean {
        val aktif = mesin ?: return false
        return try {
            val terbaru = aktif.dispatch(FfiAction.Login(userId = userId, pin = pin))
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                pesanErrorPin = null,
                pesanErrorLayar = null,
                kodeErrorFatal = null,
            )
            true
        } catch (err: FfiUiException) {
            // Segarkan state dari Rust agar status kunci / sisa percobaan selalu akurat.
            val stateSegar = runCatching { aktif.stateSaatIni() }.getOrNull()
            _keadaan.value = _keadaan.value.copy(
                viewState = stateSegar ?: _keadaan.value.viewState,
                pesanErrorPin = TeksPesanAwam.untukError(err),
                kodeErrorFatal = if (TeksPesanAwam.kodeDari(err) == FfiUiErrorCode.DEVICE_NOT_READY) TeksPesanAwam.kodeDari(err) else null,
            )
            false
        }
    }

    fun hapusPesanErrorPin() {
        _keadaan.value = _keadaan.value.copy(pesanErrorPin = null)
    }

    fun bukaShift(teksModalDigit: String) {
        val aktif = mesin ?: return
        val nominal = try {
            parseRupiahNonNegatifFfi(teksModalDigit, "modal awal")
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorModalAwal = TeksPesanAwam.untukError(err),
            )
            return
        }
        try {
            val terbaru = aktif.dispatch(FfiAction.OpenSession(openingCash = nominal))
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                pesanErrorModalAwal = null,
                pesanErrorLayar = null,
                kodeErrorFatal = null,
            )
        } catch (err: FfiUiException) {
            val stateSegar = runCatching { aktif.stateSaatIni() }.getOrNull()
            _keadaan.value = _keadaan.value.copy(
                viewState = stateSegar ?: _keadaan.value.viewState,
                pesanErrorModalAwal = TeksPesanAwam.untukError(err),
                kodeErrorFatal = if (TeksPesanAwam.kodeDari(err) == FfiUiErrorCode.DEVICE_NOT_READY) TeksPesanAwam.kodeDari(err) else null,
            )
        }
    }

    fun hapusPesanErrorModalAwal() {
        _keadaan.value = _keadaan.value.copy(pesanErrorModalAwal = null)
    }

    fun keluar() {
        val aktif = mesin ?: return
        try {
            val terbaru = aktif.dispatch(FfiAction.Logout)
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                pesanErrorPin = null,
                pesanErrorModalAwal = null,
                pesanErrorLayar = null,
            )
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorLayar = TeksPesanAwam.untukError(err),
            )
        }
    }

    fun formatRupiahDariRust(nilai: Long): String {
        return formatRupiahRibuanFfi(nilai)
    }

    fun formatDigitModalDariRust(teksDigit: String): String {
        if (teksDigit.isEmpty()) return ""
        return try {
            val nilai = parseRupiahNonNegatifFfi(teksDigit, "modal awal")
            formatRupiahRibuanFfi(nilai)
        } catch (_: FfiUiException) {
            teksDigit
        }
    }

    fun tutupMesin() {
        val aktif = mesin
        mesin = null
        aktif?.mintaBerhenti()
    }

    companion object {
        private const val NAMA_DB_TOKO = "ata_toko.db"
        private const val NAMA_DB_LATIHAN = "ata_latihan.db"
        private const val ALIAS_PEMBUNGKUS_TOKO = "ata.toko.v1"
        private const val ALIAS_PEMBUNGKUS_LATIHAN = "ata.latihan.v1"
        private const val NAMA_BERKAS_TOKO = "ata_toko.wrap"
        private const val NAMA_BERKAS_LATIHAN = "ata_latihan.wrap"
    }
}
