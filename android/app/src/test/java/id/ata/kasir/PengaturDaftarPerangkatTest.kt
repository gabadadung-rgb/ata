package id.ata.kasir

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ata_ffi.FfiIdentitasPerangkatBaru

class PengaturDaftarPerangkatTest {
    private val tenantId = "01940000-0000-7000-8000-000000000001"
    private val tenantBytes = KlienSinkronHttps.parseUuidKeBytes(tenantId)!!
    private val code = "0123456789abcdef0123456789abcdef"
    private val qr = DataQrDaftar(
        versi = 1,
        serverUrl = "https://toko.contoh.id",
        tenantId = tenantId,
        tenantIdBytes = tenantBytes,
        enrollmentCode = code,
    )
    private val balasanValid = BalasanDaftarPerangkat(
        deviceId = "01940000-0000-7000-8000-000000000002",
        storeId = "01940000-0000-7000-8000-000000000003",
        storeCode = "T01",
        deviceCode = "KSR-01",
        status = StatusPerangkat.ACTIVE,
    )

    private class FakeSeedStore(val jejak: MutableList<String>) : PenyimpanSeedEd25519 {
        var seedTerakhir: ByteArray? = null
        override fun buatDanSimpanSeedBaru(): ByteArray {
            jejak.add("simpan_seed")
            val arr = ByteArray(32) { (it + 1).toByte() }
            seedTerakhir = arr
            return arr
        }

        override fun bacaSeed(): ByteArray? = seedTerakhir?.copyOf()
    }

    private class FakeStatusStore(
        val jejak: MutableList<String>,
        var status: StatusDaftar = StatusDaftar.BELUM,
        var serverUrl: String? = null,
        var mode: ModeAplikasi = ModeAplikasi.BELUM_DIPILIH,
    ) : PenyimpanStatusDaftar {
        override fun muat(): DataStatusDaftar = DataStatusDaftar(
            modeAktif = mode,
            serverUrl = serverUrl,
            statusDaftar = status,
        )

        override fun simpanStatus(statusBaru: StatusDaftar, urlBaru: String?, modeBaru: ModeAplikasi?) {
            jejak.add("status:${statusBaru.nilai}")
            status = statusBaru
            if (urlBaru != null) serverUrl = urlBaru
            if (modeBaru != null) mode = modeBaru
        }
    }

    private class FakeBukti(
        val jejak: MutableList<String>,
        val error: Throwable? = null,
    ) : PembuatBuktiDaftar {
        override fun buatBukti(
            seed: ByteArray,
            tenantId: ByteArray,
            enrollmentCode: String,
        ): BuktiDaftarEd25519 {
            jejak.add("buat_bukti")
            if (error != null) throw error
            return BuktiDaftarEd25519(
                publicKey = ByteArray(32) { 0x11 },
                proofSignature = ByteArray(64) { 0x22 },
            )
        }
    }

    private class FakeKlien(
        val jejak: MutableList<String>,
        val hasil: () -> BalasanDaftarPerangkat,
    ) : KlienDaftarPerangkat {
        override fun daftarPerangkat(
            serverUrl: String,
            tenantId: String,
            enrollmentCode: String,
            publicKey: ByteArray,
            proofSignature: ByteArray,
        ): BalasanDaftarPerangkat {
            jejak.add("enroll")
            return hasil()
        }
    }

    private class FakeDb(
        val jejak: MutableList<String>,
        var errorSimpan: Throwable? = null,
        var deviceRegistered: Boolean = false,
        var initialSyncDone: Boolean = false,
    ) : PenyimpanIdentitasDb {
        var identitasTersimpan: FfiIdentitasPerangkatBaru? = null
        override fun simpanIdentitasPerangkat(identitas: FfiIdentitasPerangkatBaru) {
            jejak.add("simpan_identitas")
            errorSimpan?.let { throw it }
            identitasTersimpan = identitas
            deviceRegistered = true
        }

        override fun statusPerangkat(): Pair<Boolean, Boolean> = deviceRegistered to initialSyncDone
    }

    private class FakePemasang(val jejak: MutableList<String>) : PemasangKlienSinkron {
        var urlDipasang: String? = null
        override fun pasang(serverUrl: String) {
            jejak.add("pasang_klien:$serverUrl")
            urlDipasang = serverUrl
        }
    }

    @Test
    fun urutan_sukses_tahan_mati_mendadak_dan_seed_di_nolkan() {
        val jejak = mutableListOf<String>()
        val seedStore = FakeSeedStore(jejak)
        val statusStore = FakeStatusStore(jejak)
        val bukti = FakeBukti(jejak)
        val klien = FakeKlien(jejak) { balasanValid }
        val db = FakeDb(jejak)
        val pemasang = FakePemasang(jejak)

        val pengatur = PengaturDaftarPerangkat(seedStore, statusStore, bukti, klien, db, pemasang)
        val hasil = pengatur.daftarkan(qr)

        assertTrue(hasil is HasilDaftarPerangkat.Berhasil)
        assertEquals(
            listOf(
                "simpan_seed",
                "status:mendaftar",
                "buat_bukti",
                "enroll",
                "simpan_identitas",
                "status:terdaftar",
                "pasang_klien:https://toko.contoh.id",
            ),
            jejak,
        )
        assertEquals(StatusDaftar.TERDAFTAR, statusStore.status)
        assertEquals("https://toko.contoh.id", statusStore.serverUrl)
        assertEquals("https://toko.contoh.id", pemasang.urlDipasang)
        assertTrue("seed harus di-nolkan di finally", seedStore.seedTerakhir!!.all { it == 0.toByte() })
    }

    @Test
    fun saat_201_diterima_tetapi_simpan_db_gagal_status_tetap_mendaftar() {
        val jejak = mutableListOf<String>()
        val seedStore = FakeSeedStore(jejak)
        val statusStore = FakeStatusStore(jejak)
        val db = FakeDb(jejak, errorSimpan = IllegalStateException("simulasi gagal simpan DB"))
        val pemasang = FakePemasang(jejak)

        val pengatur = PengaturDaftarPerangkat(
            seedStore,
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            db,
            pemasang,
        )
        val hasil = pengatur.daftarkan(qr)

        assertTrue(hasil is HasilDaftarPerangkat.GagalMintaKodeBaru)
        assertEquals(StatusDaftar.MENDAFTAR, statusStore.status)
        assertNull(pemasang.urlDipasang)
        assertFalse(jejak.contains("status:terdaftar"))
    }

    @Test
    fun seed_tetap_di_nolkan_saat_buat_bukti_melempar_error() {
        val jejak = mutableListOf<String>()
        val seedStore = FakeSeedStore(jejak)
        val statusStore = FakeStatusStore(jejak)
        val pengatur = PengaturDaftarPerangkat(
            seedStore,
            statusStore,
            FakeBukti(jejak, error = IllegalStateException("gagal tanda tangan")),
            FakeKlien(jejak) { balasanValid },
            FakeDb(jejak),
            FakePemasang(jejak),
        )
        val hasil = pengatur.daftarkan(qr)

        assertTrue(hasil is HasilDaftarPerangkat.GagalBolehUlangQr)
        assertEquals(StatusDaftar.BELUM, statusStore.status)
        assertTrue("seed wajib di-nolkan walau exception", seedStore.seedTerakhir!!.all { it == 0.toByte() })
    }

    @Test
    fun error_pasti_belum_terkirim_dan_4xx_kembali_belum_sedangkan_tidak_pasti_tetap_mendaftar() {
        val kasusKembaliBelum = listOf(
            ErrorDaftar.PastiBelumTerkirim("DNS gagal"),
            ErrorDaftar.PermintaanTidakValid("INVALID_ENROLLMENT_REQUEST"),
            ErrorDaftar.BuktiTidakValid("INVALID_PROOF_SIGNATURE"),
            ErrorDaftar.KodeTidakDitemukan("ENROLLMENT_CODE_NOT_FOUND"),
            ErrorDaftar.KodeSudahDipakai("ENROLLMENT_CODE_ALREADY_USED"),
            ErrorDaftar.KonflikPerangkat("DEVICE_CONFLICT"),
            ErrorDaftar.KodeKedaluwarsa("ENROLLMENT_CODE_EXPIRED"),
            ErrorDaftar.KodeDicabut("ENROLLMENT_CODE_REVOKED"),
        )
        for (err in kasusKembaliBelum) {
            val jejak = mutableListOf<String>()
            val statusStore = FakeStatusStore(jejak)
            val pengatur = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                statusStore,
                FakeBukti(jejak),
                FakeKlien(jejak) { throw err },
                FakeDb(jejak),
                FakePemasang(jejak),
            )
            pengatur.daftarkan(qr)
            assertEquals("Error $err wajib kembali ke BELUM", StatusDaftar.BELUM, statusStore.status)
        }

        val kasusTetapMendaftar = listOf(
            ErrorDaftar.TidakPasti("timeout"),
            ErrorDaftar.ServerSementara("HTTP 503", 503),
            ErrorDaftar.BalasanRusak("JSON rusak"),
        )
        for (err in kasusTetapMendaftar) {
            val jejak = mutableListOf<String>()
            val statusStore = FakeStatusStore(jejak)
            val pengatur = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                statusStore,
                FakeBukti(jejak),
                FakeKlien(jejak) { throw err },
                FakeDb(jejak),
                FakePemasang(jejak),
            )
            val hasil = pengatur.daftarkan(qr)
            assertTrue(hasil is HasilDaftarPerangkat.GagalMintaKodeBaru)
            assertEquals("Error $err wajib tetap MENDAFTAR", StatusDaftar.MENDAFTAR, statusStore.status)
        }
    }

    @Test
    fun pemulihan_3_titik_dan_pasang_ulang_klien_saat_terdaftar() {
        // 1) BELUM -> siap daftar.
        val jejak1 = mutableListOf<String>()
        val p1 = PengaturDaftarPerangkat(
            FakeSeedStore(jejak1),
            FakeStatusStore(jejak1, status = StatusDaftar.BELUM),
            FakeBukti(jejak1),
            FakeKlien(jejak1) { balasanValid },
            FakeDb(jejak1, deviceRegistered = false),
            FakePemasang(jejak1),
        )
        assertEquals(KeputusanAwalPendaftaran.TAMPILKAN_DAFTAR, p1.evaluasiSaatDibuka())

        // 2) MENDAFTAR + belum ada device_state -> minta kode baru.
        val jejak2 = mutableListOf<String>()
        val p2 = PengaturDaftarPerangkat(
            FakeSeedStore(jejak2),
            FakeStatusStore(jejak2, status = StatusDaftar.MENDAFTAR, serverUrl = "https://toko.contoh.id"),
            FakeBukti(jejak2),
            FakeKlien(jejak2) { balasanValid },
            FakeDb(jejak2, deviceRegistered = false),
            FakePemasang(jejak2),
        )
        assertEquals(KeputusanAwalPendaftaran.PULIHKAN_MINTA_KODE_BARU, p2.evaluasiSaatDibuka())

        // 3) MENDAFTAR + device_state sudah ada -> naik TERDAFTAR, pasang klien, lanjut siapkan data toko.
        val jejak3 = mutableListOf<String>()
        val status3 = FakeStatusStore(jejak3, status = StatusDaftar.MENDAFTAR, serverUrl = "https://toko.contoh.id")
        val pemasang3 = FakePemasang(jejak3)
        val p3 = PengaturDaftarPerangkat(
            FakeSeedStore(jejak3),
            status3,
            FakeBukti(jejak3),
            FakeKlien(jejak3) { balasanValid },
            FakeDb(jejak3, deviceRegistered = true, initialSyncDone = false),
            pemasang3,
        )
        assertEquals(KeputusanAwalPendaftaran.SIAPKAN_DATA_TOKO, p3.evaluasiSaatDibuka())
        assertEquals(StatusDaftar.TERDAFTAR, status3.status)
        assertEquals("https://toko.contoh.id", pemasang3.urlDipasang)

        // 4) TERDAFTAR + initial_sync_done == true -> pasang klien lagi dari server_url & siap masuk.
        val jejak4 = mutableListOf<String>()
        val pemasang4 = FakePemasang(jejak4)
        val p4 = PengaturDaftarPerangkat(
            FakeSeedStore(jejak4),
            FakeStatusStore(jejak4, status = StatusDaftar.TERDAFTAR, serverUrl = "https://toko.contoh.id"),
            FakeBukti(jejak4),
            FakeKlien(jejak4) { balasanValid },
            FakeDb(jejak4, deviceRegistered = true, initialSyncDone = true),
            pemasang4,
        )
        assertEquals(KeputusanAwalPendaftaran.SIAP_MASUK, p4.evaluasiSaatDibuka())
        assertEquals("https://toko.contoh.id", pemasang4.urlDipasang)
    }
}
