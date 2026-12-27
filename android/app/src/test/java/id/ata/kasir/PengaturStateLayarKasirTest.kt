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
        )
        assertTrue(hasilBelum is UiKasirState.MenyiapkanDataToko)

        // Callback yang membawa initialSyncDone == true memindahkan MenyiapkanDataToko ke Siap.
        val sesudahCallback = PengaturStateLayarKasir.saatStateMesinBerubah(
            sekarang = hasilBelum,
            viewState = viewStateSudahSiap,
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
}
