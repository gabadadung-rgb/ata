package id.ata.kasir

import android.content.Context
import android.util.Base64
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.ata_ffi.FfiBarisMutasiStok
import uniffi.ata_ffi.FfiHakMenuPengguna
import uniffi.ata_ffi.FfiItemMenungguDiperiksa
import uniffi.ata_ffi.FfiKaryawanDenganIzin
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiRingkasanStokBarang
import uniffi.ata_ffi.FfiStatusMarginOwner
import uniffi.ata_ffi.FfiUiException

data class KeadaanFiturInventory(
    val hakMenu: FfiHakMenuPengguna = FfiHakMenuPengguna(
        apakahOwner = false,
        bolehKelolaBarang = false,
        bolehTambahBarang = false,
        bolehIsiHargaBeli = false,
        bolehUbahHarga = false,
        bolehKelolaKaryawan = false,
        bolehLihatMargin = false,
        kunciMarginAktif = false,
    ),
    val ringkasanStokAktif: FfiRingkasanStokBarang? = null,
    val riwayatMutasiAktif: List<FfiBarisMutasiStok> = emptyList(),
    val statusScanBarcode: String? = null,
    val pengingatCadangan: String? = null,
    val hasilCsvEkspor: String? = null,
    val kodePemulihanTampil: String? = null,
    val hasilCadanganRingkas: String? = null,
    val daftarKaryawan: List<FfiKaryawanDenganIzin> = emptyList(),
    val daftarReview: List<FfiItemMenungguDiperiksa> = emptyList(),
    val hasilMarginPerProduk: Map<String, FfiStatusMarginOwner> = emptyMap(),
    val pesanErrorFitur: String? = null,
    val pesanSuksesFitur: String? = null,
    val filterAktif: uniffi.ata_ffi.FfiFilterBarangV10 = uniffi.ata_ffi.FfiFilterBarangV10.AKTIF,
    val ringkasanFilter: uniffi.ata_ffi.FfiRingkasanFilterBarang = uniffi.ata_ffi.FfiRingkasanFilterBarang(0u, 0u, 0u, 0u),
    val daftarPaketSembako: List<uniffi.ata_ffi.FfiItemPaketSembako> = emptyList(),
    val barisPratinjauCsv: List<uniffi.ata_ffi.FfiBarisPratinjauCsvV10> = emptyList(),
    val templateCsvV10: String = "",
    val productIdBarcodeKetemu: ByteArray? = null,
)

/**
 * Pengelola tipis untuk fitur Inventory `1d`, `2`, `3`, `4`, `5`.
 * Seluruh logika bisnis, validasi izin, kripto, stok bertingkat, dan kode pemulihan ada di `ata-core`.
 */
class PengelolaFiturInventory(
    private val appContext: Context,
    private val mesinProvider: () -> FfiMesinKasir?,
) {
    private val _state = MutableStateFlow(KeadaanFiturInventory())
    val state: StateFlow<KeadaanFiturInventory> = _state.asStateFlow()

    fun hapusPesan() {
        _state.value = _state.value.copy(
            pesanErrorFitur = null,
            pesanSuksesFitur = null,
            statusScanBarcode = null,
        )
    }

    fun tutupDialogKodePemulihan() {
        _state.value = _state.value.copy(kodePemulihanTampil = null)
    }

    fun segarkanHakMenu() {
        val m = mesinProvider() ?: return
        val hak = runCatching { m.hakMenuPenggunaFfi() }.getOrNull() ?: return
        val pengingat = runCatching { m.pengingatCadanganFfi() }.getOrNull()
        val ringkas = runCatching { m.ringkasanFilterBarangFfi() }.getOrNull()
            ?: _state.value.ringkasanFilter
        val paket = runCatching { uniffi.ata_ffi.daftarPaketSembakoFfi() }.getOrDefault(emptyList())
        val tmpl = runCatching { uniffi.ata_ffi.templateCsvKatalogV10Ffi() }.getOrDefault("")
        _state.value = _state.value.copy(
            hakMenu = hak,
            pengingatCadangan = pengingat,
            ringkasanFilter = ringkas,
            daftarPaketSembako = paket,
            templateCsvV10 = tmpl,
        )
    }

    fun pilihFilter(filter: uniffi.ata_ffi.FfiFilterBarangV10) {
        _state.value = _state.value.copy(filterAktif = filter)
        segarkanHakMenu()
    }

    fun hitungExpiredTambahBulan(tambahBulan: Int): String {
        val m = mesinProvider() ?: return ""
        return runCatching { m.hitungExpiredTambahBulanFfi(tambahBulan) }.getOrDefault("")
    }

    fun pratinjauCsvV10(isiCsv: String) {
        val m = mesinProvider() ?: return
        try {
            val rows = m.pratinjauCsvV10Ffi(isiCsv)
            _state.value = _state.value.copy(
                barisPratinjauCsv = rows,
                pesanErrorFitur = null,
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(
                barisPratinjauCsv = emptyList(),
                pesanErrorFitur = TeksPesanAwam.untukError(err),
            )
        }
    }

    fun batalPratinjauCsv() {
        _state.value = _state.value.copy(barisPratinjauCsv = emptyList())
    }

    fun imporCsvV10Atomik(isiCsv: String, nomorBaris: List<UInt>, pinOpsional: String?): Boolean {
        val m = mesinProvider() ?: return false
        return try {
            val hasil = m.imporCsvV10AtomikFfi(isiCsv, nomorBaris, pinOpsional?.ifBlank { null })
            segarkanHakMenu()
            _state.value = _state.value.copy(
                barisPratinjauCsv = emptyList(),
                pesanErrorFitur = null,
                pesanSuksesFitur = "Berhasil impor ${hasil.jumlahDiimpor} barang. ${hasil.pesanPeringatanHapus}",
            )
            true
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
            false
        }
    }

    fun muatStokBarang(productId: ByteArray) {
        val m = mesinProvider() ?: return
        try {
            val r = m.ringkasanStokBarangFfi(productId)
            val mut = m.daftarMutasiStokFfi(productId)
            _state.value = _state.value.copy(
                ringkasanStokAktif = r,
                riwayatMutasiAktif = mut,
                pesanErrorFitur = null,
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun catatMutasiStok(
        productId: ByteArray,
        jumlahTeks: String,
        jenis: String,
        catatan: String,
        pin: String,
    ) {
        val m = mesinProvider() ?: return
        try {
            val r = m.catatMutasiStokTeksFfi(
                productId = productId,
                jumlahTeks = jumlahTeks,
                reasonKind = jenis,
                note = catatan,
                pinOpsional = pin.ifBlank { null },
            )
            val mut = m.daftarMutasiStokFfi(productId)
            _state.value = _state.value.copy(
                ringkasanStokAktif = r,
                riwayatMutasiAktif = mut,
                pesanErrorFitur = null,
                pesanSuksesFitur = "Mutasi stok tersimpan: ${r.stokTampil}",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun aturStokMinimum(productId: ByteArray, minimumTeks: String, pin: String) {
        val m = mesinProvider() ?: return
        try {
            val r = m.aturStokMinimumTeksFfi(
                productId = productId,
                minimumTeks = minimumTeks,
                pinOpsional = pin.ifBlank { null },
            )
            _state.value = _state.value.copy(
                ringkasanStokAktif = r,
                pesanErrorFitur = null,
                pesanSuksesFitur = "Batas stok minimum disimpan.",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun cariBarcodeMentah(raw: String, onKetemuNama: (String) -> Unit) {
        val m = mesinProvider() ?: return
        try {
            val hasil = m.cariBarangDariBarcodeFfi(raw)
            if (hasil == null) {
                _state.value = _state.value.copy(statusScanBarcode = "Barcode tidak ditemukan di katalog.")
            } else {
                _state.value = _state.value.copy(
                    statusScanBarcode = "Ditemukan: ${hasil.productName} (${hasil.sku})",
                )
                onKetemuNama(hasil.productName)
            }
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(statusScanBarcode = TeksPesanAwam.untukError(err))
        }
    }

    fun eksporCsv() {
        val m = mesinProvider() ?: return
        try {
            val csv = m.eksporCsvTanpaHargaBeliFfi()
            _state.value = _state.value.copy(
                hasilCsvEkspor = csv,
                pesanErrorFitur = null,
                pesanSuksesFitur = "CSV berhasil dibuat (tanpa harga beli).",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun imporCsv(isiCsv: String, pinOwner: String) {
        val m = mesinProvider() ?: return
        try {
            val laporan = m.imporCsvKatalogFfi(isiCsv, pinOwner.ifBlank { null })
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = "Impor selesai (${laporan.jumlahDiimpor} barang). ${laporan.pesanPeringatanHapus}",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun terbitkanKodePemulihan(pinOwner: String) {
        val m = mesinProvider() ?: return
        try {
            val kode = m.terbitkanKodePemulihanFfi(pinOwner)
            _state.value = _state.value.copy(
                kodePemulihanTampil = kode,
                pesanErrorFitur = null,
                pesanSuksesFitur = "Kode Pemulihan diterbitkan. Catat sekarang.",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun buatCadangan(pinOwner: String): ByteArray? {
        val m = mesinProvider() ?: return null
        return try {
            val blob = m.buatCadanganTerenkripsiFfi(pinOwner, null)
            _state.value = _state.value.copy(
                hasilCadanganRingkas = "Cadangan ATABKP02 siap (${blob.size} byte).",
                pengingatCadangan = null,
                pesanErrorFitur = null,
                pesanSuksesFitur = "Cadangan penuh ATABKP02 berhasil dibuat.",
            )
            blob
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
            null
        }
    }

    fun pulihkanCadanganBytes(raw: ByteArray, kode: String) {
        val m = mesinProvider() ?: return
        try {
            val pesan = m.pulihkanCadanganFfi(raw, kode)
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = pesan,
            )
        } catch (err: Exception) {
            val pesan = if (err is FfiUiException) TeksPesanAwam.untukError(err) else "Format cadangan tidak valid."
            _state.value = _state.value.copy(pesanErrorFitur = pesan)
        }
    }

    fun pulihkanCadangan(base64: String, kode: String) {
        try {
            val raw = Base64.decode(base64.trim(), Base64.DEFAULT)
            pulihkanCadanganBytes(raw, kode)
        } catch (_: Exception) {
            _state.value = _state.value.copy(pesanErrorFitur = "Format cadangan tidak valid.")
        }
    }

    fun resetPinPemulihan(kode: String, pinBaru: String) {
        val m = mesinProvider() ?: return
        try {
            val akunOwner = m.stateSaatIni().users.firstOrNull()
                ?: run {
                    _state.value = _state.value.copy(pesanErrorFitur = "Belum ada akun owner pada perangkat ini.")
                    return
                }
            val pesan = m.resetPinPemulihanFfi(akunOwner.userId, kode, pinBaru)
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = pesan,
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun muatKaryawanDanReview() {
        val m = mesinProvider() ?: return
        val daftar = runCatching { m.daftarKaryawanDenganIzinFfi() }.getOrDefault(emptyList())
        val review = runCatching { m.daftarMenungguDiperiksaFfi() }.getOrDefault(emptyList())
        _state.value = _state.value.copy(
            daftarKaryawan = daftar,
            daftarReview = review,
        )
    }

    fun tambahKaryawan(nama: String, peran: String, pinKaryawan: String, pinOwner: String) {
        val m = mesinProvider() ?: return
        try {
            m.tambahKaryawanOlehOwnerFfi(nama, peran, pinKaryawan, pinOwner)
            muatKaryawanDanReview()
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = "Karyawan '$nama' ditambahkan (semua izin awalnya mati).",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun aturIzinKaryawan(
        targetUserId: ByteArray,
        jenis: uniffi.ata_ffi.FfiJenisIzinDelegasi,
        aktif: Boolean,
        pinOwner: String,
    ) {
        val m = mesinProvider() ?: return
        try {
            m.aturIzinKaryawanJenisFfi(
                targetUserId = targetUserId,
                jenis = jenis,
                aktif = aktif,
                note = if (aktif) "Diaktifkan owner" else "Dicabut owner",
                pinOwner = pinOwner,
            )
            muatKaryawanDanReview()
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = "Izin diperbarui.",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun selesaikanReview(itemId: Long, setujui: Boolean, pinOwner: String) {
        val m = mesinProvider() ?: return
        try {
            m.selesaikanReviewOwnerFfi(itemId, setujui, pinOwner)
            muatKaryawanDanReview()
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = if (setujui) "Aksi disetujui." else "Aksi ditolak.",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    private fun ambilKekMarginOwner(): ByteArray? {
        val fileDb = File(appContext.noBackupFilesDir, "db/owner_margin.marker")
        return when (val hasil = KunciDbKeystore.ambilAtauBuatKunci(
            context = appContext,
            aliasKeystore = ALIAS_MARGIN_OWNER,
            namaBerkasKunci = BERKAS_MARGIN_OWNER,
            fileDb = fileDb,
        )) {
            is KunciDbKeystore.HasilKunci.Siap -> hasil.kunciBytes
            is KunciDbKeystore.HasilKunci.Gagal -> {
                _state.value = _state.value.copy(pesanErrorFitur = hasil.pesanAwam)
                null
            }
        }
    }

    fun nyalakanKunciMargin(pinOwner: String) {
        val m = mesinProvider() ?: return
        val kek = ambilKekMarginOwner() ?: return
        try {
            m.siapkanKunciMarginOwnerFfi(kek, pinOwner)
            segarkanHakMenu()
            _state.value = _state.value.copy(
                pesanErrorFitur = null,
                pesanSuksesFitur = "Kunci margin owner berhasil diaktifkan.",
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    fun bukaMarginBarang(productId: ByteArray, skuKey: String, pinOwner: String) {
        val m = mesinProvider() ?: return
        val kek = ambilKekMarginOwner() ?: return
        try {
            val status = m.bacaHargaBeliDanMarginOwnerFfi(kek, pinOwner, productId)
            val peta = _state.value.hasilMarginPerProduk.toMutableMap()
            peta[skuKey] = status
            _state.value = _state.value.copy(
                hasilMarginPerProduk = peta,
                pesanErrorFitur = null,
            )
        } catch (err: FfiUiException) {
            _state.value = _state.value.copy(pesanErrorFitur = TeksPesanAwam.untukError(err))
        }
    }

    companion object {
        private const val ALIAS_MARGIN_OWNER = "ata.margin.v1"
        private const val BERKAS_MARGIN_OWNER = "margin_owner.wrap"
    }
}
