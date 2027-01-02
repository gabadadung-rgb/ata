package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiFilterBarangV10
import uniffi.ata_ffi.FfiHakMenuPengguna
import uniffi.ata_ffi.FfiRingkasanFilterBarang

/**
 * Bilah aksi cepat sesuai tata letak `ata-pos-ultimate-v10.html`.
 * Hanya tombol yang **sudah siap** yang ditampilkan (`Nota` dan `Suara` disembunyikan
 * sampai ADR-0056 Bagian B disetujui pemilik).
 */
@Composable
fun BarisAksiCepatV10(
    hakMenu: FfiHakMenuPengguna,
    onScan: () -> Unit,
    onImpor: () -> Unit,
    onEkspor: () -> Unit,
    onBukaCadanganKeamanan: () -> Unit,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        TombolAksiV10("Scan", "btn_scan_barcode_cari", Modifier.weight(1f), onScan)
        if (hakMenu.apakahOwner || hakMenu.bolehKelolaBarang) {
            TombolAksiV10("Impor", "btn_impor_cepat", Modifier.weight(1f), onImpor)
            TombolAksiV10("Ekspor", "btn_ekspor_cepat", Modifier.weight(1f), onEkspor)
            TombolAksiV10("Keamanan", "btn_menu_keamanan", Modifier.weight(1.15f), onBukaCadanganKeamanan)
        }
    }
}

@Composable
private fun TombolAksiV10(
    label: String,
    tag: String,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = Color(0xFFF8FAFC),
        border = BorderStroke(1.dp, AtaBorder),
        modifier = modifier
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Text(
            text = label,
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.SemiBold,
            fontSize = 11.sp,
            color = AtaSlateDark,
            maxLines = 1,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 9.dp),
        )
    }
}

/**
 * Filter tersegmentasi **`Aktif` / `Tipis` / `Exp` / `Arsip`** sesuai acuan v10.
 * Jumlah tiap segmen dihitung 100% di `ata-core`.
 */
@Composable
fun BarisFilterBarangV10(
    filterAktif: FfiFilterBarangV10,
    ringkasan: FfiRingkasanFilterBarang,
    onPilihFilter: (FfiFilterBarangV10) -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = Color(0xFFF1F5F9),
        modifier = Modifier
            .fillMaxWidth()
            .testTag("baris_filter_barang_v10"),
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(2.dp),
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(3.dp),
        ) {
            SegmenFilter("Aktif (${ringkasan.aktif})", filterAktif == FfiFilterBarangV10.AKTIF, "filter_aktif", Modifier.weight(1f)) {
                onPilihFilter(FfiFilterBarangV10.AKTIF)
            }
            SegmenFilter("Tipis (${ringkasan.tipis})", filterAktif == FfiFilterBarangV10.TIPIS, "filter_tipis", Modifier.weight(1f)) {
                onPilihFilter(FfiFilterBarangV10.TIPIS)
            }
            SegmenFilter("Exp (${ringkasan.exp})", filterAktif == FfiFilterBarangV10.EXP, "filter_exp", Modifier.weight(1f)) {
                onPilihFilter(FfiFilterBarangV10.EXP)
            }
            SegmenFilter("Arsip (${ringkasan.arsip})", filterAktif == FfiFilterBarangV10.ARSIP, "filter_arsip", Modifier.weight(1f)) {
                onPilihFilter(FfiFilterBarangV10.ARSIP)
            }
        }
    }
}

@Composable
private fun SegmenFilter(
    label: String,
    aktif: Boolean,
    tag: String,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(9.dp),
        color = if (aktif) Color.White else Color.Transparent,
        shadowElevation = if (aktif) 1.dp else 0.dp,
        modifier = modifier
            .clip(RoundedCornerShape(9.dp))
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Row(
            horizontalArrangement = Arrangement.Center,
            modifier = Modifier.padding(horizontal = 4.dp, vertical = 6.dp),
        ) {
            Text(
                text = label,
                fontFamily = PlusJakartaSans,
                fontWeight = if (aktif) FontWeight.Bold else FontWeight.Medium,
                fontSize = 10.5.sp,
                color = if (aktif) AtaSlateDark else AtaSlateMuted,
                maxLines = 1,
            )
        }
    }
}

/**
 * Menu tersendiri **Cadangan & Keamanan** (dipisah dari form Tambah Barang sesuai instruksi pemilik).
 * Memuat akses ke Cadangan & Kode Pemulihan, Karyawan, dan Margin Owner.
 */
@Composable
fun DialogCadanganKeamanan(
    hakMenu: FfiHakMenuPengguna,
    onBukaCsvCadangan: () -> Unit,
    onBukaKaryawan: () -> Unit,
    onBukaMargin: () -> Unit,
    onTutup: () -> Unit,
) {
    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .testTag("dialog_cadangan_keamanan"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.padding(18.dp),
            ) {
                Text(
                    text = "Cadangan & Keamanan",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )
                Text(
                    text = "Menu terpisah untuk cadangan penuh ATABKP02, Kode Pemulihan, delegasi karyawan, dan kunci margin owner.",
                    fontFamily = PlusJakartaSans,
                    fontSize = 11.5.sp,
                    color = AtaSlateMuted,
                )
                OutlinedButton(
                    onClick = {
                        onTutup()
                        onBukaCsvCadangan()
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_csv_cadangan"),
                ) {
                    Text("Cadangan & Kode Pemulihan")
                }
                if (hakMenu.bolehKelolaKaryawan) {
                    OutlinedButton(
                        onClick = {
                            onTutup()
                            onBukaKaryawan()
                        },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_karyawan"),
                    ) {
                        Text("Karyawan & Izin")
                    }
                }
                if (hakMenu.bolehLihatMargin) {
                    OutlinedButton(
                        onClick = {
                            onTutup()
                            onBukaMargin()
                        },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_margin_owner"),
                    ) {
                        Text("Margin Owner")
                    }
                }
                Spacer(modifier = Modifier.width(1.dp))
                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_keamanan"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
