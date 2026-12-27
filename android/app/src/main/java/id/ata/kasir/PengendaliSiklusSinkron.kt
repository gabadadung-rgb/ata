package id.ata.kasir

import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import uniffi.ata_ffi.FfiPemicuSinkron

/**
 * Pengatur siklus hidup sinkronisasi (dipisahkan dari `ViewModel` agar dapat diuji unit JVM).
 *
 * - `lanjutkanUnduh()` dan `jedaUnduh()` dipanggil **langsung** pada thread pemanggil
 *   (tidak masuk antrean `executor`) karena hanya mengubah penanda di `ata-core`
 *   dan tidak boleh tertahan di belakang `picuSinkron` yang menunggu jaringan.
 * - Urutan saat aplikasi dibuka: `lanjutkanUnduh()` terlebih dahulu, baru pemicu unduh/kirim.
 * - Pemicu berkala memakai `scheduleWithFixedDelay` agar tidak menumpuk setelah sinkron lama.
 */
internal class PengendaliSiklusSinkron(
    private val executor: ScheduledExecutorService,
    private val intervalMs: Long,
    private val onLanjutkanUnduh: () -> Unit,
    private val onJedaUnduh: () -> Unit,
    private val onPicuUnduh: (lewatiBackoff: Boolean) -> Unit,
    private val onPicuSinkron: (pemicu: FfiPemicuSinkron) -> Unit,
    aplikasiAktifAwal: Boolean = false,
) {
    @Volatile
    var aplikasiAktif: Boolean = aplikasiAktifAwal
        private set

    @Volatile
    var klienTerpasang: Boolean = false
        private set

    private var tugasBerkala: ScheduledFuture<*>? = null

    fun tandaiKlienTerpasang(siap: Boolean) {
        klienTerpasang = siap
    }

    /** Dipanggil saat `onStart`: lanjutkan unduh langsung, lalu jadwalkan pemicu latar. */
    fun saatAplikasiDibuka() {
        aplikasiAktif = true
        try {
            onLanjutkanUnduh()
        } catch (_: Throwable) {
            // Abaikan error sementara agar layar tetap terbuka.
        }
        if (klienTerpasang) {
            jadwalkanPemicuSatuKali(
                pemicu = FfiPemicuSinkron.SAAT_APLIKASI_DIBUKA,
                lewatiBackoffUnduh = true,
            )
            mulaiJadwalBerkalaJikaPerlu()
        }
    }

    /** Dipanggil setelah klien berhasil dipasang saat aplikasi sudah di depan. */
    fun saatKlienSiapDiDepan() {
        if (!aplikasiAktif || !klienTerpasang) return
        try {
            onLanjutkanUnduh()
        } catch (_: Throwable) {
            // Abaikan error sementara agar layar tetap terbuka.
        }
        jadwalkanPemicuSatuKali(
            pemicu = FfiPemicuSinkron.SAAT_APLIKASI_DIBUKA,
            lewatiBackoffUnduh = true,
        )
        mulaiJadwalBerkalaJikaPerlu()
    }

    /** Dipanggil saat `onStop`: hentikan jadwal berkala dan jeda unduh langsung. */
    fun saatAplikasiDiLatar() {
        aplikasiAktif = false
        hentikanJadwalBerkala()
        try {
            onJedaUnduh()
        } catch (_: Throwable) {
            // Abaikan error sementara saat aplikasi masuk latar.
        }
    }

    /** Pemicu manual di luar Main thread saat perangkat sudah terhubung. */
    fun kirimSekarang(terhubung: Boolean) {
        if (!terhubung) return
        executor.execute {
            try {
                onPicuSinkron(FfiPemicuSinkron.MANUAL)
            } catch (_: Throwable) {
                // Error sinkron dicatat di state ata-core; UI tidak crash.
            }
        }
    }

    @Synchronized
    fun mulaiJadwalBerkalaJikaPerlu() {
        if (tugasBerkala != null || !aplikasiAktif || !klienTerpasang) return
        tugasBerkala = executor.scheduleWithFixedDelay(
            {
                if (!aplikasiAktif || !klienTerpasang) return@scheduleWithFixedDelay
                jalankanPemicuLatar(
                    pemicu = FfiPemicuSinkron.BERKALA,
                    lewatiBackoffUnduh = false,
                )
            },
            intervalMs,
            intervalMs,
            TimeUnit.MILLISECONDS,
        )
    }

    @Synchronized
    fun hentikanJadwalBerkala() {
        tugasBerkala?.cancel(false)
        tugasBerkala = null
    }

    private fun jadwalkanPemicuSatuKali(
        pemicu: FfiPemicuSinkron,
        lewatiBackoffUnduh: Boolean,
    ) {
        executor.execute {
            jalankanPemicuLatar(pemicu, lewatiBackoffUnduh)
        }
    }

    private fun jalankanPemicuLatar(
        pemicu: FfiPemicuSinkron,
        lewatiBackoffUnduh: Boolean,
    ) {
        try {
            onPicuUnduh(lewatiBackoffUnduh)
        } catch (_: Throwable) {
            // Jangan menghentikan pemicu sinkron naik bila pemicu unduh gagal.
        }
        try {
            onPicuSinkron(pemicu)
        } catch (_: Throwable) {
            // Jangan mematikan thread penjadwal bila sinkron naik gagal.
        }
    }
}
