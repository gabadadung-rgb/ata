package id.ata.kasir

import java.nio.ByteBuffer
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import uniffi.ata_ffi.FfiUiErrorCode

/**
 * Penjaga aturan sederhana di sisi Android untuk layar Barang & Satuan (PR-4e).
 *
 * Seluruh aturan uang, isi satuan, dan izin tetap dijalankan di `ata-core` (Rust).
 * Berkas ini hanya menjaga:
 * 1. Mode Latihan tidak pernah tersambung ke server toko.
 * 2. Ketuk "Simpan" dua kali tidak mengirim perintah ganda.
 * 3. Pesan gagal ditampilkan dalam bahasa Indonesia yang awam beserta cara membereskannya.
 */
object PengaturBarangSatuan {
    /** Mengembalikan `true` hanya bila bukan Mode Latihan dan perangkat sudah terdaftar (dihitung di `ata-core`). */
    fun bolehPasangKlienSinkron(
        sedangModeLatihan: Boolean,
        deviceRegistered: Boolean,
        aturanRust: (Boolean, Boolean) -> Boolean = { latihan, terdaftar ->
            uniffi.ata_ffi.bolehPasangKlienSinkronFfi(latihan, terdaftar)
        },
    ): Boolean = aturanRust(sedangModeLatihan, deviceRegistered)

    /**
     * Mengembalikan nama layar uji dari intent hanya jika build adalah debug.
     * Pada build rilis (`adalahDebug == false`), semua mode uji selalu ditolak (`null`).
     */
    fun layarUjiDiizinkan(
        adalahDebug: Boolean,
        namaLayarIntent: String?,
    ): String? {
        if (!adalahDebug) return null
        return when (namaLayarIntent) {
            "daftar_barang",
            "tambah_barang",
            "jual_satuan",
            "pesan_gagal",
            "uji_persistensi_simpan",
            "uji_keranjang_hapus",
            "layar_awal",
            "uji_tombol_cepat",
            -> namaLayarIntent
            else -> null
        }
    }

    /** Menerjemahkan error satuan/keranjang menjadi pesan awam berdasarkan kode tetap dari Rust. */
    fun terjemahkanErrorSatuan(
        code: FfiUiErrorCode,
        detail: String? = null,
    ): String =
        when (code) {
            FfiUiErrorCode.UNIT_INACTIVE ->
                "Satuan barang ini sudah tidak aktif. Hapus baris ini dari keranjang atau pilih satuan lain yang masih aktif agar keranjang tidak macet."

            FfiUiErrorCode.UNIT_CONVERSION_CHANGED ->
                "Isi satuan ini sudah berubah sejak keranjang ditahan. Hapus baris lama ini lalu tambahkan ulang dengan satuan terbaru agar stok dan total tetap benar."

            FfiUiErrorCode.UNIT_PRODUCT_MISMATCH ->
                "Satuan ini tidak cocok dengan barang yang dipilih. Silakan pilih ulang satuan dari daftar."

            FfiUiErrorCode.UNIT_NOMINAL_NOT_ALLOWED ->
                "Barang ini hanya bisa dijual utuh. Pilih cara jual Utuh."

            FfiUiErrorCode.UNIT_FRACTION_NOT_ALLOWED ->
                "Barang ini tidak boleh dijual pecahan. Masukkan jumlah bulat saja."

            FfiUiErrorCode.FORBIDDEN_COST_FIELD ->
                "Kolom harga beli atau harga setor tidak boleh dimasukkan di layar ini."

            FfiUiErrorCode.NON_POSITIVE_AMOUNT ->
                "Angka jumlah atau nominal harus lebih dari 0."

            FfiUiErrorCode.INVALID_INPUT ->
                if (!detail.isNullOrBlank()) {
                    detail
                } else {
                    "Masukan tidak valid. Periksa kembali isian Anda lalu coba lagi."
                }

            FfiUiErrorCode.DB_ERROR ->
                "Penyimpanan lokal bermasalah. Data Anda tidak diubah."

            else ->
                "Belum bisa menyimpan perubahan barang atau satuan. Periksa kembali isian Anda lalu coba lagi."
        }

    /** Pesan gagal umum untuk kesalahan tak terduga non-FFI tanpa menampilkan teks mentah sistem. */
    fun pesanGagalUmumSatuan(): String =
        "Belum bisa menyimpan perubahan barang atau satuan. Periksa kembali isian Anda lalu coba lagi."

    /** Mengubah UUID menjadi tepat 16 byte untuk `ata-ffi`. */
    fun uuidKe16Byte(uuid: UUID = UUID.randomUUID()): ByteArray {
        val buf = ByteBuffer.allocate(16)
        buf.putLong(uuid.mostSignificantBits)
        buf.putLong(uuid.leastSignificantBits)
        return buf.array()
    }
}

/** Penjaga agar tombol "Simpan" tidak menjalankan dua penyimpanan bersamaan saat diketuk ganda. */
class PenjagaSimpanGanda {
    private val sedangBerjalan = AtomicBoolean(false)

    /** Mengembalikan `true` hanya untuk ketukan pertama yang berhak menjalankan penyimpanan. */
    fun mulai(): Boolean = sedangBerjalan.compareAndSet(false, true)

    /** Membuka kembali kunci sesudah penyimpanan selesai (berhasil maupun gagal). */
    fun selesai() {
        sedangBerjalan.set(false)
    }

    fun sedangSimpan(): Boolean = sedangBerjalan.get()
}

/**
 * Penjaga urutan permintaan pratinjau jual satuan.
 * Memastikan hasil pratinjau lama yang selesai terlambat tidak pernah menimpa
 * atau dipakai untuk isian yang sudah berubah.
 */
class PenjagaVersiPratinjau {
    private val nomorUrut = java.util.concurrent.atomic.AtomicLong(0L)

    @Volatile
    private var kunciTerbaru: String = ""

    /** Memulai permintaan baru dan mengembalikan nomor versi yang wajib dicocokkan saat hasil tiba. */
    fun mulai(kunciIsian: String): Long {
        kunciTerbaru = kunciIsian
        return nomorUrut.incrementAndGet()
    }

    /** Mengembalikan `true` hanya jika hasil ini milik permintaan dan isian paling baru. */
    fun apakahHasilMasihBerlaku(versi: Long, kunciIsian: String): Boolean =
        versi == nomorUrut.get() && kunciIsian == kunciTerbaru
}
