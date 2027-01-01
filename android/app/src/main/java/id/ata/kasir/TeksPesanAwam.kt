package id.ata.kasir

import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUiException

/**
 * Mengubah kode error terstruktur dari Rust menjadi pesan bahasa Indonesia yang awam.
 * Tidak ada keputusan keamanan atau perhitungan waktu yang dilakukan di sini.
 */
object TeksPesanAwam {
    fun kodeDari(error: FfiUiException): FfiUiErrorCode = when (error) {
        is FfiUiException.Kode -> error.code
    }

    fun untukError(error: FfiUiException): String = when (error) {
        is FfiUiException.Kode -> untukKode(
            code = error.code,
            sisaPercobaan = error.sisaPercobaan,
            detail = error.detail,
        )
    }

    fun untukKode(
        code: FfiUiErrorCode,
        sisaPercobaan: Long? = null,
        detail: String? = null,
    ): String = when (code) {
        FfiUiErrorCode.INVALID_PIN -> {
            if (sisaPercobaan != null) {
                "PIN salah. Sisa percobaan: $sisaPercobaan."
            } else {
                "PIN salah, coba lagi."
            }
        }
        FfiUiErrorCode.USER_LOCKED -> {
            "Akun sedang terkunci sementara. Tunggu beberapa saat atau minta bantuan atasan."
        }
        FfiUiErrorCode.USER_INACTIVE -> {
            "Akun ini sudah tidak aktif. Hubungi pemilik toko."
        }
        FfiUiErrorCode.USER_NOT_FOUND -> {
            "Akun tidak ditemukan di perangkat ini."
        }
        FfiUiErrorCode.DEVICE_NOT_READY -> {
            "Perangkat belum siap digunakan. Pastikan penyimpanan dan jam sistem HP normal, lalu coba lagi."
        }
        FfiUiErrorCode.SESSION_ALREADY_OPEN -> {
            "Shift sudah terbuka."
        }
        FfiUiErrorCode.INVALID_INPUT -> {
            detail?.takeIf { it.isNotBlank() } ?: "Masukan belum sesuai. Periksa kembali."
        }
        FfiUiErrorCode.NON_POSITIVE_AMOUNT -> {
            "Nominal tidak valid. Periksa kembali angka yang diisi."
        }
        FfiUiErrorCode.ARITHMETIC_OVERFLOW -> {
            "Nominal terlalu besar. Periksa kembali angka yang diisi."
        }
        FfiUiErrorCode.DB_ERROR -> {
            "Penyimpanan data sedang bermasalah. Data tidak diubah; silakan coba lagi."
        }
        else -> {
            "Tindakan belum dapat dilakukan sekarang. Silakan coba lagi."
        }
    }

    fun pesanTerkunci(sisaMenit: Long?): String {
        return if (sisaMenit != null) {
            "Terlalu banyak percobaan. Coba lagi dalam $sisaMenit menit"
        } else {
            "Terlalu banyak percobaan. Coba lagi nanti."
        }
    }

    const val PESAN_KEYSTORE_GAGAL =
        "Kunci keamanan perangkat tidak dapat dibuka. Data lama tidak dihapus. Hubungi pemilik toko."

    const val PESAN_DB_GAGAL =
        "Database terenkripsi tidak dapat dibuka. Data lama tidak dihapus atau ditimpa."
}
