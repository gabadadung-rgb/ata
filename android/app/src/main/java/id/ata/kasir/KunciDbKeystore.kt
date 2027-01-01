package id.ata.kasir

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Mengelola kunci database SQLCipher 32 byte yang dibungkus oleh Android Keystore (AES-256-GCM).
 *
 * Prinsip fail-closed:
 * - Jika berkas kunci terbungkus ada tetapi gagal dibuka (rusak/kunci Keystore hilang),
 *   kembalikan kegagalan tanpa pernah membuat ulang kunci atau menghapus DB lama.
 * - Jika file DB sudah ada tetapi berkas kunci terbungkus hilang, tolak (fail-closed)
 *   agar DB lama tidak pernah ditimpa atau di-reset.
 */
object KunciDbKeystore {
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val PANJANG_KUNCI_DB = 32
    private const val PANJANG_IV_GCM = 12
    private const val PANJANG_TAG_GCM_BIT = 128
    private const val TRANSFORMASI = "AES/GCM/NoPadding"

    sealed interface HasilKunci {
        data class Siap(val kunciBytes: ByteArray) : HasilKunci
        data class Gagal(val pesanAwam: String) : HasilKunci
    }

    fun ambilAtauBuatKunci(
        context: Context,
        aliasKeystore: String,
        namaBerkasKunci: String,
        fileDb: File,
    ): HasilKunci {
        return try {
            val fileKunci = File(context.noBackupFilesDir, namaBerkasKunci)
            val ks = KeyStore.getInstance(ANDROID_KEYSTORE)
            ks.load(null)

            if (fileKunci.exists()) {
                val secretKey = (ks.getKey(aliasKeystore, null) as? SecretKey)
                    ?: return HasilKunci.Gagal(TeksPesanAwam.PESAN_KEYSTORE_GAGAL)
                val isi = fileKunci.readBytes()
                if (isi.size <= PANJANG_IV_GCM) {
                    return HasilKunci.Gagal(TeksPesanAwam.PESAN_KEYSTORE_GAGAL)
                }
                val iv = isi.copyOfRange(0, PANJANG_IV_GCM)
                val ciphertext = isi.copyOfRange(PANJANG_IV_GCM, isi.size)
                val cipher = Cipher.getInstance(TRANSFORMASI)
                cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(PANJANG_TAG_GCM_BIT, iv))
                val kunciDb = cipher.doFinal(ciphertext)
                if (kunciDb.size != PANJANG_KUNCI_DB) {
                    kunciDb.fill(0)
                    return HasilKunci.Gagal(TeksPesanAwam.PESAN_KEYSTORE_GAGAL)
                }
                return HasilKunci.Siap(kunciDb)
            }

            // Fail-closed: file DB sudah ada tanpa berkas kunci -> jangan pernah timpa atau buat kunci baru.
            if (fileDb.exists() && fileDb.length() > 0L) {
                return HasilKunci.Gagal(TeksPesanAwam.PESAN_KEYSTORE_GAGAL)
            }

            val secretKey = ambilAtauBuatKunciPembungkus(ks, aliasKeystore)
            val kunciDb = ByteArray(PANJANG_KUNCI_DB)
            SecureRandom().nextBytes(kunciDb)

            val cipher = Cipher.getInstance(TRANSFORMASI)
            cipher.init(Cipher.ENCRYPT_MODE, secretKey)
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(kunciDb)

            val gabungan = ByteArray(iv.size + ciphertext.size)
            System.arraycopy(iv, 0, gabungan, 0, iv.size)
            System.arraycopy(ciphertext, 0, gabungan, iv.size, ciphertext.size)

            fileKunci.writeBytes(gabungan)
            HasilKunci.Siap(kunciDb)
        } catch (_: Exception) {
            HasilKunci.Gagal(TeksPesanAwam.PESAN_KEYSTORE_GAGAL)
        }
    }

    private fun ambilAtauBuatKunciPembungkus(ks: KeyStore, alias: String): SecretKey {
        val ada = ks.getKey(alias, null) as? SecretKey
        if (ada != null) return ada
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }
}
