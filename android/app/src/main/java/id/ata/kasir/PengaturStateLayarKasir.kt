package id.ata.kasir

import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiViewState

/**
 * Status layar yang diamati Jetpack Compose.
 *
 * UI hanya membaca struktur ini dan tidak pernah menghitung uang atau membuka database langsung.
 * Diletakkan terpisah dari `KasirViewModel` agar aturan perpindahan layar dapat diuji unit di JVM.
 */
sealed interface UiKasirState {
    data object Memuat : UiKasirState

    data object PilihanAwal : UiKasirState

    data class DaftarPerangkat(
        val pesanError: String? = null,
        val pesanInfo: String? = null,
        val teksManual: String = "",
        val calonQr: DataQrDaftar? = null,
        val sedangMendaftar: Boolean = false,
        val bolehKembaliKePilihanAwal: Boolean = false,
    ) : UiKasirState

    data class PulihkanMintaKodeBaru(
        val pesanAman: String,
        val bolehKembaliKePilihanAwal: Boolean = false,
    ) : UiKasirState

    data class ErrorStatusAtauUrlHilang(
        val deviceRegistered: Boolean,
        val initialSyncDone: Boolean,
        val pesanAman: String,
        val inputUrl: String = "",
        val calonUrlPulih: String? = null,
        val sedangMemproses: Boolean = false,
        val pesanError: String? = null,
        val bolehKembaliKePilihanAwal: Boolean = false,
    ) : UiKasirState

    data class MenyiapkanDataToko(
        val viewState: FfiViewState,
        val pesanPeringatan: String? = null,
    ) : UiKasirState

    data class GagalFatal(val pesanAman: String) : UiKasirState

    data class Siap(
        val viewState: FfiViewState,
        val sibuk: Boolean = false,
        val pesanError: String? = null,
        val tokenBersihkanPin: Long = 0L,
        val sinkronBerhenti: Boolean = false,
        val bolehKembaliKePilihanAwal: Boolean = false,
    ) : UiKasirState
}

/**
 * Logika murni keputusan layar kasir tanpa ketergantungan Android agar mudah diuji di JVM.
 */
internal object PengaturStateLayarKasir {
    const val PESAN_KODE_TIDAK_DIKENALI: String = "Kode tidak dikenali. Minta kode baru."
    const val LABEL_STATUS_KIRIM_DATA: String = "Status kirim data"
    const val PESAN_PENGIRIMAN_BERHENTI: String =
        "Pengiriman data berhenti. Anda tetap bisa berjualan; catatan belum terkirim tetap aman."
    const val PESAN_DATA_BELUM_DIBUKA_AMAN: String =
        "Data di HP belum dapat dibuka dengan aman. Data lama tidak diubah atau dihapus."

    fun bolehKembaliKePilihanAwal(
        isDebugBuild: Boolean,
        modeContoh: Boolean,
        deviceRegistered: Boolean,
    ): Boolean = isDebugBuild && (modeContoh || !deviceRegistered)

    /**
     * Penjaga keluar ke Pilihan Awal (`BUG-0055`):
     * larangan keluar hanya berlaku untuk **mode toko** yang sudah terdaftar, bukan **mode latihan**
     * (karena `isi_data_contoh_dev` ikut menulis baris `device_state` sehingga `deviceRegistered == true`).
     */
    fun bolehKeluarKePilihanAwal(
        isDebugBuild: Boolean,
        sedangModeLatihan: Boolean,
        deviceRegistered: Boolean,
    ): Boolean = bolehKembaliKePilihanAwal(
        isDebugBuild = isDebugBuild,
        modeContoh = sedangModeLatihan,
        deviceRegistered = deviceRegistered,
    )

    /** Menentukan apakah tombol Kembali HP pada layar utama harus kembali ke Pilihan Awal. */
    fun tombolKembaliHpKePilihanAwal(
        screen: FfiScreen,
        bolehKembaliKePilihanAwal: Boolean,
        cekTombolKembali: (FfiScreen, Boolean) -> Boolean = { layar, boleh ->
            uniffi.ata_ffi.bolehKembaliKePilihanAwalDiLayarFfi(layar, boleh)
        },
    ): Boolean = cekTombolKembali(screen, bolehKembaliKePilihanAwal)

    /**
     * Memperbarui state saat callback `ata-core` masuk.
     * - Tidak menimpa layar pendaftaran/pemulihan/pilihan awal.
     * - Jika sedang di `MenyiapkanDataToko` dan `initialSyncDone == true`, langsung pindah ke `Siap`.
     * - Pada `Siap`, selalu mempertahankan `sinkronBerhenti` dan `bolehKembaliKePilihanAwal`.
     */
    fun saatStateMesinBerubah(
        sekarang: UiKasirState,
        viewState: FfiViewState,
        cekKeluarMenyiapkan: (Boolean) -> Boolean = { initialSyncDone ->
            uniffi.ata_ffi.harusKeluarMenyiapkanDataTokoFfi(initialSyncDone)
        },
    ): UiKasirState = when (sekarang) {
        is UiKasirState.Siap -> sekarang.copy(viewState = viewState)
        is UiKasirState.MenyiapkanDataToko -> {
            if (cekKeluarMenyiapkan(viewState.sync.initialSyncDone)) {
                UiKasirState.Siap(viewState = viewState, sinkronBerhenti = false)
            } else {
                sekarang.copy(viewState = viewState)
            }
        }
        else -> sekarang
    }

    /**
     * Memperbarui `UiKasirState.Siap` sesudah aksi (login, logout, jual, bayar, tutup kasir, dll.)
     * sambil selalu mempertahankan `sinkronBerhenti` dan `bolehKembaliKePilihanAwal`.
     */
    fun saatAksiSelesai(
        sekarang: UiKasirState.Siap,
        viewState: FfiViewState,
        sibuk: Boolean,
        pesanError: String?,
        tambahTokenPin: Boolean,
    ): UiKasirState.Siap = sekarang.copy(
        viewState = viewState,
        sibuk = sibuk,
        pesanError = pesanError,
        tokenBersihkanPin = if (tambahTokenPin) {
            sekarang.tokenBersihkanPin + 1L
        } else {
            sekarang.tokenBersihkanPin
        },
    )

    /**
     * Menerapkan hasil aksi (`login`, `bukaKasir`, `pindaiAtauCari`, `cariProduk`, `kirimAksi`)
     * ke state layar terbaru dari `_state.update`.
     *
     * - Bila layar sudah bukan `UiKasirState.Siap`, hasil diabaikan.
     * - Bila `viewState == null` (aksi gagal), `viewState` terbaru dipertahankan dan `pesanError` diisi.
     * - Bila `matikanSibuk == false` (mis. pencarian), flag `sibuk` milik aksi lain tetap terjaga.
     * - `sinkronBerhenti` dan `bolehKembaliKePilihanAwal` terbaru selalu dipertahankan lewat [saatAksiSelesai].
     */
    fun terapkanHasilAksi(
        sekarang: UiKasirState,
        viewState: FfiViewState?,
        pesanError: String?,
        matikanSibuk: Boolean = true,
        tambahTokenPin: Boolean = false,
    ): UiKasirState {
        if (sekarang !is UiKasirState.Siap) return sekarang
        return saatAksiSelesai(
            sekarang = sekarang,
            viewState = viewState ?: sekarang.viewState,
            sibuk = if (matikanSibuk) false else sekarang.sibuk,
            pesanError = pesanError,
            tambahTokenPin = tambahTokenPin,
        )
    }

    /**
     * Jika `initialSyncDone` sudah `true` ketika hendak masuk ke `MenyiapkanDataToko`,
     * langsung kembalikan `Siap` supaya callback yang datang lebih awal tidak membuat layar macet.
     */
    fun siapkanDataTokoAtauSiap(
        viewState: FfiViewState,
        pesanPeringatan: String?,
        cekKeluarMenyiapkan: (Boolean) -> Boolean = { initialSyncDone ->
            uniffi.ata_ffi.harusKeluarMenyiapkanDataTokoFfi(initialSyncDone)
        },
    ): UiKasirState = if (cekKeluarMenyiapkan(viewState.sync.initialSyncDone)) {
        UiKasirState.Siap(viewState = viewState, sinkronBerhenti = false)
    } else {
        UiKasirState.MenyiapkanDataToko(
            viewState = viewState,
            pesanPeringatan = pesanPeringatan,
        )
    }
}
