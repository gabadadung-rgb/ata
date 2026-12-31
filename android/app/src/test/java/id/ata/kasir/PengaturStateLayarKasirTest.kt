package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiSearchView
import uniffi.ata_ffi.FfiSyncView
import uniffi.ata_ffi.FfiViewState

class PengaturStateLayarKasirTest {
    private fun buatViewState(
        screen: FfiScreen = FfiScreen.MASUK,
        deviceRegistered: Boolean = true,
        initialSyncDone: Boolean = true,
    ): FfiViewState = FfiViewState(
        versiKontrak = 1u,
        screen = screen,
        storeCode = "T01",
        deviceCode = "KSR-01",
        users = emptyList(),
        cashier = null,
        session = null,
        lastClose = null,
        cart = null,
        heldCarts = emptyList(),
        priceChanges = emptyList(),
        openCartCount = 0uL,
        payment = null,
        search = FfiSearchView(
            query = "",
            page = 0u,
            pageSize = 20u,
            hasNext = false,
            items = emptyList(),
        ),
        sync = FfiSyncView(
            online = false,
            connected = false,
            sentSeq = 0uL,
            durableSeq = 0uL,
            unsentCount = 0uL,
            undurableCount = 0uL,
            lastSyncAtMs = null,
            heldStatus = null,
            lastErrorCode = null,
            deviceRegistered = deviceRegistered,
            initialSyncDone = initialSyncDone,
            downlinkInProgress = false,
            downlinkLastAtMs = null,
            downlinkLastErrorCode = null,
            downlinkPagesDone = 0uL,
            downlinkChangesDone = 0uL,
            downlinkResyncing = false,
            downlinkUpdateRequired = false,
            connectionLabel = if (!deviceRegistered) {
                "Belum terhubung ke pusat Ata"
            } else {
                "Menunggu kirim data pertama"
            },
            connectionPositive = false,
            heldMessage = null,
            showConnectionErrorHint = false,
            downlinkStatusLabel = when {
                !deviceRegistered -> "Menunggu pendaftaran perangkat"
                !initialSyncDone -> "Menyiapkan data toko..."
                else -> "Menunggu pembaruan otomatis"
            },
            downlinkBannerMessage = null,
        ),
        alerts = emptyList(),
        printQueue = emptyList(),
    )

    @Test
    fun sinkron_berhenti_tetap_ada_sesudah_login_logout_dan_aksi_lain() {
        val awal = UiKasirState.Siap(
            viewState = buatViewState(screen = FfiScreen.MASUK),
            sinkronBerhenti = true,
            bolehKembaliKePilihanAwal = false,
        )

        val sesudahLogin = PengaturStateLayarKasir.saatAksiSelesai(
            sekarang = awal,
            viewState = buatViewState(screen = FfiScreen.BUKA_KASIR),
            sibuk = false,
            pesanError = null,
            tambahTokenPin = true,
        )
        assertTrue(sesudahLogin.sinkronBerhenti)
        assertEquals(1L, sesudahLogin.tokenBersihkanPin)

        val sesudahLoginGagal = PengaturStateLayarKasir.saatAksiSelesai(
            sekarang = sesudahLogin,
            viewState = sesudahLogin.viewState,
            sibuk = false,
            pesanError = "PIN salah.",
            tambahTokenPin = true,
        )
        assertTrue(sesudahLoginGagal.sinkronBerhenti)
        assertEquals("PIN salah.", sesudahLoginGagal.pesanError)
        assertEquals(2L, sesudahLoginGagal.tokenBersihkanPin)

        val sesudahAksiJual = PengaturStateLayarKasir.saatAksiSelesai(
            sekarang = sesudahLoginGagal,
            viewState = buatViewState(screen = FfiScreen.JUAL),
            sibuk = false,
            pesanError = null,
            tambahTokenPin = false,
        )
        assertTrue(sesudahAksiJual.sinkronBerhenti)

        val sesudahLogout = PengaturStateLayarKasir.saatAksiSelesai(
            sekarang = sesudahAksiJual,
            viewState = buatViewState(screen = FfiScreen.MASUK),
            sibuk = false,
            pesanError = null,
            tambahTokenPin = false,
        )
        assertTrue(sesudahLogout.sinkronBerhenti)
    }

    @Test
    fun menyiapkan_data_toko_langsung_ke_siap_jika_initial_sync_done_sudah_true() {
        val viewStateSudahSiap = buatViewState(
            screen = FfiScreen.MASUK,
            deviceRegistered = true,
            initialSyncDone = true,
        )
        val hasil = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
            viewState = viewStateSudahSiap,
            pesanPeringatan = "peringatan opsional",
            cekKeluarMenyiapkan = { it },
        )
        assertTrue("Jika initialSyncDone == true wajib langsung ke Siap", hasil is UiKasirState.Siap)

        val viewStateBelumSiap = buatViewState(
            screen = FfiScreen.MASUK,
            deviceRegistered = true,
            initialSyncDone = false,
        )
        val hasilBelum = PengaturStateLayarKasir.siapkanDataTokoAtauSiap(
            viewState = viewStateBelumSiap,
            pesanPeringatan = null,
            cekKeluarMenyiapkan = { it },
        )
        assertTrue(hasilBelum is UiKasirState.MenyiapkanDataToko)

        // Callback yang membawa initialSyncDone == true memindahkan MenyiapkanDataToko ke Siap.
        val sesudahCallback = PengaturStateLayarKasir.saatStateMesinBerubah(
            sekarang = hasilBelum,
            viewState = viewStateSudahSiap,
            cekKeluarMenyiapkan = { it },
        )
        assertTrue(sesudahCallback is UiKasirState.Siap)
    }

    @Test
    fun mode_contoh_debug_boleh_kembali_ke_pilihan_awal_sedangkan_terdaftar_dan_release_tidak() {
        assertTrue(
            PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                isDebugBuild = true,
                modeContoh = true,
                deviceRegistered = false,
            ),
        )
        assertTrue(
            PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                isDebugBuild = true,
                modeContoh = false,
                deviceRegistered = false,
            ),
        )
        assertFalse(
            PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                isDebugBuild = true,
                modeContoh = false,
                deviceRegistered = true,
            ),
        )
        assertFalse(
            PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
                isDebugBuild = false,
                modeContoh = true,
                deviceRegistered = false,
            ),
        )
    }

    @Test
    fun callback_mesin_tidak_menimpa_layar_pendaftaran_atau_pemulihan_dan_menjaga_flag_siap() {
        val stateDaftar = UiKasirState.DaftarPerangkat(bolehKembaliKePilihanAwal = true)
        assertEquals(
            stateDaftar,
            PengaturStateLayarKasir.saatStateMesinBerubah(stateDaftar, buatViewState()),
        )

        val stateSiap = UiKasirState.Siap(
            viewState = buatViewState(screen = FfiScreen.MASUK),
            sinkronBerhenti = true,
            bolehKembaliKePilihanAwal = true,
        )
        val sesudah = PengaturStateLayarKasir.saatStateMesinBerubah(
            stateSiap,
            buatViewState(screen = FfiScreen.JUAL),
        ) as UiKasirState.Siap
        assertTrue(sesudah.sinkronBerhenti)
        assertTrue(sesudah.bolehKembaliKePilihanAwal)
    }

    @Test
    fun terapkan_hasil_aksi_memakai_layar_terbaru_dan_menjaga_sinkron_berhenti() {
        val stateTerbaru = UiKasirState.Siap(
            viewState = buatViewState(screen = FfiScreen.MASUK),
            sibuk = true,
            pesanError = "error lama",
            tokenBersihkanPin = 3L,
            sinkronBerhenti = true,
            bolehKembaliKePilihanAwal = true,
        )

        val sesudah = PengaturStateLayarKasir.terapkanHasilAksi(
            sekarang = stateTerbaru,
            viewState = buatViewState(screen = FfiScreen.BUKA_KASIR),
            pesanError = null,
            matikanSibuk = true,
            tambahTokenPin = true,
        ) as UiKasirState.Siap

        assertEquals(FfiScreen.BUKA_KASIR, sesudah.viewState.screen)
        assertFalse(sesudah.sibuk)
        assertEquals(null, sesudah.pesanError)
        assertEquals(4L, sesudah.tokenBersihkanPin)
        assertTrue(sesudah.sinkronBerhenti)
        assertTrue(sesudah.bolehKembaliKePilihanAwal)
    }

    @Test
    fun terapkan_hasil_aksi_gagal_mempertahankan_view_state_terbaru_dan_mengisi_pesan_error() {
        val viewStateTerbaru = buatViewState(screen = FfiScreen.JUAL)
        val stateTerbaru = UiKasirState.Siap(
            viewState = viewStateTerbaru,
            sibuk = true,
            pesanError = null,
            tokenBersihkanPin = 1L,
            sinkronBerhenti = true,
        )

        val sesudah = PengaturStateLayarKasir.terapkanHasilAksi(
            sekarang = stateTerbaru,
            viewState = null,
            pesanError = "PIN salah.",
            matikanSibuk = true,
            tambahTokenPin = true,
        ) as UiKasirState.Siap

        assertEquals(FfiScreen.JUAL, sesudah.viewState.screen)
        assertFalse(sesudah.sibuk)
        assertEquals("PIN salah.", sesudah.pesanError)
        assertEquals(2L, sesudah.tokenBersihkanPin)
        assertTrue(sesudah.sinkronBerhenti)
    }

    @Test
    fun terapkan_hasil_aksi_pencarian_tidak_mematikan_sibuk_milik_aksi_lain() {
        val stateTerbaru = UiKasirState.Siap(
            viewState = buatViewState(screen = FfiScreen.JUAL),
            sibuk = true,
            pesanError = null,
            sinkronBerhenti = true,
        )

        val sesudahCari = PengaturStateLayarKasir.terapkanHasilAksi(
            sekarang = stateTerbaru,
            viewState = buatViewState(screen = FfiScreen.JUAL),
            pesanError = null,
            matikanSibuk = false,
            tambahTokenPin = false,
        ) as UiKasirState.Siap

        assertTrue("Pencarian tidak boleh mematikan sibuk milik aksi lain", sesudahCari.sibuk)
        assertTrue(sesudahCari.sinkronBerhenti)
    }

    @Test
    fun terapkan_hasil_aksi_diabaikan_bila_layar_sudah_bukan_siap() {
        val bukanSiap = listOf<UiKasirState>(
            UiKasirState.Memuat,
            UiKasirState.PilihanAwal,
            UiKasirState.DaftarPerangkat(),
            UiKasirState.PulihkanMintaKodeBaru("minta kode baru"),
            UiKasirState.GagalFatal("fatal"),
        )
        for (stateLayar in bukanSiap) {
            val sesudah = PengaturStateLayarKasir.terapkanHasilAksi(
                sekarang = stateLayar,
                viewState = buatViewState(screen = FfiScreen.JUAL),
                pesanError = "diabaikan",
                matikanSibuk = true,
                tambahTokenPin = true,
            )
            assertEquals(stateLayar, sesudah)
        }
    }

    @Test
    fun bug_0055_mode_latihan_dengan_device_registered_true_tetap_bisa_keluar_tombol_layar_dan_back_hp() {
        // isi_data_contoh_dev membuat baris device_state sehingga deviceRegistered == true di mode latihan.
        assertTrue(
            "Tombol layar di mode latihan wajib tetap bisa keluar walau deviceRegistered == true",
            PengaturStateLayarKasir.bolehKeluarKePilihanAwal(
                isDebugBuild = true,
                sedangModeLatihan = true,
                deviceRegistered = true,
            ),
        )
        // Simulasi aplikasi ditutup lalu dibuka lagi pada mode latihan:
        // state Siap dibuat ulang dari ModeAplikasi.CONTOH dengan deviceRegistered == true.
        val setelahBukaUlang = PengaturStateLayarKasir.bolehKembaliKePilihanAwal(
            isDebugBuild = true,
            modeContoh = true,
            deviceRegistered = true,
        )
        assertTrue("Sesudah dibuka ulang di mode latihan, tetap boleh keluar ke Pilihan Awal", setelahBukaUlang)

        // Tombol Kembali HP pada layar utama (MASUK, BUKA_KASIR, JUAL) di mode latihan harus kembali ke Pilihan Awal.
        for (layarUtama in listOf(FfiScreen.MASUK, FfiScreen.BUKA_KASIR, FfiScreen.JUAL)) {
            assertTrue(
                "Tombol Kembali HP di layar $layarUtama mode latihan wajib kembali ke Pilihan Awal",
                PengaturStateLayarKasir.tombolKembaliHpKePilihanAwal(
                    screen = layarUtama,
                    bolehKembaliKePilihanAwal = setelahBukaUlang,
                    cekTombolKembali = { layar, boleh ->
                        boleh && (layar == FfiScreen.MASUK || layar == FfiScreen.BUKA_KASIR || layar == FfiScreen.JUAL)
                    },
                ),
            )
        }

        // Mode toko yang sudah terdaftar TIDAK boleh keluar ke Pilihan Awal.
        assertFalse(
            "Mode toko yang sudah terdaftar wajib tetap dilarang keluar",
            PengaturStateLayarKasir.bolehKeluarKePilihanAwal(
                isDebugBuild = true,
                sedangModeLatihan = false,
                deviceRegistered = true,
            ),
        )
        assertFalse(
            "Release build tidak boleh keluar ke Pilihan Awal",
            PengaturStateLayarKasir.bolehKeluarKePilihanAwal(
                isDebugBuild = false,
                sedangModeLatihan = true,
                deviceRegistered = true,
            ),
        )
    }

    @Test
    fun bug_0056_pesan_error_kode_pendaftaran_selalu_bahasa_sehari_hari() {
        val pesan = PengaturStateLayarKasir.PESAN_KODE_TIDAK_DIKENALI
        assertEquals("Kode tidak dikenali. Minta kode baru.", pesan)
        for (kataTeknis in listOf("JSON", "json", "tenant_id", "UUID", "uuid", "field", "ata.db", "ata_toko", "HTTPS")) {
            assertFalse("Pesan tidak boleh memuat '$kataTeknis'", pesan.contains(kataTeknis))
        }
    }

    @Test
    fun bug_0056_teks_layar_lain_juga_tanpa_istilah_teknis() {
        val semuaTeks = listOf(
            PengaturStateLayarKasir.LABEL_STATUS_KIRIM_DATA,
            PengaturStateLayarKasir.PESAN_PENGIRIMAN_BERHENTI,
            PengaturStateLayarKasir.PESAN_DATA_BELUM_DIBUKA_AMAN,
        )
        val terlarang = listOf(
            "Ata Core",
            "ata-core",
            "database",
            "server",
            "sinkron",
            "tersinkron",
            "perintah",
            "QR",
            "Versi inti",
            "Keystore",
        )
        for (teks in semuaTeks) {
            for (kata in terlarang) {
                assertFalse(
                    "Teks '$teks' tidak boleh mengandung '$kata'",
                    teks.contains(kata, ignoreCase = true),
                )
            }
        }
    }
}
