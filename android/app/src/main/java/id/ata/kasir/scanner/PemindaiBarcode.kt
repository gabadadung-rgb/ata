package id.ata.kasir.scanner

import android.view.KeyEvent
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage

/**
 * Satu antarmuka pemindai barcode (kamera ML Kit bundled maupun scanner eksternal mode keyboard).
 *
 * UI tipis (`ADR-0052`): implementasi hanya menangkap perangkat keras dan meneruskan
 * **teks mentah** ke callback agar seluruh validasi dan pencarian dilakukan di `ata-core`.
 */
interface PemindaiBarcode {
    fun mulai(onHasilMentah: (String) -> Unit)
    fun berhenti()
}

/**
 * Penerima scanner eksternal USB/Bluetooth mode keyboard (HID).
 * Hanya menampung karakter mentah sampai tombol Enter ditekan lalu meneruskannya ke Rust.
 */
class PemindaiKeyboardHid : PemindaiBarcode {
    private val penampung = StringBuilder()
    private var penerima: ((String) -> Unit)? = null

    override fun mulai(onHasilMentah: (String) -> Unit) {
        penampung.clear()
        penerima = onHasilMentah
    }

    override fun berhenti() {
        penampung.clear()
        penerima = null
    }

    /**
     * Meneruskan event tombol perangkat keras dari Activity/View.
     * Mengembalikan `true` jika Enter sudah memicu pengiriman teks mentah.
     */
    fun tanganiKeyEvent(event: KeyEvent): Boolean {
        val aktif = penerima ?: return false
        if (event.action != KeyEvent.ACTION_DOWN) return false
        if (event.keyCode == KeyEvent.KEYCODE_ENTER || event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER) {
            val hasil = penampung.toString()
            penampung.clear()
            aktif(hasil)
            return true
        }
        val ch = event.unicodeChar
        if (ch != 0) {
            penampung.append(ch.toChar())
        }
        return false
    }
}

/**
 * Pembungkus tipis **ML Kit Barcode Scanning bundled** (offline, tanpa Play Services).
 * Tidak melakukan validasi atau pencocokan; hanya mengirim `rawValue` mentah ke Rust.
 */
class PemindaiMlKitBundled : PemindaiBarcode {
    private val klien by lazy { BarcodeScanning.getClient() }
    private var penerima: ((String) -> Unit)? = null

    override fun mulai(onHasilMentah: (String) -> Unit) {
        penerima = onHasilMentah
    }

    fun prosesGambar(inputImage: InputImage, onSelesai: () -> Unit) {
        val aktif = penerima
        if (aktif == null) {
            onSelesai()
            return
        }
        klien.process(inputImage)
            .addOnSuccessListener { daftar ->
                val teks = daftar.firstOrNull()?.rawValue
                if (teks != null) {
                    aktif(teks)
                }
            }
            .addOnCompleteListener { onSelesai() }
    }

    override fun berhenti() {
        penerima = null
        klien.close()
    }
}
