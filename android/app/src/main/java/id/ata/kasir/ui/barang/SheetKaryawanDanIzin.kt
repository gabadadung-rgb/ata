package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiItemMenungguDiperiksa
import uniffi.ata_ffi.FfiKaryawanDenganIzin

/**
 * Dialog owner untuk mengelola karyawan, izin delegasi, dan antrean "menunggu diperiksa" (`PR 4`).
 * Seluruh validasi peran, hashing PIN Argon2id, dan pencatatan rantai hash ada di `ata-core`.
 */
@Composable
fun SheetKaryawanDanIzin(
    daftarKaryawan: List<FfiKaryawanDenganIzin>,
    daftarReview: List<FfiItemMenungguDiperiksa>,
    pesanError: String?,
    pesanSukses: String?,
    onTutup: () -> Unit,
    onTambahKaryawan: (nama: String, peran: String, pinKaryawan: String, pinOwner: String) -> Unit,
    onAturIzin: (targetUserId: ByteArray, jenis: uniffi.ata_ffi.FfiJenisIzinDelegasi, aktif: Boolean, pinOwner: String) -> Unit,
    onSelesaikanReview: (itemId: Long, setujui: Boolean, pinOwner: String) -> Unit,
) {
    var nama by remember { mutableStateOf("") }
    var peran by remember { mutableStateOf("cashier") }
    var pinKaryawan by remember { mutableStateOf("") }
    var pinOwner by remember { mutableStateOf("") }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 640.dp)
                .testTag("sheet_karyawan_dan_izin"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .padding(18.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = "Karyawan, Izin & Pemeriksaan",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )

                OutlinedTextField(
                    value = pinOwner,
                    onValueChange = { pinOwner = it },
                    label = { Text("PIN Owner") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_pin_owner_karyawan"),
                )

                HorizontalDivider(color = AtaBorder)
                Text("Tambah Karyawan Baru", fontWeight = FontWeight.Bold, fontSize = 13.sp, color = AtaInk)
                OutlinedTextField(
                    value = nama,
                    onValueChange = { nama = it },
                    label = { Text("Nama Karyawan") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_nama_karyawan"),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { peran = "cashier" }) {
                        Text(if (peran == "cashier") "Kasir (Aktif)" else "Kasir", fontSize = 12.sp)
                    }
                    OutlinedButton(onClick = { peran = "supervisor" }) {
                        Text(if (peran == "supervisor") "Supervisor (Aktif)" else "Supervisor", fontSize = 12.sp)
                    }
                }
                OutlinedTextField(
                    value = pinKaryawan,
                    onValueChange = { pinKaryawan = it },
                    label = { Text("PIN Karyawan (6 digit)") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_pin_karyawan"),
                )
                Button(
                    onClick = { onTambahKaryawan(nama, peran, pinKaryawan, pinOwner) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_simpan_karyawan"),
                ) {
                    Text("Simpan Karyawan (Izin Awalnya Mati)")
                }

                if (!pesanError.isNullOrEmpty()) {
                    Text(pesanError, color = AtaRed, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }
                if (!pesanSukses.isNullOrEmpty()) {
                    Text(pesanSukses, color = AtaEmerald, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }

                HorizontalDivider(color = AtaBorder)
                Text(
                    text = "Daftar Karyawan (${daftarKaryawan.size})",
                    fontWeight = FontWeight.Bold,
                    fontSize = 13.sp,
                    color = AtaInk,
                )
                if (daftarKaryawan.isEmpty()) {
                    Text(
                        text = "Belum ada karyawan terdaftar.",
                        fontFamily = PlusJakartaSans,
                        fontSize = 12.sp,
                        color = AtaSlateMuted,
                    )
                } else {
                    daftarKaryawan.forEach { k ->
                        Surface(
                            shape = RoundedCornerShape(12.dp),
                            color = Color.White,
                            border = BorderStroke(1.dp, AtaBorder),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                                modifier = Modifier.padding(10.dp),
                            ) {
                                Text(
                                    text = "${k.name} (${k.role})",
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 13.sp,
                                    color = AtaInk,
                                )
                                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    OutlinedButton(
                                        onClick = { onAturIzin(k.userId, uniffi.ata_ffi.FfiJenisIzinDelegasi.TAMBAH_BARANG, !k.tambahBarang, pinOwner) },
                                        modifier = Modifier.testTag("btn_izin_tambah_${k.name}"),
                                    ) {
                                        Text(if (k.tambahBarang) "Tambah: ON" else "Tambah: OFF", fontSize = 11.sp)
                                    }
                                    OutlinedButton(
                                        onClick = { onAturIzin(k.userId, uniffi.ata_ffi.FfiJenisIzinDelegasi.ISI_MODAL, !k.isiHargaBeli, pinOwner) },
                                    ) {
                                        Text(if (k.isiHargaBeli) "Beli: ON" else "Beli: OFF", fontSize = 11.sp)
                                    }
                                    OutlinedButton(
                                        onClick = { onAturIzin(k.userId, uniffi.ata_ffi.FfiJenisIzinDelegasi.UBAH_HARGA, !k.ubahHarga, pinOwner) },
                                    ) {
                                        Text(if (k.ubahHarga) "Harga: ON" else "Harga: OFF", fontSize = 11.sp)
                                    }
                                }
                            }
                        }
                    }
                }

                HorizontalDivider(color = AtaBorder)
                Text(
                    text = "Menunggu Diperiksa (${daftarReview.size})",
                    fontWeight = FontWeight.Bold,
                    fontSize = 13.sp,
                    color = AtaInk,
                    modifier = Modifier.testTag("judul_menunggu_diperiksa"),
                )
                if (daftarReview.isEmpty()) {
                    Text(
                        text = "Tidak ada aksi menunggu diperiksa.",
                        fontFamily = PlusJakartaSans,
                        fontSize = 12.sp,
                        color = AtaSlateMuted,
                    )
                } else {
                    daftarReview.forEach { item ->
                        Surface(
                            shape = RoundedCornerShape(12.dp),
                            color = Color.White,
                            border = BorderStroke(1.dp, AtaBorder),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                                modifier = Modifier.padding(10.dp),
                            ) {
                                Text(item.summary, fontSize = 12.5.sp, color = AtaInk)
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Button(onClick = { onSelesaikanReview(item.id, true, pinOwner) }) {
                                        Text("Setujui", fontSize = 11.sp)
                                    }
                                    OutlinedButton(onClick = { onSelesaikanReview(item.id, false, pinOwner) }) {
                                        Text("Tolak", fontSize = 11.sp)
                                    }
                                }
                            }
                        }
                    }
                }

                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_karyawan"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
