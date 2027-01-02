package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.KeadaanFiturInventory
import id.ata.kasir.ui.komponen.DialogKodePemulihan
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiJenisIzinDelegasi

/**
 * Bilah tombol fitur Inventory `1d`, `2`, `3`, `4`, `5` yang seluruh hak tampilnya
 * berasal dari keputusan `ata-core` (`hakMenu`).
 */
@Composable
fun BarisAksiFiturBarang(
    fitur: KeadaanFiturInventory,
    onBukaScan: () -> Unit,
    onBukaCsvCadangan: () -> Unit,
    onBukaKaryawan: () -> Unit,
    onBukaMargin: () -> Unit,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
    ) {
        ChipAksiFitur(
            label = "Scan Barcode",
            tag = "btn_scan_barcode_cari",
            onClick = onBukaScan,
        )
        if (fitur.hakMenu.apakahOwner || fitur.hakMenu.bolehKelolaBarang) {
            ChipAksiFitur(
                label = "CSV & Cadangan",
                tag = "btn_csv_cadangan",
                onClick = onBukaCsvCadangan,
            )
        }
        if (fitur.hakMenu.bolehKelolaKaryawan) {
            ChipAksiFitur(
                label = "Karyawan",
                tag = "btn_karyawan",
                onClick = onBukaKaryawan,
            )
        }
        if (fitur.hakMenu.bolehLihatMargin) {
            ChipAksiFitur(
                label = "Margin",
                tag = "btn_margin_owner",
                onClick = onBukaMargin,
            )
        }
    }
}

@Composable
private fun ChipAksiFitur(
    label: String,
    tag: String,
    onClick: () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(10.dp),
        color = Color.White,
        border = BorderStroke(1.dp, AtaBorder),
        modifier = Modifier
            .clip(RoundedCornerShape(10.dp))
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Text(
            text = label,
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.SemiBold,
            fontSize = 11.5.sp,
            color = AtaSlateDark,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 7.dp),
        )
    }
}

/**
 * Kumpulan dialog fitur `1d`, `2`, `3`, `4`, `5` yang dibuka langsung dari Layar Barang.
 */
@Composable
fun DialogFiturBarangHost(
    fitur: KeadaanFiturInventory,
    daftarBarang: List<FfiBarangDenganSatuanView>,
    sesiAktif: Boolean,
    formatRupiah: (Long) -> String,
    barangStokDipilih: FfiBarangDenganSatuanView?,
    tampilScanCari: Boolean,
    tampilCsvCadangan: Boolean,
    tampilKaryawan: Boolean,
    tampilMargin: Boolean,
    onTutupStok: () -> Unit,
    onCatatMutasiStok: (ByteArray, String, String, String, String) -> Unit,
    onAturStokMinimum: (ByteArray, String, String) -> Unit,
    onKirimScanCari: (String) -> Unit,
    onTutupScanCari: () -> Unit,
    onTutupCsvCadangan: () -> Unit,
    onEksporCsv: () -> Unit,
    onImporCsv: (String, String) -> Unit,
    onTerbitkanKode: (String) -> Unit,
    onBuatCadangan: (String) -> ByteArray?,
    onPulihkanCadanganBytes: (ByteArray, String) -> Unit,
    onTutupDialogKode: () -> Unit,
    onTutupKaryawan: () -> Unit,
    onTambahKaryawan: (String, String, String, String) -> Unit,
    onAturIzin: (ByteArray, FfiJenisIzinDelegasi, Boolean, String) -> Unit,
    onSelesaikanReview: (Long, Boolean, String) -> Unit,
    onTutupMargin: () -> Unit,
    onNyalakanMargin: (String) -> Unit,
    onBukaMarginBarang: (ByteArray, String, String) -> Unit,
) {
    barangStokDipilih?.let { b ->
        SheetStokBarang(
            barang = b,
            ringkasan = fitur.ringkasanStokAktif,
            mutasi = fitur.riwayatMutasiAktif,
            sesiAktif = sesiAktif,
            pesanError = fitur.pesanErrorFitur,
            pesanSukses = fitur.pesanSuksesFitur,
            onTutup = onTutupStok,
            onCatatMutasi = { jml, jenis, cat, pin -> onCatatMutasiStok(b.productId, jml, jenis, cat, pin) },
            onAturMinimum = { min, pin -> onAturStokMinimum(b.productId, min, pin) },
        )
    }

    if (tampilScanCari) {
        DialogScanBarcode(
            judul = "Scan Barcode (Cari Barang)",
            pesanStatus = fitur.statusScanBarcode,
            onKirimBarcodeMentah = onKirimScanCari,
            onTutup = onTutupScanCari,
        )
    }

    if (tampilCsvCadangan) {
        SheetCsvDanCadangan(
            pengingatCadangan = fitur.pengingatCadangan,
            hasilCsvEkspor = fitur.hasilCsvEkspor,
            hasilCadanganRingkas = fitur.hasilCadanganRingkas,
            pesanError = fitur.pesanErrorFitur,
            pesanSukses = fitur.pesanSuksesFitur,
            onTutup = onTutupCsvCadangan,
            onEksporCsv = onEksporCsv,
            onImporCsv = onImporCsv,
            onTerbitkanKode = onTerbitkanKode,
            onBuatCadangan = onBuatCadangan,
            onPulihkanCadanganBytes = onPulihkanCadanganBytes,
        )
    }

    fitur.kodePemulihanTampil?.let { kode ->
        DialogKodePemulihan(
            kodePemulihan = kode,
            onSudahDisimpan = onTutupDialogKode,
        )
    }

    if (tampilKaryawan) {
        SheetKaryawanDanIzin(
            daftarKaryawan = fitur.daftarKaryawan,
            daftarReview = fitur.daftarReview,
            pesanError = fitur.pesanErrorFitur,
            pesanSukses = fitur.pesanSuksesFitur,
            onTutup = onTutupKaryawan,
            onTambahKaryawan = onTambahKaryawan,
            onAturIzin = onAturIzin,
            onSelesaikanReview = onSelesaikanReview,
        )
    }

    if (tampilMargin) {
        SheetMarginOwner(
            kunciMarginAktif = fitur.hakMenu.kunciMarginAktif,
            daftarBarang = daftarBarang,
            hasilMarginPerProduk = fitur.hasilMarginPerProduk,
            pesanError = fitur.pesanErrorFitur,
            pesanSukses = fitur.pesanSuksesFitur,
            formatRupiah = formatRupiah,
            onTutup = onTutupMargin,
            onNyalakanKunci = onNyalakanMargin,
            onBukaMarginBarang = onBukaMarginBarang,
        )
    }
}
