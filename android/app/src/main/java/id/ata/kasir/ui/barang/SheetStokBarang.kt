package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiBarisMutasiStok
import uniffi.ata_ffi.FfiRingkasanStokBarang

/**
 * Sheet tipis kelola stok barang (`PR 1d`).
 * Tampilan stok bertingkat, saldo, batas minimum, dan peringatan seluruhnya berasal dari `ata-core`.
 */
@Composable
fun SheetStokBarang(
    barang: FfiBarangDenganSatuanView,
    ringkasan: FfiRingkasanStokBarang?,
    mutasi: List<FfiBarisMutasiStok>,
    sesiAktif: Boolean,
    pesanError: String?,
    pesanSukses: String?,
    onTutup: () -> Unit,
    onCatatMutasi: (jumlahTeks: String, jenis: String, catatan: String, pin: String) -> Unit,
    onAturMinimum: (minimumTeks: String, pin: String) -> Unit,
) {
    var jumlahTeks by remember { mutableStateOf("") }
    var catatan by remember { mutableStateOf("") }
    var minimumTeks by remember { mutableStateOf("") }
    var pin by remember { mutableStateOf("") }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 620.dp)
                .testTag("sheet_stok_barang"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .padding(18.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = "Stok: ${barang.name}",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )

                if (ringkasan != null) {
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = if (ringkasan.peringatanMinus || ringkasan.peringatanMenipis) AtaAmberBg else Color.White,
                        border = BorderStroke(
                            1.dp,
                            if (ringkasan.peringatanMinus || ringkasan.peringatanMenipis) AtaAmberBorder else AtaBorder,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(modifier = Modifier.padding(12.dp)) {
                            Text(
                                text = "Saldo bertingkat: ${ringkasan.stokTampil}",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Bold,
                                fontSize = 14.sp,
                                color = AtaInk,
                                modifier = Modifier.testTag("teks_stok_bertingkat"),
                            )
                            if (ringkasan.pesanPeringatan.isNotEmpty()) {
                                Spacer(modifier = Modifier.height(4.dp))
                                Text(
                                    text = ringkasan.pesanPeringatan,
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 12.sp,
                                    color = if (ringkasan.peringatanMinus) AtaRed else AtaAmberText,
                                    modifier = Modifier.testTag("peringatan_stok_barang"),
                                )
                            }
                        }
                    }
                }

                if (!sesiAktif) {
                    OutlinedTextField(
                        value = pin,
                        onValueChange = { pin = it },
                        label = { Text("PIN Owner (sekali per sesi)") },
                        visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("input_pin_stok"),
                    )
                }

                OutlinedTextField(
                    value = jumlahTeks,
                    onValueChange = { jumlahTeks = it },
                    label = { Text("Jumlah satuan dasar (mis. 35 atau -5)") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_jumlah_stok"),
                )
                OutlinedTextField(
                    value = catatan,
                    onValueChange = { catatan = it },
                    label = { Text("Catatan mutasi") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_catatan_stok"),
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Button(
                        onClick = { onCatatMutasi(jumlahTeks, "stok_awal", catatan.ifBlank { "Stok awal" }, pin) },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("btn_simpan_stok_awal"),
                    ) {
                        Text("Stok Awal", fontSize = 12.sp)
                    }
                    OutlinedButton(
                        onClick = { onCatatMutasi(jumlahTeks, "koreksi", catatan.ifBlank { "Koreksi stok" }, pin) },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("btn_koreksi_stok"),
                    ) {
                        Text("Koreksi", fontSize = 12.sp)
                    }
                }

                OutlinedTextField(
                    value = minimumTeks,
                    onValueChange = { minimumTeks = it },
                    label = { Text("Batas stok minimum (satuan dasar)") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_stok_minimum"),
                )
                OutlinedButton(
                    onClick = { onAturMinimum(minimumTeks, pin) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_atur_stok_minimum"),
                ) {
                    Text("Simpan Stok Minimum")
                }

                if (!pesanError.isNullOrEmpty()) {
                    Text(pesanError, color = AtaRed, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }
                if (!pesanSukses.isNullOrEmpty()) {
                    Text(pesanSukses, color = AtaEmerald, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }

                Text(
                    text = "Riwayat Mutasi (${mutasi.size})",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 13.sp,
                    color = AtaInk,
                )
                if (mutasi.isEmpty()) {
                    Text(
                        text = "Belum ada mutasi stok.",
                        fontFamily = PlusJakartaSans,
                        fontSize = 12.sp,
                        color = AtaSlateMuted,
                    )
                } else {
                    mutasi.forEach { m ->
                        Text(
                            text = "• ${m.reasonKind}: ${m.deltaMilli} milli · ${m.note}",
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.5.sp,
                            color = AtaSlateMuted,
                        )
                    }
                }

                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_sheet_stok"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
