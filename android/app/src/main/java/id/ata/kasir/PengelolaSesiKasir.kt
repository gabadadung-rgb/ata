package id.ata.kasir

import android.content.Context
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.ata_ffi.FfiAction
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiBarisRiwayatHarga
import uniffi.ata_ffi.FfiInputBarangBertingkat
import uniffi.ata_ffi.FfiInputUbahBarang
import uniffi.ata_ffi.FfiInputUbahHargaCepat
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiSatuanTambahanMentah
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiStatusSimpanBarang
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiViewState
import uniffi.ata_ffi.daftarAvatarBawaanFfi
import uniffi.ata_ffi.daftarKategoriBawaanFfi
import uniffi.ata_ffi.daftarSatuanBawaanFfi
import uniffi.ata_ffi.formatRupiahRibuanFfi
import uniffi.ata_ffi.panjangPinResmiFfi
import uniffi.ata_ffi.parseRupiahNonNegatifFfi
import uniffi.ata_ffi.petunjukSesiKelolaBarangFfi
import uniffi.ata_ffi.satuanLainnyaLabelFfi

data class SatuanTambahanUi(
    val namaSatuan: String = "",
    val isiKonversiTeks: String = "",
    val hargaEceranDigit: String = "",
    val hargaGrosirDigit: String = "",
    val barcode: String = "",
    val bolehPecahan: Boolean = false,
)

data class KeadaanLayarKasir(
    val viewState: FfiViewState? = null,
    val dataTerenkripsi: Boolean = false,
    val sedangModeLatihan: Boolean = false,
    val sedangDiDaftar: Boolean = false,
    val modalAwalDibukaTeks: String? = null,
    val daftarBarang: List<FfiBarangDenganSatuanView> = emptyList(),
    val daftarSatuanBawaan: List<String> = emptyList(),
    val daftarKategoriBawaan: List<String> = emptyList(),
    val daftarAvatarBawaan: List<String> = emptyList(),
    val labelSatuanLainnya: String = "",
    val petunjukSesiPin: String = "",
    val sesiKelolaBarangAktif: Boolean = false,
    val peringatanNamaSama: String? = null,
    val riwayatHargaAktif: List<FfiBarisRiwayatHarga> = emptyList(),
    val panjangPinResmi: Int = 0,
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

    val fiturInventory = PengelolaFiturInventory(appContext) { mesin }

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
            val satuan = if (tujuan == FfiScreen.BARANG && _keadaan.value.daftarSatuanBawaan.isEmpty()) {
                daftarSatuanBawaanFfi()
            } else {
                _keadaan.value.daftarSatuanBawaan
            }
            val kategori = if (tujuan == FfiScreen.BARANG && _keadaan.value.daftarKategoriBawaan.isEmpty()) {
                daftarKategoriBawaanFfi()
            } else {
                _keadaan.value.daftarKategoriBawaan
            }
            val avatar = if (tujuan == FfiScreen.BARANG && _keadaan.value.daftarAvatarBawaan.isEmpty()) {
                daftarAvatarBawaanFfi()
            } else {
                _keadaan.value.daftarAvatarBawaan
            }
            val lainnya = if (tujuan == FfiScreen.BARANG && _keadaan.value.labelSatuanLainnya.isEmpty()) {
                satuanLainnyaLabelFfi()
            } else {
                _keadaan.value.labelSatuanLainnya
            }
            val petunjukPin = if (tujuan == FfiScreen.BARANG && _keadaan.value.petunjukSesiPin.isEmpty()) {
                petunjukSesiKelolaBarangFfi()
            } else {
                _keadaan.value.petunjukSesiPin
            }
            val panjangPin = if (tujuan == FfiScreen.BARANG && _keadaan.value.panjangPinResmi == 0) {
                panjangPinResmiFfi().toInt()
            } else {
                _keadaan.value.panjangPinResmi
            }
            val sesiAktif = if (tujuan == FfiScreen.BARANG) {
                runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            } else {
                false
            }
            _keadaan.value = _keadaan.value.copy(
                viewState = terbaru,
                modalAwalDibukaTeks = null,
                daftarBarang = daftar,
                daftarSatuanBawaan = satuan,
                daftarKategoriBawaan = kategori,
                daftarAvatarBawaan = avatar,
                labelSatuanLainnya = lainnya,
                petunjukSesiPin = petunjukPin,
                panjangPinResmi = panjangPin,
                sesiKelolaBarangAktif = sesiAktif,
                peringatanNamaSama = null,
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

    fun kunciSesiKelolaBarang() {
        val aktif = mesin ?: return
        runCatching { aktif.kunciSesiKelolaBarang() }
        _keadaan.value = _keadaan.value.copy(
            sesiKelolaBarangAktif = false,
            peringatanNamaSama = null,
        )
    }

    fun cariBarang(kueri: String) {
        val aktif = mesin ?: return
        try {
            val daftar = aktif.cariBarangDenganSatuan(kueri)
            _keadaan.value = _keadaan.value.copy(
                daftarBarang = daftar,
                pesanErrorBarang = null,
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
        kategori: String,
        avatarSimbol: String,
        hargaJualDigit: String,
        hargaGrosirDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        skuOpsional: String,
        bolehPecahanDasar: Boolean,
        satuanTambahan: List<SatuanTambahanUi>,
        pin: String,
        konfirmasiNamaSama: Boolean = false,
    ): Boolean {
        val aktif = mesin ?: return false
        return try {
            val hasil = aktif.simpanBarangBertingkatWo(
                input = FfiInputBarangBertingkat(
                    nama = nama,
                    kategori = kategori,
                    avatarSimbol = avatarSimbol,
                    satuanDasar = satuan,
                    hargaEceranDasarTeks = hargaJualDigit,
                    hargaGrosirDasarTeks = hargaGrosirDigit,
                    hargaBeliTeks = hargaBeliDigit,
                    barcodeDasar = barcode,
                    skuOpsional = skuOpsional,
                    bolehPecahanDasar = bolehPecahanDasar,
                    satuanTambahan = satuanTambahan.map { s ->
                        FfiSatuanTambahanMentah(
                            namaSatuan = s.namaSatuan,
                            isiKonversiTeks = s.isiKonversiTeks,
                            hargaEceranTeks = s.hargaEceranDigit,
                            hargaGrosirTeks = s.hargaGrosirDigit,
                            barcode = s.barcode,
                            bolehPecahan = s.bolehPecahan,
                        )
                    },
                    konfirmasiNamaSama = konfirmasiNamaSama,
                ),
                pinOpsional = pin.ifBlank { null },
            )
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            when (hasil) {
                is FfiStatusSimpanBarang.Tersimpan -> {
                    val terbaru = aktif.daftarBarangDenganSatuan()
                    _keadaan.value = _keadaan.value.copy(
                        daftarBarang = terbaru,
                        sesiKelolaBarangAktif = sesiAktif,
                        peringatanNamaSama = null,
                        pesanErrorBarang = null,
                        pesanSuksesBarang = hasil.pesanSukses,
                    )
                    true
                }
                is FfiStatusSimpanBarang.PerluKonfirmasiNamaSama -> {
                    _keadaan.value = _keadaan.value.copy(
                        sesiKelolaBarangAktif = sesiAktif,
                        peringatanNamaSama = hasil.pesanPeringatan,
                        pesanErrorBarang = null,
                        pesanSuksesBarang = null,
                    )
                    false
                }
            }
        } catch (err: FfiUiException) {
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                sesiKelolaBarangAktif = sesiAktif,
                peringatanNamaSama = null,
                pesanErrorBarang = TeksPesanAwam.untukError(err),
                pesanSuksesBarang = null,
            )
            false
        }
    }

    fun muatRiwayatHarga(productId: ByteArray) {
        val aktif = mesin ?: return
        try {
            val riwayat = aktif.daftarRiwayatHargaFfi(productId)
            _keadaan.value = _keadaan.value.copy(riwayatHargaAktif = riwayat)
        } catch (err: FfiUiException) {
            _keadaan.value = _keadaan.value.copy(
                pesanErrorBarang = TeksPesanAwam.untukError(err),
            )
        }
    }

    fun ubahBarang(
        productId: ByteArray,
        nama: String,
        sku: String,
        kategori: String,
        avatar: String,
        barcode: String,
        hargaJual: String,
        hargaGrosir: String,
        alasan: String,
        pin: String,
    ): Boolean {
        val aktif = mesin ?: return false
        return try {
            val pesan = aktif.ubahBarangFfi(
                input = FfiInputUbahBarang(
                    productId = productId,
                    nama = nama,
                    sku = sku,
                    category = kategori,
                    avatarSymbol = avatar,
                    barcodeDasar = barcode,
                    hargaJualTeks = hargaJual,
                    hargaGrosirTeks = hargaGrosir,
                    alasan = alasan,
                ),
                pinOpsional = pin.ifBlank { null },
            )
            val terbaru = aktif.daftarBarangDenganSatuan()
            val riwayat = runCatching { aktif.daftarRiwayatHargaFfi(productId) }.getOrDefault(emptyList())
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                daftarBarang = terbaru,
                riwayatHargaAktif = riwayat,
                sesiKelolaBarangAktif = sesiAktif,
                pesanErrorBarang = null,
                pesanSuksesBarang = pesan,
            )
            true
        } catch (err: FfiUiException) {
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                sesiKelolaBarangAktif = sesiAktif,
                pesanErrorBarang = TeksPesanAwam.untukError(err),
                pesanSuksesBarang = null,
            )
            false
        }
    }

    fun ubahHargaCepat(
        productId: ByteArray,
        hargaBaru: String,
        grosirBaru: String,
        alasan: String,
        pin: String,
    ): Boolean {
        val aktif = mesin ?: return false
        return try {
            val pesan = aktif.ubahHargaCepatFfi(
                input = FfiInputUbahHargaCepat(
                    productId = productId,
                    unitId = null,
                    hargaJualBaruTeks = hargaBaru,
                    hargaGrosirBaruTeks = grosirBaru,
                    alasan = alasan,
                ),
                pinOpsional = pin.ifBlank { null },
            )
            val terbaru = aktif.daftarBarangDenganSatuan()
            val riwayat = runCatching { aktif.daftarRiwayatHargaFfi(productId) }.getOrDefault(emptyList())
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                daftarBarang = terbaru,
                riwayatHargaAktif = riwayat,
                sesiKelolaBarangAktif = sesiAktif,
                pesanErrorBarang = null,
                pesanSuksesBarang = pesan,
            )
            true
        } catch (err: FfiUiException) {
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                sesiKelolaBarangAktif = sesiAktif,
                pesanErrorBarang = TeksPesanAwam.untukError(err),
                pesanSuksesBarang = null,
            )
            false
        }
    }

    fun aturArsipBarang(
        productId: ByteArray,
        arsipkan: Boolean,
        alasan: String,
        pin: String,
    ): Boolean {
        val aktif = mesin ?: return false
        return try {
            val pesan = aktif.aturArsipBarangFfi(
                productId = productId,
                arsipkan = arsipkan,
                alasan = alasan,
                pinOpsional = pin.ifBlank { null },
            )
            val terbaru = aktif.daftarBarangDenganSatuan()
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                daftarBarang = terbaru,
                sesiKelolaBarangAktif = sesiAktif,
                pesanErrorBarang = null,
                pesanSuksesBarang = pesan,
            )
            true
        } catch (err: FfiUiException) {
            val sesiAktif = runCatching { aktif.sesiKelolaBarangAktif() }.getOrDefault(false)
            _keadaan.value = _keadaan.value.copy(
                sesiKelolaBarangAktif = sesiAktif,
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
            peringatanNamaSama = null,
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
