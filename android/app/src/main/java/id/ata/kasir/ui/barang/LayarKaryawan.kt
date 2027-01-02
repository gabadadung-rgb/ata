package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiItemMenungguDiperiksa

/**
 * Layar tipis owner menambah karyawan dan memeriksa antrean "menunggu diperiksa" (`PR 4`).
 * Seluruh validasi peran, hashing PIN Argon2id, dan pencatatan rantai hash berada di `ata-core`.
 */
@Composable
fun LayarKaryawan(
    daftarReview: List<FfiItemMenungguDiperiksa>,
    onTambahKaryawan: (nama: String, peran: String, pinKaryawan: String, pinOwner: String) -> Unit,
    onSelesaikanReview: (itemId: Long, setujui: Boolean, pinOwner: String) -> Unit,
) {
    var nama by remember { mutableStateOf("") }
    var peran by remember { mutableStateOf("cashier") }
    var pinKaryawan by remember { mutableStateOf("") }
    var pinOwner by remember { mutableStateOf("") }

    Column(
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier
            .fillMaxWidth()
            .padding(16.dp),
    ) {
        Text(
            text = "Tambah Karyawan",
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.Bold,
            fontSize = 16.sp,
            color = AtaInk,
        )
        OutlinedTextField(
            value = nama,
            onValueChange = { nama = it },
            label = { Text("Nama Karyawan") },
            modifier = Modifier.fillMaxWidth(),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { peran = "cashier" }) {
                Text(if (peran == "cashier") "Kasir (Aktif)" else "Kasir")
            }
            OutlinedButton(onClick = { peran = "supervisor" }) {
                Text(if (peran == "supervisor") "Supervisor (Aktif)" else "Supervisor")
            }
        }
        OutlinedTextField(
            value = pinKaryawan,
            onValueChange = { pinKaryawan = it },
            label = { Text("PIN Karyawan") },
            visualTransformation = PasswordVisualTransformation(),
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = pinOwner,
            onValueChange = { pinOwner = it },
            label = { Text("PIN Owner") },
            visualTransformation = PasswordVisualTransformation(),
            modifier = Modifier.fillMaxWidth(),
        )
        Button(
            onClick = { onTambahKaryawan(nama, peran, pinKaryawan, pinOwner) },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("Simpan Karyawan (Semua Izin Awalnya Mati)")
        }

        Text(
            text = "Menunggu Diperiksa",
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.Bold,
            fontSize = 15.sp,
            color = AtaInk,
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
                        modifier = Modifier.padding(12.dp),
                    ) {
                        Text(
                            text = item.summary,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 13.sp,
                            color = AtaInk,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = { onSelesaikanReview(item.id, true, pinOwner) }) {
                                Text("Setujui")
                            }
                            OutlinedButton(onClick = { onSelesaikanReview(item.id, false, pinOwner) }) {
                                Text("Tolak")
                            }
                        }
                    }
                }
            }
        }
    }
}
