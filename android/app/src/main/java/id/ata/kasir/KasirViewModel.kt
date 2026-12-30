package id.ata.kasir

import android.content.Context
import android.content.pm.ApplicationInfo
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ata_ffi.FfiAction
import uniffi.ata_ffi.FfiBarangBaruInput
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiHasilTambahBarisSatuan
import uniffi.ata_ffi.FfiMesinKasir
import uniffi.ata_ffi.FfiPengamatState
import uniffi.ata_ffi.FfiSatuanInput
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiTambahBarisSatuanInput
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException
import uniffi.ata_ffi.FfiViewState

/**
 * ViewModel non-Compose untuk menahan instance [FfiMesinKasir] dan tepat satu instance
 * [PengaturDaftarPerangkat] agar tahan rotasi layar dan menjaga proteksi ketuk ganda.
 *
 * Seluruh operasi berat (Android Keystore, buka SQLCipher, Argon2id, `dispatch`, dan `enroll`)
 * dijalankan di thread I/O khusus agar main thread tidak pernah macet (mencegah ANR).
 */
class KasirViewModel(
    appContext: Context,
) : ViewModel() {
    private val context = appContext.applicationContext
    private val isDebugBuild: Boolean =
        (context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
    private val penyimpanStatus = PenyimpanStatusDaftarFile(context.noBackupFilesDir)

    private val executorIo = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "ata-core-io").apply { isDaemon = true }
    }
    private val executorDaftar = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "ata-enroll-io").apply { isDaemon = true }
    }
    private val executorSinkron = Executors.newSingleThreadScheduledExecutor { runnable ->
        Thread(runnable, "ata-sync-trigger").apply { isDaemon = true }
    }
    private val dispatcherIo = executorIo.asCoroutineDispatcher()
    private val dispatcherDaftar = executorDaftar.asCoroutineDispatcher()

    private var mesin: FfiMesinKasir? = null
    private var idPengamat: ULong? = null
    private var pengaturDaftar: PengaturDaftarPerangkat? = null
    @Volatile
    private var sedangModeLatihan = false
    private var sudahMulai = false
    @Volatile
    private var aplikasiAktif = false
    @Volatile
    private var pengendaliSinkron: PengendaliSiklusSinkron? = null

    private val pengamatState = object : FfiPengamatState {
        override fun saatBerubah(state: FfiViewState) {
            try {
                _state.update { sekarang ->
                    PengaturStateLayarKasir.saatStateMesinBerubah(sekarang, state)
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

    fun inisialisasiJikaPerlu() {
        if (sudahMulai) return
        sudahMulai = true
        _state.value = UiKasirState.Memuat

        viewModelScope.launch {
            val status = withContext(dispatcherIo) { penyimpanStatus.muat() }
            if (!isDebugBuild) {
                bukaModeToko(simpanMode = false)
                return@launch
            }
            when (status.modeAktif) {
                ModeAplikasi.CONTOH -> bukaModeContoh(simpanMode = false)
                ModeAplikasi.TOKO -> bukaModeToko(simpanMode = false)
                ModeAplikasi.BELUM_DIPILIH -> {
                    val fileDbToko = File(context.noBackupFilesDir, PenyimpanKunciDb.NAMA_FILE_DB_TOKO)
                    if (fileDbToko.exists()) {
                        bukaModeToko(simpanMode = false, kembaliPilihanJikaBelumDaftar = true)
                    } else {
                        _state.value = UiKasirState.PilihanAwal
                    }
                }
            }
        }
    }

    /** Memilih Mode Latihan offline (khusus debug; memakai database latihan terpisah). */
    fun pilihModeContoh() {
        if (!isDebugBuild) return
        viewModelScope.launch {
            lepasMesinAktif()
            bukaModeContoh(simpanMode = true)
        }
    }

    /** Memilih Mode Toko (tanpa data latihan). */
    fun pilihModeToko() {
        viewModelScope.launch {
            lepasMesinAktif()
            bukaModeToko(simpanMode = true)
        }
    }

    /**
     * Kembali ke Pilihan Awal selama di mode latihan atau mode toko yang belum terdaftar.
     * Larangan keluar hanya berlaku untuk mode toko yang sudah terdaftar (`BUG-0055`).
     */
    fun kembaliKePilihanAwal() {
        if (!isDebugBuild) return
        viewModelScope.launch {
            val modeLatihanSaatIni = sedangModeLatihan
            val sudahTerdaftar = withContext(dispatcherIo) {
                try {
                    mesin?.stateSaatIni()?.sync?.deviceRegistered == true
                } catch (_: Throwable) {
                    false
                }
            }
            val bolehKeluar = PengaturStateLayarKasir.bolehKeluarKePilihanAwal(
                isDebugBuild = isDebugBuild,
                sedangModeLatihan = modeLatihanSaatIni,
                deviceRegistered = sudahTerdaftar,
            )
            if (!bolehKeluar) return@launch
            lepasMesinAktif()
            withContext(dispatcherIo) {
                try {
                    val lama = penyimpanStatus.muat()
                    if (!lama.fileRusak) {
                        penyimpanStatus.simpanStatus(
                            statusBaru = lama.statusDaftar,
                            urlBaru = lama.serverUrl,
                            modeBaru = ModeAplikasi.BELUM_DIPILIH,
                        )
                    }
                } catch (_: Throwable) {
                    // Jangan halangi kembali ke Pilihan Awal saat status lokal belum bisa ditulis.
                }
            }
            _state.value = UiKasirState.PilihanAwal
        }
    }

    private suspend fun bukaModeContoh(simpanMode: Boolean) {
        _state.value = UiKasirState.Memuat
        val hasil = withContext(dispatcherIo) {
            try {
                if (simpanMode) {
                    val lama = penyimpanStatus.muat()
                    if (!lama.fileRusak) {
                        penyimpanStatus.simpanStatus(
                            statusBaru = lama.statusDaftar,
                            urlBaru = lama.serverUrl,
                            modeBaru = ModeAplikasi.CONTOH,
                        )
                    }
                }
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
            } catch (e: Throwable) {
                Result.failure(e)
            }
        }

        hasil.onSuccess { (instance, subId, viewState) ->
            pasangMesinDanPengendali(instance, subId)
            pengaturDaftar = null
            sedangModeLatihan = true
            _state.value = UiKasirState.Siap(
                viewState = viewState,
                bolehKembaliKePilihanAwal = PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                    isDebugBuild = isDebugBuild,
                    modeContoh = true,
                    deviceRegistered = false,
                ),
            )
            if (aplikasiAktif) {
                saatAplikasiDibuka()
            }
        }.onFailure { err ->
            _state.value = UiKasirState.GagalFatal(terjemahkanErrorInisialisasi(err))
        }
    }

    private suspend fun bukaModeToko(
        simpanMode: Boolean,
        kembaliPilihanJikaBelumDaftar: Boolean = false,
    ) {
        _state.value = UiKasirState.Memuat
        val hasil = withContext(dispatcherIo) {
            try {
                if (simpanMode) {
                    val lama = penyimpanStatus.muat()
                    if (!lama.fileRusak) {
                        penyimpanStatus.simpanStatus(
                            statusBaru = lama.statusDaftar,
                            urlBaru = lama.serverUrl,
                            modeBaru = ModeAplikasi.TOKO,
                        )
                    }
                }
                val penyimpan = PenyimpanKunciDb.untukToko(context)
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
                val subId = instance.subscribe(pengamatState)
                val awal = instance.stateSaatIni()
                Result.success(Triple(instance, subId, awal))
            } catch (e: Throwable) {
                Result.failure(e)
            }
        }

        hasil.onSuccess { (instance, subId, viewState) ->
            pasangMesinDanPengendali(instance, subId)
            sedangModeLatihan = false
            val pengatur = PengaturDaftarPerangkat(
                penyimpanSeed = PenyimpanSeedAndroid(context.noBackupFilesDir),
                penyimpanStatus = penyimpanStatus,
                pembuatBukti = PembuatBuktiDaftarFfi(),
                klienDaftar = KlienDaftarPerangkatHttps(),
                penyimpanDb = PenyimpanIdentitasDbFfi(instance),
                pemasangKlien = PemasangKlienSinkronKasir(
                    pasangKlien = { klien -> pasangKlienSinkron(klien) },
                ),
            )
            pengaturDaftar = pengatur

            if (kembaliPilihanJikaBelumDaftar && !viewState.sync.deviceRegistered) {
                lepasMesinAktif()
                _state.value = UiKasirState.PilihanAwal
                return@onSuccess
            }
            evaluasiDenganPengatur(pengatur, instance)
        }.onFailure { err ->
            _state.value = UiKasirState.GagalFatal(terjemahkanErrorInisialisasi(err))
        }
    }

    private fun pasangMesinDanPengendali(instance: FfiMesinKasir, subId: ULong) {
        mesin = instance
        idPengamat = subId
        pengendaliSinkron = PengendaliSiklusSinkron(
            executor = executorSinkron,
            intervalMs = INTERVAL_SINKRON_BERKALA_MS,
            aplikasiAktifAwal = aplikasiAktif,
            onLanjutkanUnduh = { instance.lanjutkanUnduh() },
            onJedaUnduh = { instance.jedaUnduh() },
            onPicuUnduh = { lewatiBackoff ->
                if (lewatiBackoff) {
                    instance.picuUnduhAplikasiDibuka()
                } else {
                    instance.picuUnduh()
                }
            },
            onPicuSinkron = { pemicu -> instance.picuSinkron(pemicu) },
        )
    }

    private suspend fun lepasMesinAktif() {
        pengendaliSinkron?.saatAplikasiDiLatar()
        val instance = mesin
        val subId = idPengamat
        mesin = null
        idPengamat = null
        pengendaliSinkron = null
        pengaturDaftar = null
        sedangModeLatihan = false
        if (instance != null && subId != null) {
            withContext(dispatcherIo) {
                try {
                    instance.unsubscribe(subId)
                } catch (_: Throwable) {
                    // Abaikan error pelepasan pengamat saat ganti mode.
                }
            }
        }
    }

    private suspend fun evaluasiDenganPengatur(
        pengatur: PengaturDaftarPerangkat,
        instance: FfiMesinKasir,
        pesanPeringatanAwal: String? = null,
    ) {
        val hasilEval = withContext(dispatcherDaftar) {
            try {
                val keputusan = pengatur.evaluasiSaatDibuka()
                val viewState = instance.stateSaatIni()
                Result.success(keputusan to viewState)
            } catch (e: Throwable) {
                Result.failure(e)
            }
        }
        hasilEval.onSuccess { (keputusan, viewState) ->
            val bolehKembali = PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                isDebugBuild = isDebugBuild,
                modeContoh = false,
                deviceRegistered = viewState.sync.deviceRegistered,
            )
            when (keputusan) {
                KeputusanAwalPendaftaran.TAMPILKAN_DAFTAR -> {
                    _state.value = UiKasirState.DaftarPerangkat(
                        bolehKembaliKePilihanAwal = bolehKembali,
                    )
                }
                KeputusanAwalPendaftaran.PULIHKAN_MINTA_KODE_BARU -> {
                    _state.value = UiKasirState.PulihkanMintaKodeBaru(
                        pesanAman = "Proses pendaftaran sebelumnya terhenti sebelum selesai. Demi keamanan, minta kode daftar baru dari admin lalu pindai ulang.",
                        bolehKembaliKePilihanAwal = bolehKembali,
                    )
                }
                KeputusanAwalPendaftaran.SIAPKAN_DATA_TOKO -> {
                    _state.value = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
                        viewState = viewState,
                        pesanPeringatan = pesanPeringatanAwal,
                    )
                    if (aplikasiAktif) {
                        saatAplikasiDibuka()
                    }
                }
                KeputusanAwalPendaftaran.SIAP_MASUK -> {
                    _state.value = UiKasirState.Siap(
                        viewState = viewState,
                        sinkronBerhenti = false,
                    )
                    if (aplikasiAktif) {
                        saatAplikasiDibuka()
                    }
                }
                KeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI -> {
                    // Syarat #2 PR-4: tetap boleh masuk dan berjualan; antrean tidak dihapus.
                    _state.value = UiKasirState.Siap(
                        viewState = viewState,
                        sinkronBerhenti = true,
                    )
                }
                KeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG -> {
                    val pesan = if (viewState.sync.deviceRegistered) {
                        "Alamat pusat Ata tidak ditemukan. Data toko tetap aman dan tidak dihapus."
                    } else {
                        "Pengaturan pendaftaran perlu diperbarui. Data di HP tidak dihapus."
                    }
                    _state.value = UiKasirState.ErrorStatusAtauUrlHilang(
                        deviceRegistered = viewState.sync.deviceRegistered,
                        initialSyncDone = viewState.sync.initialSyncDone,
                        pesanAman = pesan,
                        bolehKembaliKePilihanAwal = bolehKembali,
                    )
                }
            }
        }.onFailure {
            _state.value = UiKasirState.GagalFatal(
                "Aplikasi belum dapat membaca pengaturan pendaftaran.",
            )
        }
    }

    /** Memperbarui teks tempel manual pada layar pendaftaran. */
    fun perbaruiTeksManualQr(teks: String) {
        _state.update { sekarang ->
            if (sekarang is UiKasirState.DaftarPerangkat && !sekarang.sedangMendaftar) {
                sekarang.copy(teksManual = teks, pesanError = null)
            } else {
                sekarang
            }
        }
    }

    /** Memvalidasi hasil pindai kode atau tempel kode lalu membuka dialog konfirmasi alamat toko. */
    fun prosesTeksQr(raw: String) {
        val saatIni = _state.value as? UiKasirState.DaftarPerangkat ?: return
        if (saatIni.sedangMendaftar) return
        val hasil = try {
            Result.success(ParserQrDaftar.parse(raw))
        } catch (_: IllegalArgumentException) {
            Result.failure(IllegalArgumentException(PengaturStateLayarKasir.PESAN_KODE_TIDAK_DIKENALI))
        }
        hasil.onSuccess { qr ->
            _state.value = saatIni.copy(
                calonQr = qr,
                pesanError = null,
                pesanInfo = null,
            )
        }.onFailure {
            _state.value = saatIni.copy(
                calonQr = null,
                pesanError = PengaturStateLayarKasir.PESAN_KODE_TIDAK_DIKENALI,
            )
        }
    }

    /** Menutup dialog konfirmasi alamat toko tanpa mengirim permintaan jaringan. */
    fun batalKonfirmasiDaftar() {
        _state.update { sekarang ->
            if (sekarang is UiKasirState.DaftarPerangkat && !sekarang.sedangMendaftar) {
                sekarang.copy(calonQr = null)
            } else {
                sekarang
            }
        }
    }

    /**
     * Menjalankan `POST /v1/devices/enroll` di `viewModelScope` (syarat #4 PR-4) sehingga
     * hasilnya tidak hilang ketika layar diputar.
     */
    fun konfirmasiDaftar() {
        val saatIni = _state.value as? UiKasirState.DaftarPerangkat ?: return
        val qr = saatIni.calonQr ?: return
        val pengatur = pengaturDaftar ?: return
        val instance = mesin ?: return
        if (saatIni.sedangMendaftar) return

        _state.value = saatIni.copy(
            calonQr = null,
            sedangMendaftar = true,
            pesanError = null,
            pesanInfo = null,
        )

        viewModelScope.launch {
            val hasil = withContext(dispatcherDaftar) {
                try {
                    pengatur.daftarkan(qr)
                } catch (_: Throwable) {
                    HasilDaftarPerangkat.GagalBolehUlangQr(
                        "Pendaftaran belum berhasil. Anda bisa mencoba lagi dengan kode yang sama.",
                    )
                }
            }

            when (hasil) {
                is HasilDaftarPerangkat.Berhasil -> {
                    val viewState = withContext(dispatcherIo) { instance.stateSaatIni() }
                    _state.value = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
                        viewState = viewState,
                        pesanPeringatan = null,
                    )
                    if (aplikasiAktif) {
                        saatAplikasiDibuka()
                    }
                }
                is HasilDaftarPerangkat.BerhasilDenganPeringatan -> {
                    val viewState = withContext(dispatcherIo) { instance.stateSaatIni() }
                    _state.value = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
                        viewState = viewState,
                        pesanPeringatan = hasil.pesanAman,
                    )
                    if (aplikasiAktif && hasil.klienTerpasang) {
                        saatAplikasiDibuka()
                    }
                }
                is HasilDaftarPerangkat.GagalSudahTerdaftar -> {
                    evaluasiDenganPengatur(pengatur, instance)
                }
                is HasilDaftarPerangkat.GagalSedangBerjalan -> {
                    _state.update { sekarang ->
                        if (sekarang is UiKasirState.DaftarPerangkat) {
                            sekarang.copy(sedangMendaftar = false, pesanInfo = hasil.pesanAman)
                        } else {
                            sekarang
                        }
                    }
                }
                is HasilDaftarPerangkat.GagalBolehUlangQr -> {
                    _state.update { sekarang ->
                        if (sekarang is UiKasirState.DaftarPerangkat) {
                            sekarang.copy(
                                sedangMendaftar = false,
                                pesanError = hasil.pesanAman,
                                pesanInfo = "Kode yang sama masih boleh dicoba lagi.",
                            )
                        } else {
                            sekarang
                        }
                    }
                }
                is HasilDaftarPerangkat.GagalMintaKodeBaru -> {
                    _state.value = UiKasirState.PulihkanMintaKodeBaru(
                        pesanAman = hasil.pesanAman,
                        bolehKembaliKePilihanAwal = isDebugBuild,
                    )
                }
            }
        }
    }

    /** Mengevaluasi ulang status pendaftaran/sinkron saat pengguna menekan "Coba lagi". */
    fun cobaEvaluasiUlang() {
        val pengatur = pengaturDaftar ?: return
        val instance = mesin ?: return
        viewModelScope.launch {
            evaluasiDenganPengatur(pengatur, instance)
        }
    }

    /** Mengubah kolom input pemulihan alamat toko (`initialSyncDone == false`). */
    fun perbaruiInputUrlPulih(teks: String) {
        _state.update { sekarang ->
            if (sekarang is UiKasirState.ErrorStatusAtauUrlHilang && !sekarang.sedangMemproses) {
                sekarang.copy(inputUrl = teks, pesanError = null)
            } else {
                sekarang
            }
        }
    }

    /** Memvalidasi alamat toko pemulihan lalu membuka dialog konfirmasi (syarat #1 PR-4). */
    fun ajukanKonfirmasiUrlPulih() {
        val saatIni = _state.value as? UiKasirState.ErrorStatusAtauUrlHilang ?: return
        if (!saatIni.deviceRegistered || saatIni.initialSyncDone || saatIni.sedangMemproses) return
        val hasilValid = try {
            Result.success(KlienSinkronHttps.validasiBaseUrlHttps(saatIni.inputUrl))
        } catch (_: IllegalArgumentException) {
            Result.failure(IllegalArgumentException("Alamat pusat Ata belum benar. Pastikan diawali https://."))
        }
        hasilValid.onSuccess { urlValid ->
            _state.value = saatIni.copy(calonUrlPulih = urlValid, pesanError = null)
        }.onFailure { err ->
            _state.value = saatIni.copy(pesanError = err.message, calonUrlPulih = null)
        }
    }

    fun batalKonfirmasiUrlPulih() {
        _state.update { sekarang ->
            if (sekarang is UiKasirState.ErrorStatusAtauUrlHilang && !sekarang.sedangMemproses) {
                sekarang.copy(calonUrlPulih = null)
            } else {
                sekarang
            }
        }
    }

    /** Menyimpan URL server baru sesudah konfirmasi pengguna (`initialSyncDone == false`). */
    fun konfirmasiPulihkanUrlServer() {
        val saatIni = _state.value as? UiKasirState.ErrorStatusAtauUrlHilang ?: return
        val url = saatIni.calonUrlPulih ?: return
        val pengatur = pengaturDaftar ?: return
        val instance = mesin ?: return
        if (saatIni.sedangMemproses) return

        _state.value = saatIni.copy(calonUrlPulih = null, sedangMemproses = true, pesanError = null)
        viewModelScope.launch {
            val hasil = withContext(dispatcherDaftar) {
                pengatur.pulihkanUrlServerTerdaftar(url)
            }
            when (hasil) {
                is HasilPulihkanUrlServer.Berhasil -> {
                    val viewState = withContext(dispatcherIo) { instance.stateSaatIni() }
                    _state.value = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
                        viewState = viewState,
                        pesanPeringatan = null,
                    )
                    if (aplikasiAktif) {
                        saatAplikasiDibuka()
                    }
                }
                is HasilPulihkanUrlServer.Gagal -> {
                    _state.update { sekarang ->
                        if (sekarang is UiKasirState.ErrorStatusAtauUrlHilang) {
                            sekarang.copy(
                                sedangMemproses = false,
                                pesanError = hasil.pesanAman,
                            )
                        } else {
                            sekarang
                        }
                    }
                }
            }
        }
    }

    /** Mengatur ulang status rusak hanya jika perangkat belum terdaftar di `ata_toko.db`. */
    fun resetStatusRusak() {
        val saatIni = _state.value as? UiKasirState.ErrorStatusAtauUrlHilang ?: return
        if (saatIni.deviceRegistered || saatIni.sedangMemproses) return
        val pengatur = pengaturDaftar ?: return
        _state.value = saatIni.copy(sedangMemproses = true, pesanError = null)
        viewModelScope.launch {
            val berhasil = withContext(dispatcherDaftar) {
                pengatur.resetStatusRusakBelumTerdaftar()
            }
            if (berhasil) {
                _state.value = UiKasirState.DaftarPerangkat(
                    pesanInfo = "Status lokal direset. Bila sebelumnya sempat mendaftar, gunakan kode daftar baru dari admin.",
                    bolehKembaliKePilihanAwal = isDebugBuild,
                )
            } else {
                _state.update { sekarang ->
                    if (sekarang is UiKasirState.ErrorStatusAtauUrlHilang) {
                        sekarang.copy(
                            sedangMemproses = false,
                            pesanError = "Gagal mengatur ulang status lokal. Periksa penyimpanan HP lalu coba lagi.",
                        )
                    } else {
                        sekarang
                    }
                }
            }
        }
    }

    /** Mengarahkan pengguna dari layar pemulihan `"mendaftar"` kembali ke layar pindai QR baru. */
    fun bukaDaftarDenganKodeBaru() {
        val saatIni = _state.value as? UiKasirState.PulihkanMintaKodeBaru ?: return
        _state.value = UiKasirState.DaftarPerangkat(
            pesanInfo = "Gunakan kode daftar baru dari admin.",
            bolehKembaliKePilihanAwal = saatIni.bolehKembaliKePilihanAwal,
        )
    }

    private fun terjemahkanErrorInisialisasi(err: Throwable): String = when (err) {
        is KunciDbError -> PengaturStateLayarKasir.PESAN_DATA_BELUM_DIBUKA_AMAN
        is FfiUiException -> terjemahkanError(err)
        else -> "Aplikasi belum dapat membuka data di HP dengan aman."
    }

    private val penjagaSimpanBarang = PenjagaSimpanGanda()

    /**
     * Memasang pengirim & pengunduh HTTPS untuk perangkat terdaftar (dipanggil oleh alur `4.2b.5`).
     *
     * Sengaja DITOLAK pada Mode Latihan atau bila perangkat belum terdaftar agar data latihan
     * tidak pernah terkirim ke server toko.
     */
    fun pasangKlienSinkron(klien: KlienSinkronHttps) {
        val instance = mesin ?: return
        val pengendali = pengendaliSinkron ?: return
        val sudahDaftar = try {
            instance.stateSaatIni().sync.deviceRegistered
        } catch (_: Throwable) {
            false
        }
        if (!PengaturBarangSatuan.bolehPasangKlienSinkron(sedangModeLatihan, sudahDaftar)) {
            return
        }
        executorSinkron.execute {
            try {
                instance.pasangPengirimSinkron(klien.sebagaiFfiPengirim())
                instance.pasangPengunduhSinkron(klien)
                pengendali.tandaiKlienTerpasang(true)
                if (!pengendali.aplikasiAktif) {
                    instance.jedaUnduh()
                } else {
                    pengendali.saatKlienSiapDiDepan()
                }
            } catch (_: Throwable) {
                // Jangan menjatuhkan aplikasi bila pemasangan klien gagal.
            }
        }
    }

    /** Memuat seluruh barang beserta daftar satuannya langsung dari SQLite lokal. */
    fun muatBarangDenganSatuan(onSelesai: (List<FfiBarangDenganSatuanView>) -> Unit) {
        val instance = mesin ?: run {
            onSelesai(emptyList())
            return
        }
        viewModelScope.launch {
            val hasil = withContext(dispatcherIo) {
                try {
                    instance.daftarBarangDenganSatuan()
                } catch (_: Throwable) {
                    emptyList()
                }
            }
            onSelesai(hasil)
        }
    }

    /** Menyimpan barang baru + satuan (`PRODUCT_CREATE = 23`) dengan penjaga ketuk ganda. */
    fun simpanBarangBaruKeDb(
        barang: BarangLatihan,
        onSelesai: (Result<FfiBarangDenganSatuanView>) -> Unit,
    ) {
        val instance = mesin ?: run {
            onSelesai(Result.failure(IllegalStateException("Database belum siap.")))
            return
        }
        if (!penjagaSimpanBarang.mulai()) {
            return
        }
        viewModelScope.launch {
            val hasil = withContext(dispatcherIo) {
                try {
                    val st = instance.stateSaatIni()
                    val actorId = st.cashier?.userId ?: st.users.firstOrNull()?.userId
                        ?: return@withContext Result.failure<FfiBarangDenganSatuanView>(
                            IllegalStateException("Pilih pengguna terlebih dahulu sebelum menyimpan barang."),
                        )
                    val productId = PengaturBarangSatuan.uuidKe16Byte()
                    val commandId = PengaturBarangSatuan.uuidKe16Byte()
                    val isiUtuhList = barang.satuanList.map { it.isiDasar }
                    val units = barang.satuanList.map { s ->
                        FfiSatuanInput(
                            unitId = PengaturBarangSatuan.uuidKe16Byte(),
                            unitName = s.nama,
                            conversionMilli = 0L,
                            barcode = s.barcode.ifBlank { null },
                            sellPriceRp = s.hargaJualRp,
                            isBase = s.adalahDasar,
                            active = true,
                            allowFraction = s.bolehPecahan,
                        )
                    }
                    val input = FfiBarangBaruInput(
                        commandId = commandId,
                        actorUserId = actorId,
                        productId = productId,
                        sku = barang.kode,
                        name = barang.nama,
                        barcodes = emptyList(),
                        ownershipKind = if (barang.barangTitipan) "titipan" else "milik_sendiri",
                        primaryLocation = barang.rakUtama,
                        backupLocation = barang.rakCadangan,
                        trackExpiry = barang.pantauKedaluwarsa,
                        expiryAlertDays = barang.pengingatHari,
                        maxShrinkBps = null,
                        minStockMilli = 0L,
                        occurredAtMs = System.currentTimeMillis(),
                        businessDate = tanggalBisnisHariIni(),
                        catalogVersion = VERSI_KATALOG_AWAL,
                        units = units,
                    )
                    instance.simpanBarangBaruIsiUtuh(input, isiUtuhList)
                    val terbaru = instance.daftarBarangDenganSatuan()
                        .firstOrNull { it.productId.contentEquals(productId) }
                        ?: return@withContext Result.failure<FfiBarangDenganSatuanView>(
                            IllegalStateException("Barang tersimpan tetapi gagal dibaca ulang."),
                        )
                    Result.success(terbaru)
                } catch (e: FfiUiException) {
                    Result.failure(
                        IllegalStateException(
                            PengaturBarangSatuan.terjemahkanErrorSatuan(
                                (e as? FfiUiException.Kode)?.detail ?: e.message,
                            ),
                        ),
                    )
                } catch (e: Throwable) {
                    Result.failure(IllegalStateException(PengaturBarangSatuan.terjemahkanErrorSatuan(e.message)))
                } finally {
                    penjagaSimpanBarang.selesai()
                }
            }
            onSelesai(hasil)
        }
    }

    /** Menambah baris jual bersatuan/nominal ke keranjang; harga & isi selalu dibaca di `ata-core`. */
    fun tambahBarisJualSatuanKeDb(
        productId: ByteArray,
        unitId: ByteArray,
        qtyMilli: Long?,
        nominalRp: Long?,
        onSelesai: (Result<FfiHasilTambahBarisSatuan>) -> Unit,
    ) {
        val instance = mesin ?: run {
            onSelesai(Result.failure(IllegalStateException("Database belum siap.")))
            return
        }
        viewModelScope.launch {
            val hasil = withContext(dispatcherIo) {
                try {
                    var st = instance.stateSaatIni()
                    val cart = st.cart ?: run {
                        st = instance.buatKeranjangSatuan(
                            PengaturBarangSatuan.uuidKe16Byte(),
                            PengaturBarangSatuan.uuidKe16Byte(),
                        )
                        st.cart ?: return@withContext Result.failure<FfiHasilTambahBarisSatuan>(
                            IllegalStateException("Gagal membuat keranjang baru."),
                        )
                    }
                    val res = instance.tambahBarisJualSatuan(
                        FfiTambahBarisSatuanInput(
                            cartId = cart.cartId,
                            expectedRevision = cart.revision,
                            productId = productId,
                            unitId = unitId,
                            qtyMilli = qtyMilli,
                            nominalTerkunciRp = nominalRp,
                            sekarangMs = System.currentTimeMillis(),
                        ),
                    )
                    Result.success(res)
                } catch (e: FfiUiException) {
                    Result.failure(
                        IllegalStateException(
                            PengaturBarangSatuan.terjemahkanErrorSatuan(
                                (e as? FfiUiException.Kode)?.detail ?: e.message,
                            ),
                        ),
                    )
                } catch (e: Throwable) {
                    Result.failure(IllegalStateException(PengaturBarangSatuan.terjemahkanErrorSatuan(e.message)))
                }
            }
            onSelesai(hasil)
        }
    }

    private fun tanggalBisnisHariIni(): UInt {
        val tgl = java.time.LocalDate.now(ZoneId.of("Asia/Jakarta"))
        return (tgl.year * 10_000 + tgl.monthValue * 100 + tgl.dayOfMonth).toUInt()
    }

    /** Dipanggil dari `MainActivity.onStart()` untuk melanjutkan unduh langsung & menyalakan pemicu 30 detik. */
    fun saatAplikasiDibuka() {
        aplikasiAktif = true
        pengendaliSinkron?.saatAplikasiDibuka()
    }

    /** Dipanggil dari `MainActivity.onStop()` untuk menghentikan pemicu 30 detik & menjeda unduh langsung. */
    fun saatAplikasiDiLatar() {
        aplikasiAktif = false
        pengendaliSinkron?.saatAplikasiDiLatar()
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

        hasil.onSuccess { viewState ->
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = true,
                    tambahTokenPin = true,
                )
            }
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal memverifikasi PIN."
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = null,
                    pesanError = pesan,
                    matikanSibuk = true,
                    tambahTokenPin = true,
                )
            }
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
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal membuka sesi kasir."
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = null,
                    pesanError = pesan,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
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
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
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
                _state.update { sekarang ->
                    PengaturStateLayarKasir.terapkanHasilAksi(
                        sekarang = sekarang,
                        viewState = viewState,
                        pesanError = null,
                        matikanSibuk = true,
                        tambahTokenPin = false,
                    )
                }
            }.onFailure { err ->
                val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal mencari barang."
                _state.update { sekarang ->
                    PengaturStateLayarKasir.terapkanHasilAksi(
                        sekarang = sekarang,
                        viewState = null,
                        pesanError = pesan,
                        matikanSibuk = true,
                        tambahTokenPin = false,
                    )
                }
            }
            return false
        }

        val pesan = if (errScan is FfiUiException) terjemahkanError(errScan) else "Gagal memindai barcode."
        _state.update { sekarang ->
            PengaturStateLayarKasir.terapkanHasilAksi(
                sekarang = sekarang,
                viewState = null,
                pesanError = pesan,
                matikanSibuk = true,
                tambahTokenPin = false,
            )
        }
        return false
    }

    suspend fun cariProduk(query: String, page: UInt) {
        if (_state.value !is UiKasirState.Siap) return
        val instance = mesin ?: return
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(instance.dispatch(FfiAction.Search(query = query, page = page)))
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }
        hasil.onSuccess { viewState ->
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = false,
                    tambahTokenPin = false,
                )
            }
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else "Gagal mencari barang."
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = null,
                    pesanError = pesan,
                    matikanSibuk = false,
                    tambahTokenPin = false,
                )
            }
        }
    }

    /**
     * Menghitung pratinjau jual satuan langsung dari database di `ata-core` (tanpa kirim harga/isi).
     * Dijalankan di `dispatcherIo` agar tidak pernah membaca database di main thread.
     */
    suspend fun pratinjauJualSatuan(
        productId: ByteArray,
        unitId: ByteArray,
        mode: ModeJualSatuan,
        teksInput: String,
    ): uniffi.ata_ffi.FfiPratinjauJualSatuan? = withContext(dispatcherIo) {
        val instance = mesin ?: return@withContext null
        try {
            instance.pratinjauJualSatuan(
                productId = productId,
                unitId = unitId,
                mode = mode.name,
                teksInput = teksInput,
                sekarangMs = System.currentTimeMillis(),
            )
        } catch (_: Throwable) {
            null
        }
    }

    suspend fun tambahProduk(productId: ByteArray) {
        kirimBlokMesin("Gagal menambahkan barang ke keranjang.") { instance ->
            instance.tambahSatuProduk(productId)
        }
    }

    suspend fun langkahJumlahBaris(lineNo: Long, revision: Long, tambah: Boolean) {
        kirimBlokMesin("Gagal mengubah jumlah barang.") { instance ->
            instance.langkahJumlahBaris(lineNo = lineNo, revision = revision, tambah = tambah)
        }
    }

    private suspend fun kirimBlokMesin(
        pesanGagalDefault: String,
        blok: (uniffi.ata_ffi.FfiMesinKasir) -> FfiViewState,
    ) {
        val saatIni = _state.value as? UiKasirState.Siap ?: return
        val instance = mesin ?: return
        if (saatIni.sibuk) return

        _state.value = saatIni.copy(sibuk = true, pesanError = null)
        val hasil = withContext(dispatcherIo) {
            try {
                Result.success(blok(instance))
            } catch (e: FfiUiException) {
                Result.failure(e)
            }
        }
        hasil.onSuccess { viewState ->
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else pesanGagalDefault
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = null,
                    pesanError = pesan,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
        }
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
            "Gagal membuka layar Status kirim data.",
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
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = viewState,
                    pesanError = null,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
        }.onFailure { err ->
            val pesan = if (err is FfiUiException) terjemahkanError(err) else pesanGagalDefault
            _state.update { sekarang ->
                PengaturStateLayarKasir.terapkanHasilAksi(
                    sekarang = sekarang,
                    viewState = null,
                    pesanError = pesan,
                    matikanSibuk = true,
                    tambahTokenPin = false,
                )
            }
        }
    }

    override fun onCleared() {
        aplikasiAktif = false
        pengendaliSinkron?.saatAplikasiDiLatar()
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
        if (instance != null) {
            try {
                // Non-blocking: hanya memberi sinyal berhenti; jangan panggil close()/destroy() di main thread.
                instance.mintaBerhenti()
            } catch (_: Throwable) {
                // Abaikan error saat pelepasan ViewModel.
            }
        }
        executorSinkron.shutdownNow()
        executorDaftar.shutdown()
        executorIo.shutdown()
        super.onCleared()
    }

    companion object {
        private const val VERSI_KATALOG_AWAL: ULong = 1uL
        private const val INTERVAL_SINKRON_BERKALA_MS: Long = 30_000L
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
                FfiUiErrorCode.PRODUCT_INACTIVE -> {
                    val detail = err.detail.orEmpty()
                    if (detail.contains("satuan", ignoreCase = true)) {
                        PengaturBarangSatuan.terjemahkanErrorSatuan(detail)
                    } else {
                        "Barang sedang tidak aktif."
                    }
                }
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
