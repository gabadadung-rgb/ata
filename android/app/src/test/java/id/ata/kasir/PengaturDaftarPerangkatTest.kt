package id.ata.kasir

import java.io.File
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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

    private class FakeSeedStore(
        val jejak: MutableList<String>,
        var errorSimpan: Throwable? = null,
    ) : PenyimpanSeedEd25519 {
        var seedTerakhir: ByteArray? = null
        override fun buatDanSimpanSeedBaru(): ByteArray {
            jejak.add("simpan_seed")
            errorSimpan?.let { throw it }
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
        var errorSaatSimpanStatus: ((StatusDaftar) -> Throwable?)? = null,
    ) : PenyimpanStatusDaftar {
        override fun muat(): DataStatusDaftar = DataStatusDaftar(
            modeAktif = mode,
            serverUrl = serverUrl,
            statusDaftar = status,
        )

        override fun simpanStatus(statusBaru: StatusDaftar, urlBaru: String?, modeBaru: ModeAplikasi?) {
            jejak.add("status:${statusBaru.nilai}")
            errorSaatSimpanStatus?.invoke(statusBaru)?.let { throw it }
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
        var verifyKeyTersimpan: ByteArray? = null
        var jumlahSimpanDenganKunci: Int = 0
        override fun simpanIdentitasPerangkat(identitas: FfiIdentitasPerangkatBaru) {
            jejak.add("simpan_identitas")
            errorSimpan?.let { throw it }
            identitasTersimpan = identitas
            deviceRegistered = true
        }

        override fun simpanIdentitasPerangkat(
            identitas: FfiIdentitasPerangkatBaru,
            verifyKeyEd25519: ByteArray?,
        ) {
            jumlahSimpanDenganKunci += 1
            verifyKeyTersimpan = verifyKeyEd25519?.copyOf()
            simpanIdentitasPerangkat(identitas)
        }

        override fun statusPerangkat(): Pair<Boolean, Boolean> = deviceRegistered to initialSyncDone
    }

    private class FakePemasang(
        val jejak: MutableList<String>,
        var errorPasang: Throwable? = null,
    ) : PemasangKlienSinkron {
        var urlDipasang: String? = null
        override fun pasang(serverUrl: String) {
            jejak.add("pasang_klien:$serverUrl")
            errorPasang?.let { throw it }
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
            rencanaSaatDibuka = { _, _, _, _, _ ->
                uniffi.ata_ffi.FfiRencanaSaatDibuka(
                    keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.TAMPILKAN_DAFTAR,
                    keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.TAMPILKAN_DAFTAR,
                    perluSimpanTerdaftar = false,
                    perluPasangKlien = false,
                )
            },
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
            rencanaSaatDibuka = { _, _, _, _, _ ->
                uniffi.ata_ffi.FfiRencanaSaatDibuka(
                    keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.PULIHKAN_MINTA_KODE_BARU,
                    keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.PULIHKAN_MINTA_KODE_BARU,
                    perluSimpanTerdaftar = false,
                    perluPasangKlien = false,
                )
            },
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
            rencanaSaatDibuka = { _, _, _, _, _ ->
                uniffi.ata_ffi.FfiRencanaSaatDibuka(
                    keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAPKAN_DATA_TOKO,
                    keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                    perluSimpanTerdaftar = true,
                    perluPasangKlien = true,
                )
            },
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
            rencanaSaatDibuka = { _, _, _, _, _ ->
                uniffi.ata_ffi.FfiRencanaSaatDibuka(
                    keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK,
                    keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                    perluSimpanTerdaftar = false,
                    perluPasangKlien = true,
                )
            },
        )
        assertEquals(KeputusanAwalPendaftaran.SIAP_MASUK, p4.evaluasiSaatDibuka())
        assertEquals("https://toko.contoh.id", pemasang4.urlDipasang)
    }

    @Test
    fun daftarkan_menolak_saat_device_state_sudah_ada_tanpa_timpa_seed_atau_enroll() {
        val jejak = mutableListOf<String>()
        val db = FakeDb(jejak, deviceRegistered = true, initialSyncDone = false)
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            FakeStatusStore(jejak, status = StatusDaftar.TERDAFTAR, serverUrl = "https://toko.contoh.id"),
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            db,
            FakePemasang(jejak),
        )

        val hasil = pengatur.daftarkan(qr)
        assertTrue(hasil is HasilDaftarPerangkat.GagalSudahTerdaftar)
        assertFalse(jejak.contains("simpan_seed"))
        assertFalse(jejak.contains("status:mendaftar"))
        assertFalse(jejak.contains("enroll"))
    }

    @Test
    fun daftarkan_panggilan_ganda_serentak_enroll_hanya_sekali_dan_seed_tidak_tertimpa() {
        val jejak = java.util.Collections.synchronizedList(mutableListOf<String>())
        val masukEnroll = CountDownLatch(1)
        val lepasEnroll = CountDownLatch(1)
        val klien = FakeKlien(jejak) {
            masukEnroll.countDown()
            assertTrue("latch lepasEnroll tidak boleh timeout", lepasEnroll.await(5, TimeUnit.SECONDS))
            balasanValid
        }
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            FakeStatusStore(jejak),
            FakeBukti(jejak),
            klien,
            FakeDb(jejak),
            FakePemasang(jejak),
        )

        val hasil1 = AtomicReference<HasilDaftarPerangkat?>()
        val thread1 = Thread {
            hasil1.set(pengatur.daftarkan(qr))
        }
        thread1.start()

        assertTrue("thread1 harus masuk enroll", masukEnroll.await(5, TimeUnit.SECONDS))
        val hasil2 = pengatur.daftarkan(qr)
        lepasEnroll.countDown()
        thread1.join(5_000)

        assertTrue("panggilan pertama harus berhasil", hasil1.get() is HasilDaftarPerangkat.Berhasil)
        assertTrue("panggilan kedua harus ditolak", hasil2 is HasilDaftarPerangkat.GagalSedangBerjalan)
        assertEquals(1, jejak.count { it == "enroll" })
        assertEquals(1, jejak.count { it == "simpan_seed" })
    }

    @Test
    fun sesudah_simpan_identitas_berhasil_gagal_simpan_status_tidak_meminta_kode_baru() {
        val jejak = mutableListOf<String>()
        val statusStore = FakeStatusStore(
            jejak,
            errorSaatSimpanStatus = { statusBaru ->
                if (statusBaru == StatusDaftar.TERDAFTAR) IOException("disk penuh") else null
            },
        )
        val db = FakeDb(jejak)
        val pemasang = FakePemasang(jejak)
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            db,
            pemasang,
            pesanPeringatan = { _, _ -> "pesan peringatan uji status" },
        )

        val hasil = pengatur.daftarkan(qr)
        assertTrue(
            "tidak boleh meminta kode baru sesudah identitas tersimpan",
            hasil is HasilDaftarPerangkat.BerhasilDenganPeringatan,
        )
        val peringatan = hasil as HasilDaftarPerangkat.BerhasilDenganPeringatan
        assertFalse(peringatan.statusTersimpan)
        assertTrue(peringatan.klienTerpasang)
        assertTrue(db.deviceRegistered)
    }

    @Test
    fun sesudah_simpan_identitas_berhasil_gagal_pasang_klien_tidak_meminta_kode_baru() {
        val jejak = mutableListOf<String>()
        val statusStore = FakeStatusStore(jejak)
        val db = FakeDb(jejak)
        val pemasang = FakePemasang(jejak, errorPasang = IllegalStateException("gagal pasang klien"))
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            db,
            pemasang,
            pesanPeringatan = { _, _ -> "pesan peringatan uji klien" },
        )

        val hasil = pengatur.daftarkan(qr)
        assertTrue(
            "tidak boleh meminta kode baru sesudah identitas tersimpan",
            hasil is HasilDaftarPerangkat.BerhasilDenganPeringatan,
        )
        val peringatan = hasil as HasilDaftarPerangkat.BerhasilDenganPeringatan
        assertTrue(peringatan.statusTersimpan)
        assertFalse(peringatan.klienTerpasang)
        assertEquals(StatusDaftar.TERDAFTAR, statusStore.status)
        assertTrue(db.deviceRegistered)
    }

    @Test
    fun saat_terdaftar_tetapi_server_url_hilang_tidak_kembali_siap_masuk() {
        for (urlHilang in listOf(null, "", "   ")) {
            val jejak = mutableListOf<String>()
            val pemasang = FakePemasang(jejak)
            val pengaturSudahSinkron = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                FakeStatusStore(jejak, status = StatusDaftar.TERDAFTAR, serverUrl = urlHilang),
                FakeBukti(jejak),
                FakeKlien(jejak) { balasanValid },
                FakeDb(jejak, deviceRegistered = true, initialSyncDone = true),
                pemasang,
                rencanaSaatDibuka = { _, _, _, _, _ ->
                    uniffi.ata_ffi.FfiRencanaSaatDibuka(
                        keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                        keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                        perluSimpanTerdaftar = false,
                        perluPasangKlien = false,
                    )
                },
            )

            // Syarat #2 PR-4: sudah terdaftar + initialSyncDone == true -> boleh masuk dengan peringatan sinkron berhenti.
            assertEquals(
                KeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                pengaturSudahSinkron.evaluasiSaatDibuka(),
            )
            assertNull(pemasang.urlDipasang)

            val pengaturBelumSinkron = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                FakeStatusStore(jejak, status = StatusDaftar.TERDAFTAR, serverUrl = urlHilang),
                FakeBukti(jejak),
                FakeKlien(jejak) { balasanValid },
                FakeDb(jejak, deviceRegistered = true, initialSyncDone = false),
                pemasang,
                rencanaSaatDibuka = { _, _, _, _, _ ->
                    uniffi.ata_ffi.FfiRencanaSaatDibuka(
                        keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                        keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                        perluSimpanTerdaftar = false,
                        perluPasangKlien = false,
                    )
                },
            )
            assertEquals(
                KeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                pengaturBelumSinkron.evaluasiSaatDibuka(),
            )
            assertNull(pemasang.urlDipasang)
        }
    }

    @Test
    fun saat_file_status_rusak_terdeteksi_dan_tidak_kembali_siap_masuk() {
        val dir = File.createTempFile("ata-status-rusak", "").apply {
            delete()
            mkdirs()
        }
        try {
            File(dir, PenyimpanStatusDaftarFile.NAMA_FILE).writeText("{rusak", Charsets.UTF_8)
            val store = PenyimpanStatusDaftarFile(
                dir,
                parseJson = {
                    uniffi.ata_ffi.FfiDataStatusDaftar(
                        modeAktif = uniffi.ata_ffi.FfiModeAplikasi.BELUM_DIPILIH,
                        serverUrl = null,
                        statusDaftar = uniffi.ata_ffi.FfiStatusDaftar.BELUM,
                        fileRusak = true,
                    )
                },
            )
            val muat = store.muat()
            assertTrue("fileRusak wajib true saat JSON rusak", muat.fileRusak)

            val jejak = mutableListOf<String>()
            val pemasang = FakePemasang(jejak)
            val pengaturSudahSinkron = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                store,
                FakeBukti(jejak),
                FakeKlien(jejak) { balasanValid },
                FakeDb(jejak, deviceRegistered = true, initialSyncDone = true),
                pemasang,
                rencanaSaatDibuka = { _, _, _, _, _ ->
                    uniffi.ata_ffi.FfiRencanaSaatDibuka(
                        keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                        keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                        perluSimpanTerdaftar = false,
                        perluPasangKlien = false,
                    )
                },
            )
            assertEquals(
                KeputusanAwalPendaftaran.SIAP_MASUK_SINKRON_BERHENTI,
                pengaturSudahSinkron.evaluasiSaatDibuka(),
            )
            assertNull(pemasang.urlDipasang)

            val pengaturBelumSinkron = PengaturDaftarPerangkat(
                FakeSeedStore(jejak),
                store,
                FakeBukti(jejak),
                FakeKlien(jejak) { balasanValid },
                FakeDb(jejak, deviceRegistered = true, initialSyncDone = false),
                pemasang,
                rencanaSaatDibuka = { _, _, _, _, _ ->
                    uniffi.ata_ffi.FfiRencanaSaatDibuka(
                        keputusanJikaSukses = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                        keputusanJikaGagalEfek = uniffi.ata_ffi.FfiKeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                        perluSimpanTerdaftar = false,
                        perluPasangKlien = false,
                    )
                },
            )
            assertEquals(
                KeputusanAwalPendaftaran.ERROR_STATUS_ATAU_URL_HILANG,
                pengaturBelumSinkron.evaluasiSaatDibuka(),
            )
            assertNull(pemasang.urlDipasang)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun saat_simpan_seed_gagal_daftarkan_tidak_melempar_error_dan_boleh_ulang_qr() {
        val jejak = mutableListOf<String>()
        val seedStore = FakeSeedStore(jejak, errorSimpan = KunciDbError("keystore penuh"))
        val statusStore = FakeStatusStore(jejak)
        val pengatur = PengaturDaftarPerangkat(
            seedStore,
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            FakeDb(jejak),
            FakePemasang(jejak),
        )

        val hasil = pengatur.daftarkan(qr)
        assertTrue(hasil is HasilDaftarPerangkat.GagalBolehUlangQr)
        assertEquals(StatusDaftar.BELUM, statusStore.status)
        assertFalse(jejak.contains("status:mendaftar"))
        assertFalse(jejak.contains("enroll"))
    }

    @Test
    fun saat_kembalikan_status_belum_gagal_daftarkan_tidak_melempar_error() {
        val jejak = mutableListOf<String>()
        val statusStore = FakeStatusStore(
            jejak,
            errorSaatSimpanStatus = { statusBaru ->
                if (statusBaru == StatusDaftar.BELUM) IOException("disk penuh") else null
            },
        )
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { throw ErrorDaftar.PastiBelumTerkirim("DNS gagal") },
            FakeDb(jejak),
            FakePemasang(jejak),
        )

        val hasil = pengatur.daftarkan(qr)
        // Fail-safe: karena status lokal masih tertahan di MENDAFTAR, minta kode baru agar aman.
        assertTrue(hasil is HasilDaftarPerangkat.GagalMintaKodeBaru)
        assertEquals(StatusDaftar.MENDAFTAR, statusStore.status)
    }

    @Test
    fun pulihkan_url_server_hanya_saat_terdaftar_dan_belum_unduhan_awal() {
        val jejak = mutableListOf<String>()
        val statusStore = FakeStatusStore(jejak, status = StatusDaftar.TERDAFTAR, serverUrl = null, mode = ModeAplikasi.TOKO)
        val pemasang = FakePemasang(jejak)
        val dbBelumSync = FakeDb(jejak, deviceRegistered = true, initialSyncDone = false)
        val pengatur = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            dbBelumSync,
            pemasang,
        )

        // Ditolak jika URL bukan HTTPS
        val gagalHttp = pengatur.pulihkanUrlServerTerdaftar("http://toko.contoh.id")
        assertTrue(gagalHttp is HasilPulihkanUrlServer.Gagal)
        assertNull(pemasang.urlDipasang)

        // Berhasil jika HTTPS valid dan initialSyncDone == false
        val sukses = pengatur.pulihkanUrlServerTerdaftar("https://toko.contoh.id")
        assertTrue(sukses is HasilPulihkanUrlServer.Berhasil)
        assertEquals(StatusDaftar.TERDAFTAR, statusStore.status)
        assertEquals("https://toko.contoh.id", statusStore.serverUrl)
        assertEquals("https://toko.contoh.id", pemasang.urlDipasang)

        // Ditolak jika initialSyncDone == true (syarat #1 PR-4)
        val dbSudahSync = FakeDb(jejak, deviceRegistered = true, initialSyncDone = true)
        val pengaturSudahSync = PengaturDaftarPerangkat(
            FakeSeedStore(jejak),
            statusStore,
            FakeBukti(jejak),
            FakeKlien(jejak) { balasanValid },
            dbSudahSync,
            pemasang,
        )
        val ditolakSudahSync = pengaturSudahSync.pulihkanUrlServerTerdaftar("https://lain.contoh.id")
        assertTrue(ditolakSudahSync is HasilPulihkanUrlServer.Gagal)
        assertEquals("https://toko.contoh.id", statusStore.serverUrl)
    }

    @Test
    fun reset_status_rusak_ditolak_jika_sudah_terdaftar() {
        val jejak1 = mutableListOf<String>()
        val status1 = FakeStatusStore(jejak1, status = StatusDaftar.TERDAFTAR, serverUrl = "https://toko.contoh.id")
        val pengaturTerdaftar = PengaturDaftarPerangkat(
            FakeSeedStore(jejak1),
            status1,
            FakeBukti(jejak1),
            FakeKlien(jejak1) { balasanValid },
            FakeDb(jejak1, deviceRegistered = true, initialSyncDone = false),
            FakePemasang(jejak1),
        )
        assertFalse(pengaturTerdaftar.resetStatusRusakBelumTerdaftar())
        assertEquals(StatusDaftar.TERDAFTAR, status1.status)

        val jejak2 = mutableListOf<String>()
        val status2 = FakeStatusStore(jejak2, status = StatusDaftar.MENDAFTAR, serverUrl = "https://toko.contoh.id")
        val pengaturBelum = PengaturDaftarPerangkat(
            FakeSeedStore(jejak2),
            status2,
            FakeBukti(jejak2),
            FakeKlien(jejak2) { balasanValid },
            FakeDb(jejak2, deviceRegistered = false, initialSyncDone = false),
            FakePemasang(jejak2),
        )
        assertTrue(pengaturBelum.resetStatusRusakBelumTerdaftar())
        assertEquals(StatusDaftar.BELUM, status2.status)
    }

    @Test
    fun adapter_klien_daftar_dan_pemasang_klien_sinkron() {
        var klienDipasang: KlienSinkronHttps? = null
        val pemasang = PemasangKlienSinkronKasir(pasangKlien = { klienDipasang = it })
        pemasang.pasang("https://toko.contoh.id")
        assertNotNull(klienDipasang)

        var gagalHttp = false
        try {
            pemasang.pasang("http://toko.contoh.id")
        } catch (_: IllegalArgumentException) {
            gagalHttp = true
        }
        assertTrue("pemasang wajib menolak URL http://", gagalHttp)

        var urlDipanggil: String? = null
        val klienAdapter = KlienDaftarPerangkatHttps { url ->
            urlDipanggil = url
            KlienSinkronHttps(
                baseUrl = url,
                timeoutSambungMs = 1_000,
                timeoutBacaMs = 1_000,
                pembuatKoneksi = { target ->
                    object : java.net.HttpURLConnection(target) {
                        override fun connect() {
                            throw java.net.UnknownHostException("uji")
                        }
                        override fun disconnect() {}
                        override fun usingProxy(): Boolean = false
                    }
                },
            )
        }
        var kenaPastiBelumTerkirim = false
        try {
            klienAdapter.daftarPerangkat(
                serverUrl = "https://toko.contoh.id",
                tenantId = tenantId,
                enrollmentCode = code,
                publicKey = ByteArray(32),
                proofSignature = ByteArray(64),
            )
        } catch (_: ErrorDaftar.PastiBelumTerkirim) {
            kenaPastiBelumTerkirim = true
        }
        assertEquals("https://toko.contoh.id", urlDipanggil)
        assertTrue(kenaPastiBelumTerkirim)
    }

    @Test
    fun daftarkan_meneruskan_verify_key_ed25519_ke_penyimpan_db() {
        val jejak = mutableListOf<String>()
        val verifyKey = ByteArray(32) { (it + 0x5A).toByte() }
        val balasanDenganKunci = balasanValid.copy(verifyKeyEd25519 = verifyKey)
        val db = FakeDb(jejak)
        val pengatur = PengaturDaftarPerangkat(
            penyimpanSeed = FakeSeedStore(jejak),
            penyimpanStatus = FakeStatusStore(jejak),
            pembuatBukti = FakeBukti(jejak),
            klienDaftar = FakeKlien(jejak) { balasanDenganKunci },
            penyimpanDb = db,
            pemasangKlien = FakePemasang(jejak),
        )

        val hasil = pengatur.daftarkan(qr)

        assertTrue(hasil is HasilDaftarPerangkat.Berhasil)
        assertEquals(1, db.jumlahSimpanDenganKunci)
        assertArrayEquals(verifyKey, db.verifyKeyTersimpan)
        assertArrayEquals(qr.tenantIdBytes, db.identitasTersimpan?.tenantId)
    }

    @Test
    fun daftarkan_tanpa_verify_key_ed25519_tetap_sukses_dengan_null() {
        val jejak = mutableListOf<String>()
        val db = FakeDb(jejak)
        val pengatur = PengaturDaftarPerangkat(
            penyimpanSeed = FakeSeedStore(jejak),
            penyimpanStatus = FakeStatusStore(jejak),
            pembuatBukti = FakeBukti(jejak),
            klienDaftar = FakeKlien(jejak) { balasanValid.copy(verifyKeyEd25519 = null) },
            penyimpanDb = db,
            pemasangKlien = FakePemasang(jejak),
        )

        val hasil = pengatur.daftarkan(qr)

        assertTrue(hasil is HasilDaftarPerangkat.Berhasil)
        assertEquals(1, db.jumlahSimpanDenganKunci)
        assertNull(db.verifyKeyTersimpan)
        assertTrue(db.deviceRegistered)
    }
}
