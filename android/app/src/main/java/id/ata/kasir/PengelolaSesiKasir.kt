package id.ata.kasir

import android.content.Context
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.ata_ffi.FfiAction
import uniffi.ata_ffi.FfiBarangBaruInput
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiSatuanInput
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiViewState
import uniffi.ata_ffi.buatUuidV7BaruFfi
import uniffi.ata_ffi.formatRupiahRibuanFfi
import uniffi.ata_ffi.parseRupiahNonNegatifFfi

data class KeadaanLayarKasir(
    val viewState: FfiViewState? = null,
    val dataTerenkripsi: Boolean = false,
    val sedangModeLatihan: Boolean = false,
    val sedangDiDaftar: Boolean = false,
    val modalAwalDibukaTeks: String? = null,
    val daftarBarang: List<FfiBarangDenganSatuanView> = emptyList(),
    val pesanErrorLayar: String? = null,
    val pesanErrorPin: String? = null,
    val pesanErrorDaftar: String? = null,
    val pesanErrorModalAwal: String? = null,
    val pesanErrorBarang: String? = null,
    val pesanSuksesBarang: String? = null,
    val kodeErrorFatal: FfiUiErrorCode? = null,
    val sedangMemuat: Boolean = false,
)

/**
 * Pengelola tipis antara Compose UI dan `FfiMesinKasir` (Rust).
 *
 * Seluruh aturan bisnis (PIN, batas percobaan, kunci akun, validasi dan format uang,
 * pendaftaran lokal khusus debug, serta status koneksi/perangkat) berasal dari Rust.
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

        val pakaiDaftarLokal = !pakaiLatihan && DaftarLokalKonfig.TERSEDIA
        val namaDb = when {
            pakaiLatihan -> NAMA_DB_LATIHAN
            pakaiDaftarLokal -> DaftarLokalKonfig.NAMA_DB
            else -> NAMA_DB_TOKO
        }
        val aliasKey = when {
            pakaiLatihan -> ALIAS_PEMBUNGKUS_LATIHAN
            pakaiDaftarLokal -> DaftarLokalKonfig.ALIAS_PEMBUNGKUS
            else -> ALIAS_PEMBUNGKUS_TOKO
        }
        val namaBerkasKey = when {
            pakaiLatihan -> NAMA_BERKAS_LATIHAN
            pakaiDaftarLokal -> DaftarLokalKonfig.NAMA_BERKAS_KUNCI
            else -> NAMA_BERKAS_TOKO
        }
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
                sedangDiDaftar = false,
                modalAwalDibukaTeks = null,
                pesanErrorLayar = null,
                pesanErrorPin = null,
                pesanErrorDaftar = null,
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

    fun bukaLayarDaftar() {
        if (!DaftarLokalKonfig.TERSEDIA) return
        _keadaan.value = _keadaan.value.copy(
            sedangDiDaftar = true,
            pesanErrorDaftar = null,
            pesanErrorPin = null,
        )
    }

    fun tutupLayarDaftar() {
        _keadaan.value = _keadaan.value.copy(
            sedangDiDaftar = false,
            pesanErrorDaftar = null,
        )
    }

    fun hapusPesanErrorDaftar() {
        _keadaan.value = _keadaan.value.copy(pesanErrorDaftar = null)
    }

    fun kirimDaftarLokal(
        namaToko: String,
        namaLengkap: String,
        email: String,
        pin: String,
    ) {
        if (!DaftarLokalKonfig.TERSEDIA) return
        val aktif = mesin ?: return
        try {
            val terbaru = DaftarLokalKonfig.daftarAkun(
                mesin = aktif,
                namaToko = namaToko,
                namaLengkap = namaLengkap,
                email = email,
                pin = pin,
            )
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                sedangDiDaftar = false,
                modalAwalDibukaTeks = null,
                pesanErrorDaftar = null,
                pesanErrorPin = null,
                pesanErrorLayar = null,
                kodeErrorFatal = null,
            )
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorDaftar = TeksPesanAwam.untukError(err),
                kodeErrorFatal = if (TeksPesanAwam.kodeDari(err) == FfiUiErrorCode.DEVICE_NOT_READY) {
                    TeksPesanAwam.kodeDari(err)
                } else {
                    null
                },
            )
        }
    }

    fun kirimLogin(userId: ByteArray, pin: String): Boolean {
        val aktif = mesin ?: return false
        return try {
            val terbaru = aktif.dispatch(FfiAction.Login(userId = userId, pin = pin))
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                sedangDiDaftar = false,
                modalAwalDibukaTeks = null,
                pesanErrorPin = null,
                pesanErrorLayar = null,
                kodeErrorFatal = null,
            )
            true
        } catch (err: FfiUiException) {
            // Segarkan state dari Rust agar status kunci dan sisa menit selalu akurat.
            val stateSegar = runCatching { aktif.stateSaatIni() }.getOrNull()
            val kode = TeksPesanAwam.kodeDari(err)
            val pesan = if (kode == FfiUiErrorCode.USER_LOCKED) {
                val sisaMenit = stateSegar?.users
                    ?.find { it.userId.contentEquals(userId) }
                    ?.lockedRemainingMinutes
                TeksPesanAwam.pesanTerkunci(sisaMenit)
            } else {
                TeksPesanAwam.untukError(err)
            }
            _keadaan.value = _keadaan.value.copy(
                viewState = stateSegar ?: _keadaan.value.viewState,
                pesanErrorPin = pesan,
                kodeErrorFatal = if (kode == FfiUiErrorCode.DEVICE_NOT_READY) kode else null,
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
                modalAwalDibukaTeks = formatRupiahRibuanFfi(nominal),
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

    fun navigasiKe(tujuan: FfiScreen) {
        val aktif = mesin ?: return
        try {
            val terbaru = aktif.dispatch(FfiAction.Navigate(tujuan))
            val daftar = if (tujuan == FfiScreen.BARANG) {
                aktif.daftarBarangDenganSatuan()
            } else {
                _keadaan.value.daftarBarang
            }
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                modalAwalDibukaTeks = null,
                daftarBarang = daftar,
                pesanErrorBarang = null,
                pesanSuksesBarang = null,
                pesanErrorLayar = null,
            )
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorBarang = TeksPesanAwam.untukError(err),
            )
        }
    }

    fun muatDaftarBarang() {
        val aktif = mesin ?: return
        try {
            val daftar = aktif.daftarBarangDenganSatuan()
            _keadaan.value = _keadaan.value.copy(daftarBarang = daftar)
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorBarang = TeksPesanAwam.untukError(err),
            )
        }
    }

    fun simpanBarangBaru(
        nama: String,
        hargaJualDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        pin: String,
    ): Boolean {
        val aktif = mesin ?: return false
        val hargaJual = try {
            parseRupiahNonNegatifFfi(hargaJualDigit, "harga jual")
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(pesanErrorBarang = TeksPesanAwam.untukError(err))
            return false
        }
        val hargaBeliOpsional: Long? = if (hargaBeliDigit.isEmpty()) {
            null
        } else {
            try {
                parseRupiahNonNegatifFfi(hargaBeliDigit, "harga beli")
            } catch (err: FfiUiException) {
                _keadaan.value = _keadaan.value.copy(pesanErrorBarang = TeksPesanAwam.untukError(err))
                return false
            }
        }
        return try {
            val cmdId = buatUuidV7BaruFfi()
            val prodId = buatUuidV7BaruFfi()
            val unitId = buatUuidV7BaruFfi()
            val bcBersih = barcode.trim()
            val daftarBc = if (bcBersih.isEmpty()) emptyList() else listOf(bcBersih)
            val skuOto = "BRG-${prodId.joinToString("") { "%02X".format(it) }}"
            val input = FfiBarangBaruInput(
                commandId = cmdId,
                productId = prodId,
                sku = skuOto,
                name = nama.trim(),
                barcodes = daftarBc,
                ownershipKind = "milik_sendiri",
                primaryLocation = "",
                backupLocation = "",
                trackExpiry = false,
                expiryAlertDays = 30,
                maxShrinkBps = null,
                minStockMilli = 0L,
                catalogVersion = 1uL,
                units = listOf(
                    FfiSatuanInput(
                        unitId = unitId,
                        unitName = satuan.trim(),
                        conversionMilli = 0L,
                        barcode = bcBersih.ifEmpty { null },
                        sellPriceRp = hargaJual,
                        isBase = true,
                        active = true,
                        allowFraction = false,
                    ),
                ),
            )
            aktif.simpanBarangBaruIsiUtuhWo(
                input = input,
                isiUtuhPerSatuan = listOf(1L),
                hargaBeliRp = hargaBeliOpsional,
                pin = pin,
            )
            val terbaru = aktif.daftarBarangDenganSatuan()
            _keadaan.value = _keadaan.value.copy(
                daftarBarang = terbaru,
                pesanErrorBarang = null,
                pesanSuksesBarang = "Barang disimpan.",
            )
            true
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorBarang = TeksPesanAwam.untukError(err),
                pesanSuksesBarang = null,
            )
            false
        }
    }

    fun hapusPesanBarang() {
        _keadaan.value = _keadaan.value.copy(
            pesanErrorBarang = null,
            pesanSuksesBarang = null,
        )
    }

    fun keluar() {
        val aktif = mesin ?: return
        try {
            val terbaru = aktif.dispatch(FfiAction.Logout)
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                sedangDiDaftar = false,
                modalAwalDibukaTeks = null,
                pesanErrorPin = null,
                pesanErrorDaftar = null,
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
