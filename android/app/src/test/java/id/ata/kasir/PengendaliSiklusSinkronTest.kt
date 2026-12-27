package id.ata.kasir

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ata_ffi.FfiPemicuSinkron

class PengendaliSiklusSinkronTest {
    @Test
    fun jeda_dan_lanjutkan_tidak_antre_di_belakang_picu_sinkron_lambat() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val sedangDiJaringan = CountDownLatch(1)
            val lepasJaringan = CountDownLatch(1)
            val jumlahJeda = AtomicInteger(0)
            val jumlahLanjut = AtomicInteger(0)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 60_000L,
                onLanjutkanUnduh = { jumlahLanjut.incrementAndGet() },
                onJedaUnduh = { jumlahJeda.incrementAndGet() },
                onPicuUnduh = {},
                onPicuSinkron = { pemicu ->
                    if (pemicu == FfiPemicuSinkron.SAAT_APLIKASI_DIBUKA) {
                        sedangDiJaringan.countDown()
                        lepasJaringan.await(5, TimeUnit.SECONDS)
                    }
                },
            )
            pengendali.tandaiKlienTerpasang(true)

            // Blokir executorSinkron seolah pemicu otomatis sedang menunggu jaringan lama.
            pengendali.saatAplikasiDibuka()
            assertTrue("picuSinkron harus sudah masuk simulasi jaringan", sedangDiJaringan.await(2, TimeUnit.SECONDS))

            // jedaUnduh() dan lanjutkanUnduh() wajib langsung berjalan walau executor masih diblokir.
            pengendali.saatAplikasiDiLatar()
            assertEquals(1, jumlahJeda.get())

            pengendali.saatAplikasiDibuka()
            assertEquals(2, jumlahLanjut.get())

            lepasJaringan.countDown()
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun saat_aplikasi_dibuka_memanggil_lanjutkan_sebelum_picu_unduh() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val urutan = java.util.Collections.synchronizedList(mutableListOf<String>())
            val selesai = CountDownLatch(1)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 60_000L,
                onLanjutkanUnduh = { urutan.add("lanjutkan") },
                onJedaUnduh = { urutan.add("jeda") },
                onPicuUnduh = { lewati ->
                    urutan.add("picu_unduh:$lewati")
                },
                onPicuSinkron = { pemicu ->
                    urutan.add("picu_sinkron:$pemicu")
                    selesai.countDown()
                },
            )
            pengendali.tandaiKlienTerpasang(true)
            pengendali.saatAplikasiDibuka()

            assertTrue("pemicu latar harus selesai", selesai.await(2, TimeUnit.SECONDS))
            assertEquals("lanjutkan", urutan[0])
            assertEquals("picu_unduh:true", urutan[1])
            assertEquals("picu_sinkron:SAAT_APLIKASI_DIBUKA", urutan[2])
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun jadwal_berkala_pakai_fixed_delay_tidak_menumpuk_sesudah_sinkron_lama() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val waktuMulaiBerkala = java.util.Collections.synchronizedList(mutableListOf<Long>())
            val jumlahBerkala = AtomicInteger(0)
            val duaKaliSelesai = CountDownLatch(2)
            val awalMs = AtomicLong(System.nanoTime() / 1_000_000L)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 120L,
                onLanjutkanUnduh = {},
                onJedaUnduh = {},
                onPicuUnduh = {},
                onPicuSinkron = { pemicu ->
                    if (pemicu == FfiPemicuSinkron.BERKALA) {
                        val ke = jumlahBerkala.incrementAndGet()
                        waktuMulaiBerkala.add((System.nanoTime() / 1_000_000L) - awalMs.get())
                        if (ke == 1) {
                            // Simulasi sinkron berkala pertama lebih lama dari intervalMs (220 ms > 120 ms).
                            Thread.sleep(220L)
                        }
                        duaKaliSelesai.countDown()
                    }
                },
            )
            pengendali.tandaiKlienTerpasang(true)
            pengendali.saatAplikasiDibuka()

            assertTrue("dua pemicu berkala harus sempat jalan", duaKaliSelesai.await(3, TimeUnit.SECONDS))
            val selisihMulai = waktuMulaiBerkala[1] - waktuMulaiBerkala[0]
            // Dengan scheduleWithFixedDelay: jeda minimal = durasi kerja (220 ms) + delay (120 ms) = 340 ms.
            // (Kalau memakai scheduleAtFixedRate, panggilan ke-2 langsung menumpuk sekitar 220 ms.)
            assertTrue(
                "jeda antar pemicu berkala terlalu rapat ($selisihMulai ms); seharusnya >= 300 ms",
                selisihMulai >= 300L,
            )
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun klien_dipasang_saat_aplikasi_di_latar_tidak_lanjutkan_unduh() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val jumlahLanjut = AtomicInteger(0)
            val jumlahPicuUnduh = AtomicInteger(0)
            val jumlahPicuSinkron = AtomicInteger(0)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 60_000L,
                onLanjutkanUnduh = { jumlahLanjut.incrementAndGet() },
                onJedaUnduh = {},
                onPicuUnduh = { jumlahPicuUnduh.incrementAndGet() },
                onPicuSinkron = { jumlahPicuSinkron.incrementAndGet() },
            )

            pengendali.saatAplikasiDibuka()
            pengendali.saatAplikasiDiLatar()
            val lanjutSetelahLatar = jumlahLanjut.get()

            pengendali.tandaiKlienTerpasang(true)
            pengendali.saatKlienSiapDiDepan()

            // Beri waktu singkat untuk memastikan tidak ada tugas latar yang terjadwal.
            Thread.sleep(100L)
            assertEquals(lanjutSetelahLatar, jumlahLanjut.get())
            assertEquals(0, jumlahPicuUnduh.get())
            assertEquals(0, jumlahPicuSinkron.get())
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun pengendali_baru_tahu_aplikasi_di_depan_sebelum_klien_dipasang() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val jumlahLanjut = AtomicInteger(0)
            val selesai = CountDownLatch(1)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 60_000L,
                aplikasiAktifAwal = true,
                onLanjutkanUnduh = { jumlahLanjut.incrementAndGet() },
                onJedaUnduh = {},
                onPicuUnduh = {},
                onPicuSinkron = { selesai.countDown() },
            )

            assertTrue("aplikasiAktif harus langsung true", pengendali.aplikasiAktif)
            pengendali.tandaiKlienTerpasang(true)
            pengendali.saatKlienSiapDiDepan()

            assertTrue("pemicu sinkron harus langsung berjalan", selesai.await(2, TimeUnit.SECONDS))
            assertEquals(1, jumlahLanjut.get())
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun saat_jaringan_putus_jadwal_berkala_tetap_mencoba_lagi() {
        val executor = Executors.newSingleThreadScheduledExecutor()
        try {
            val percobaan = AtomicInteger(0)
            val pulih = CountDownLatch(1)

            val pengendali = PengendaliSiklusSinkron(
                executor = executor,
                intervalMs = 60L,
                aplikasiAktifAwal = true,
                onLanjutkanUnduh = {},
                onJedaUnduh = {},
                onPicuUnduh = {
                    if (percobaan.get() == 0) {
                        throw IllegalStateException("simulasi jaringan putus saat unduh")
                    }
                },
                onPicuSinkron = {
                    val ke = percobaan.incrementAndGet()
                    if (ke == 1) {
                        throw IllegalStateException("simulasi jaringan putus saat kirim")
                    }
                    if (ke >= 2) {
                        pulih.countDown()
                    }
                },
            )
            pengendali.tandaiKlienTerpasang(true)
            pengendali.saatKlienSiapDiDepan()

            assertTrue(
                "sesudah jaringan putus, jadwal berkala wajib tetap mencoba lagi otomatis",
                pulih.await(3, TimeUnit.SECONDS),
            )
            assertTrue(percobaan.get() >= 2)
        } finally {
            executor.shutdownNow()
        }
    }
}
