package id.ata.kasir

import android.content.Context
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import uniffi.ata_ffi.FfiAction
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiPemicuSinkron
import uniffi.ata_ffi.FfiPengamatState
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiViewState

/**
 * Status layar yang diamati Jetpack Compose.
 *
 * UI hanya membaca struktur ini dan tidak pernah menghitung uang atau membuka database langsung.
 */
sealed interface UiKasirState {
    data object Memuat : UiKasirState

    data class GagalFatal(val pesanAman: String) : UiKasirState

    data class Siap(
        val viewState: FfiViewState,
        val sibuk: Boolean = false,
        val pesanError: String? = null,
        val tokenBersihkanPin: Long = 0L,
    ) : UiKasirState
}

/**
 * ViewModel non-Compose untuk menahan instance [FfiMesinKasir] agar tahan rotasi layar.
 *
 * Seluruh operasi berat (Android Keystore, buka SQLCipher, Argon2id, dan `dispatch`)
 * dijalankan di thread I/O khusus agar main thread tidak pernah macet (mencegah ANR).
 */
class KasirViewModel(
    appContext: Context,
) : ViewModel() {
    private val context = appContext.applicationContext
    private val executorIo = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "ata-core-io").apply { isDaemon = true }
    }
    private val executorSinkron = Executors.newSingleThreadScheduledExecutor { runnable ->
        Thread(runnable, "ata-sync-trigger").apply { isDaemon = true }
    }
    private val dispatcherIo = executorIo.asCoroutineDispatcher()

    private var mesin: FfiMesinKasir? = null
    private var idPengamat: ULong? = null
    private var sudahMulai = false
    @Volatile
    private var aplikasiAktif = false
    @Volatile
    private var klienSinkronTerpasang = false
    private var tugasBerkala: ScheduledFuture<*>? = null

    private val pengamatState = object : FfiPengamatState {
        override fun saatBerubah(state: FfiViewState) {
            try {
                _state.update { sekarang ->
                    when (sekarang) {
                        is UiKasirState.Siap -> sekarang.copy(viewState = state)
                        else -> UiKasirState.Siap(viewState = state)
                    }
                }
            } catch (_: Throwable) {
                // Syarat #6: kesalahan callback tidak boleh mematikan aplikasi atau pekerja latar.
            }
        }
    }

    private val _state = MutableStateFlow<UiKasirState>(UiKasirState.Memuat)
    val state: StateFlow<UiKasirState> = _state.asStateFlow()

    private val _temaAktif = MutableStateFlow(PenyimpanTema.muat(context))
    val temaAktif: StateFlow<TemaAta> = _temaAktif.asStateFlow()

    fun pilihTema(tema: TemaAta) {
        PenyimpanTema.simpan(context, tema)
        _temaAktif.value = tema
    }

    suspend fun inisialisasiJikaPerlu() {
        if (sudahMulai) return
        sudahMulai = true
        _state.value = UiKasirState.Memuat

        val hasil = withContext(dispatcherIo) {
            try {
                val penyimpan = PenyimpanKunciDb.dariContext(context)
                val jam = SumberJamAndroid()
                val pembuatId = PembuatIdAndroid()
                val instance = penyimpan.pakaiKunci { kunci ->
                    FfiMesinKasir.buka(
                        jalurDb = penyimpan.jalurDatabase,
                        kunciDb = kunci,
                        jam = jam,
                        idGen = pembuatId,
                        catalogVersion = VERSI_KATALOG_AWAL,
                    )
                }
                DataContohDev.isiJikaPerlu(instance)
                val subId = instance.subscribe(pengamatState)
                val awal = instance.stateSaatIni()
                Result.success(Triple(instance, subId, awal))
            } catch (e: KunciDbError) {
                Result.failure(e)
            } catch (e: FfiUiException) {
                Result.failure(e)
            } catch (e: Throwable) {
                Result.failure(e)
            }
        }

        hasil.onSuccess { (instance, subId, viewState) ->
            mesin = instance
            idPengamat = subId
            _state.value = UiKasirState.Siap(viewState = viewState)
            if (aplikasiAktif) {
                saatAplikasiDibuka()
            }
        }.onFailure { err ->
            val pesan = when (err) {
                is KunciDbError -> err.message ?: "Kunci database tidak dapat dibuka."
                is FfiUiException -> terjemahkanError(err)
                else -> "Aplikasi belum dapat membuka penyimpanan lokal dengan aman."
            }
            _state.value = UiKasirState.GagalFatal(pesan)
        }
    }

    /**
     * Memasang pengirim & pengunduh HTTPS untuk perangkat terdaftar (dipanggil oleh alur `4.2b.5`).
     *
     * Sengaja TIDAK dipanggil pada mode data contoh.
     */
    fun pasangKlienSinkron(klien: KlienSinkronHttps) {
        val instance = mesin ?: return
        executorSinkron.execute {
            try {
                instance.pasangPengirimSinkron(klien.sebagaiFfiPengirim())
                instance.pasangPengunduhSinkron(klien)
                klienSinkronTerpasang = true
                if (aplikasiAktif) {
                    jalankanPemicuLatar(instance, FfiPemicuSinkron.SAAT_APLIKASI_DIBUKA, lewatiBackoffUnduh = true)
                    mulaiJadwalBerkalaJikaPerlu(instance)
                }
            } catch (_: Throwable) {
                // Jangan menjatuhkan aplikasi bila pemasangan klien gagal.
            }
        }
    }

    /** Dipanggil dari `MainActivity.onStart()` untuk melanjutkan unduh & menyalakan pemicu 30 detik. */
    fun saatAplikasiDibuka() {
        aplikasiAktif = true
        val instance = mesin ?: return
        executorSinkron.execute {
            try {
                instance.lanjutkanUnduh()
            } catch (_: Throwable) {
                // Abaikan error sementara agar layar tetap terbuka.
            }
            if (klienSinkronTerpasang) {
                jalankanPemicuLatar(instance, FfiPemicuSinkron.SAAT_APLIKASI_DIBUKA, lewatiBackoffUnduh = true)
                mulaiJadwalBerkalaJikaPerlu(instance)
            }
        }
    }

    /** Dipanggil dari `MainActivity.onStop()` untuk menghentikan pemicu 30 detik & menjeda unduh. */
    fun saatAplikasiDiLatar() {
        aplikasiAktif = false
        hentikanJadwalBerkala()
        val instance = mesin ?: return
        executorSinkron.execute {
            try {
                instance.jedaUnduh()
            } catch (_: Throwable) {
                // Abaikan error sementara saat aplikasi masuk latar.
            }
        }
    }

    /** Menjalankan pemicu sinkronisasi naik manual di luar Main thread saat `sync.connected == true`. */
    fun kirimSekarang() {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        if (!saatIni.viewState.sync.connected) return
        executorSinkron.execute {
            try {
                instance.picuSinkron(FfiPemicuSinkron.MANUAL)
            } catch (_: Throwable) {
                // Error sinkron dicatat di state ata-core; UI tidak crash.
            }
        }
    }

    private fun mulaiJadwalBerkalaJikaPerlu(instance: FfiMesinKasir) {
        if (tugasBerkala != null || !aplikasiAktif || !klienSinkronTerpasang) return
        tugasBerkala = executorSinkron.scheduleAtFixedRate(
            {
                if (!aplikasiAktif || !klienSinkronTerpasang) return@scheduleAtFixedRate
                jalankanPemicuLatar(instance, FfiPemicuSinkron.BERKALA, lewatiBackoffUnduh = false)
            },
            INTERVAL_SINKRON_BERKALA_DETIK,
            INTERVAL_SINKRON_BERKALA_DETIK,
            TimeUnit.SECONDS,
        )
    }

    private fun hentikanJadwalBerkala() {
        tugasBerkala?.cancel(false)
        tugasBerkala = null
    }

    private fun jalankanPemicuLatar(
        instance: FfiMesinKasir,
        pemicu: FfiPemicuSinkron,
        lewatiBackoffUnduh: Boolean,
    ) {
        try {
            if (lewatiBackoffUnduh) {
                instance.picuUnduhAplikasiDibuka()
            } else {
                instance.picuUnduh()
            }
        } catch (_: Throwable) {
            // Jangan menghentikan pemicu sinkron naik bila pemicu unduh gagal.
        }
        try {
            instance.picuSinkron(pemicu)
        } catch (_: Throwable) {
            // Jangan mematikan thread penjadwal bila sinkron naik gagal.
        }
    }

    suspend fun login(userId: ByteArray, pin: String) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        if (saatIni.sibuk) return

        _state.value = saatIni.copy(sibuk = true, pesanError = null)
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(
                    instance.dispatch(
                        FfiAction.Login(
                            userId = userId,
                            pin = pin,
                        ),
                    ),
                )
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }

        val tokenBaru = saatIni.tokenBersihkanPin + 1L
        hasil.onSuccess { viewState ->
            _state.value = UiKasirState.Siap(
                viewState = viewState,
                sibuk = false,
                pesanError = null,
                tokenBersihkanPin = tokenBaru,
            )
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal memverifikasi PIN."
            _state.value = saatIni.copy(
                sibuk = false,
                pesanError = pesan,
                tokenBersihkanPin = tokenBaru,
            )
        }
    }

    suspend fun bukaKasir(teksModalAwal: String) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        if (saatIni.sibuk) return

        val bersih = teksModalAwal.trim()
        val modalAwal = bersih.toLongOrNull()
        if (bersih.isEmpty() || modalAwal == null) {
            _state.value = saatIni.copy(
                pesanError = "Masukkan modal awal berupa angka bulat rupiah.",
            )
            return
        }

        _state.value = saatIni.copy(sibuk = true, pesanError = null)
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(
                    instance.dispatch(
                        FfiAction.OpenSession(openingCash = modalAwal),
                    ),
                )
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }

        hasil.onSuccess { viewState ->
            _state.value = saatIni.copy(
                viewState = viewState,
                sibuk = false,
                pesanError = null,
            )
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal membuka sesi kasir."
            _state.value = saatIni.copy(
                sibuk = false,
                pesanError = pesan,
            )
        }
    }

    suspend fun logout() {
        kirimAksi(FfiAction.Logout, "Gagal keluar akun.")
    }

    suspend fun pindaiBarcode(kode: String) {
        val bersih = kode.trim()
        if (bersih.isEmpty()) return
        kirimAksi(FfiAction.Scan(barcode = bersih), "Gagal memindai barcode.")
    }

    /**
     * Dipakai oleh satu kotak terpadu "Scan barcode atau cari barang...".
     *
     * Mencoba `Scan` terlebih dahulu; jika bukan barcode yang cocok (`PRODUCT_NOT_FOUND`),
     * langsung menampilkan hasil `Search` berdasarkan nama/SKU tanpa mengganggu kasir.
     */
    suspend fun pindaiAtauCari(teks: String): Boolean {
        val bersih = teks.trim()
        if (bersih.isEmpty()) return false
        val saatIni = _state.value as? UiKasirState.Siap ?: return false
        val instance = mesin ?: return false
        if (saatIni.sibuk) return false

        _state.value = saatIni.copy(sibuk = true, pesanError = null)
        val hasilScan = withContext(dispatcherIo) {
            try {
                Result.success(instance.dispatch(FfiAction.Scan(barcode = bersih)))
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }

        val errScan = hasilScan.exceptionOrNull()
        if (hasilScan.isSuccess) {
            val viewState = hasilScan.getOrNull() ?: return false
            _state.value = saatIni.copy(
                viewState = viewState,
                sibuk = false,
                pesanError = null,
            )
            return true
        }

        if (errScan is FfiUiException.Kode && errScan.code == FfiUiErrorCode.PRODUCT_NOT_FOUND) {
            val hasilCari = withContext(dispatcherIo) {
                try {
                    Result.success(instance.dispatch(FfiAction.Search(query = bersih, page = 0u)))
                } catch (e: FfiUiException) {
                    Result.failure(e)
                }
            }
            hasilCari.onSuccess { viewState ->
                _state.value = saatIni.copy(
                    viewState = viewState,
                    sibuk = false,
                    pesanError = null,
                )
            }.onFailure { err ->
                val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal mencari barang."
                _state.value = saatIni.copy(
                    sibuk = false,
                    pesanError = pesan,
                )
            }
            return false
        }

        val pesan = if (errScan is FfiUiException) terjemahkanError(errScan) else "Gagal memindai barcode."
        _state.value = saatIni.copy(
            sibuk = false,
            pesanError = pesan,
        )
        return false
    }

    suspend fun cariProduk(query: String, page: UInt) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(instance.dispatch(FfiAction.Search(query = query, page = page)))
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }
        val terbaru = _state.value as? UiKasirState.Siap ?: saatIni
        hasil.onSuccess { viewState ->
            _state.value = terbaru.copy(
                viewState = viewState,
                pesanError = null,
            )
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal mencari barang."
            _state.value = terbaru.copy(pesanError = pesan)
        }
    }

    suspend fun tambahProduk(productId: ByteArray, qtyMilli: Long = 1_000L) {
        kirimAksi(
            FfiAction.AddItem(productId = productId, qtyMilli = qtyMilli),
            "Gagal menambahkan barang ke keranjang.",
        )
    }

    suspend fun ubahJumlahBaris(lineNo: Long, qtyMilli: Long, revision: Long) {
        kirimAksi(
            FfiAction.SetQty(lineNo = lineNo, qtyMilli = qtyMilli, revision = revision),
            "Gagal mengubah jumlah barang.",
        )
    }

    suspend fun hapusBaris(lineNo: Long, revision: Long) {
        kirimAksi(
            FfiAction.RemoveLine(lineNo = lineNo, revision = revision),
            "Gagal menghapus barang dari keranjang.",
        )
    }

    suspend fun tahanKeranjang(cartId: ByteArray, revision: Long) {
        kirimAksi(
            FfiAction.HoldCart(cartId = cartId, revision = revision),
            "Gagal menahan keranjang.",
        )
    }

    suspend fun lanjutkanKeranjang(cartId: ByteArray, revision: Long) {
        kirimAksi(
            FfiAction.ResumeCart(cartId = cartId, revision = revision),
            "Gagal melanjutkan keranjang.",
        )
    }

    suspend fun batalkanKeranjang(cartId: ByteArray, revision: Long) {
        kirimAksi(
            FfiAction.DropCart(cartId = cartId, revision = revision),
            "Gagal membatalkan keranjang.",
        )
    }

    suspend fun bukaBayar() {
        kirimAksi(
            FfiAction.Navigate(screen = FfiScreen.BAYAR),
            "Gagal membuka layar pembayaran.",
        )
    }

    suspend fun kembaliKeJual() {
        kirimAksi(
            FfiAction.Navigate(screen = FfiScreen.JUAL),
            "Gagal kembali ke layar Jual.",
        )
    }

    suspend fun bayarTunai(cartId: ByteArray, revision: Long, teksUangDiterima: String) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val bersih = teksUangDiterima.trim()
        val uangDiterima = bersih.toLongOrNull()
        if (bersih.isEmpty() || uangDiterima == null || uangDiterima < 0L) {
            _state.value = saatIni.copy(
                pesanError = "Masukkan uang diterima berupa angka bulat rupiah.",
            )
            return
        }
        kirimAksi(
            FfiAction.PayCash(
                cartId = cartId,
                revision = revision,
                paid = uangDiterima,
            ),
            "Gagal memproses pembayaran tunai.",
        )
    }

    suspend fun bukaTutupKasir() {
        kirimAksi(
            FfiAction.Navigate(screen = FfiScreen.TUTUP_KASIR),
            "Gagal membuka layar Tutup kasir.",
        )
    }

    suspend fun bukaStatusSinkron() {
        kirimAksi(
            FfiAction.Navigate(screen = FfiScreen.STATUS_SINKRON),
            "Gagal membuka layar Status sinkron.",
        )
    }

    suspend fun tutupKasir(teksUangDihitung: String, teksUangDisetor: String) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val bersihHitung = teksUangDihitung.trim()
        val bersihSetor = teksUangDisetor.trim()
        val uangDihitung = bersihHitung.toLongOrNull()
        val uangDisetor = bersihSetor.toLongOrNull()
        if (bersihHitung.isEmpty() || uangDihitung == null || uangDihitung < 0L) {
            _state.value = saatIni.copy(
                pesanError = "Masukkan uang dihitung berupa angka bulat rupiah.",
            )
            return
        }
        if (bersihSetor.isEmpty() || uangDisetor == null || uangDisetor < 0L) {
            _state.value = saatIni.copy(
                pesanError = "Masukkan uang disetor berupa angka bulat rupiah.",
            )
            return
        }
        kirimAksi(
            FfiAction.CloseSession(
                countedCash = uangDihitung,
                depositedCash = uangDisetor,
            ),
            "Gagal menutup sesi kasir.",
        )
    }

    private suspend fun kirimAksi(action: FfiAction, pesanGagalDefault: String) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        if (saatIni.sibuk) return

        _state.value = saatIni.copy(sibuk = true, pesanError = null)
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(instance.dispatch(action))
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }

        hasil.onSuccess { viewState ->
            _state.value = saatIni.copy(
                viewState = viewState,
                sibuk = false,
                pesanError = null,
            )
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else pesanGagalDefault
            _state.value = saatIni.copy(
                sibuk = false,
                pesanError = pesan,
            )
        }
    }

    override fun onCleared() {
        aplikasiAktif = false
        hentikanJadwalBerkala()
        val instance = mesin
        val subId = idPengamat
        idPengamat = null
        if (instance != null && subId != null) {
            try {
                instance.unsubscribe(subId)
            } catch (_: Throwable) {
                // Abaikan error saat pelepasan ViewModel.
            }
        }
        executorSinkron.shutdownNow()
        executorIo.shutdown()
        super.onCleared()
    }

    companion object {
        private const val VERSI_KATALOG_AWAL: ULong = 1uL
        private const val INTERVAL_SINKRON_BERKALA_DETIK: Long = 30L
        private val FORMAT_JAM: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm")

        fun factory(context: Context): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    return KasirViewModel(context.applicationContext) as T
                }
            }

        private fun terjemahkanError(err: FfiUiException): String {
            if (err !is FfiUiException.Kode) return "Terjadi kesalahan yang tidak dikenali."
            return when (err.code) {
                FfiUiErrorCode.INVALID_PIN -> {
                    val sisa = ambilNilaiDetail(err.detail, "sisa_percobaan=")
                    if (sisa != null) {
                        "PIN salah. Sisa percobaan sebelum terkunci: $sisa."
                    } else {
                        "PIN salah."
                    }
                }
                FfiUiErrorCode.USER_LOCKED -> {
                    val epochMs = ambilNilaiDetail(err.detail, "locked_until_ms=")?.toLongOrNull()
                    if (epochMs != null) {
                        val jamBuka = Instant.ofEpochMilli(epochMs)
                            .atZone(ZoneId.systemDefault())
                            .format(FORMAT_JAM)
                        "Akun terkunci sementara sampai pukul $jamBuka."
                    } else {
                        "Akun terkunci sementara karena terlalu banyak salah PIN."
                    }
                }
                FfiUiErrorCode.USER_NOT_FOUND -> "Akun pengguna tidak ditemukan."
                FfiUiErrorCode.USER_INACTIVE -> "Akun pengguna sedang tidak aktif."
                FfiUiErrorCode.UNAUTHORIZED -> "Silakan masuk terlebih dahulu."
                FfiUiErrorCode.SESSION_ALREADY_OPEN -> "Sesi kasir sudah terbuka."
                FfiUiErrorCode.NO_OPEN_SESSION -> "Belum ada sesi kasir yang terbuka."
                FfiUiErrorCode.STALE_CART -> "Keranjang sudah berubah. Silakan ulangi tindakan Anda."
                FfiUiErrorCode.CART_NOT_FOUND -> "Keranjang tidak ditemukan."
                FfiUiErrorCode.CART_NOT_OPEN -> "Keranjang sedang tidak aktif."
                FfiUiErrorCode.CART_NOT_HELD -> "Keranjang tidak dalam status ditahan."
                FfiUiErrorCode.CART_EMPTY -> "Keranjang masih kosong."
                FfiUiErrorCode.PRODUCT_NOT_FOUND -> "Barang atau barcode tidak ditemukan."
                FfiUiErrorCode.PRODUCT_INACTIVE -> "Barang sedang tidak aktif."
                FfiUiErrorCode.PRICE_NOT_FOUND -> "Harga aktif barang belum tersedia."
                FfiUiErrorCode.INSUFFICIENT_PAYMENT -> "Uang yang diterima kurang dari total tagihan."
                FfiUiErrorCode.ARITHMETIC_OVERFLOW -> "Nilai melebihi batas perhitungan aman."
                FfiUiErrorCode.INVALID_INPUT -> "Masukan tidak valid. Periksa kembali nilai yang diisi."
                FfiUiErrorCode.DEVICE_NOT_READY -> "Data perangkat belum siap."
                FfiUiErrorCode.DB_ERROR -> "Penyimpanan lokal bermasalah. Data Anda tidak diubah."
                else -> "Permintaan ditolak (${err.code})."
            }
        }

        private fun ambilNilaiDetail(detail: String?, prefix: String): String? {
            if (detail == null || !detail.startsWith(prefix)) return null
            return detail.removePrefix(prefix).ifBlank { null }
        }
    }
}
