package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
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
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiStatusMarginOwner

/**
 * Dialog khusus owner untuk menyalakan kunci margin owner dan membuka `harga_beli` + `margin`
 * per barang setelah verifikasi PIN (`PR 5`, `ADR-0055`).
 */
@Composable
fun SheetMarginOwner(
    kunciMarginAktif: Boolean,
    daftarBarang: List<FfiBarangDenganSatuanView>,
    hasilMarginPerProduk: Map<String, FfiStatusMarginOwner>,
    pesanError: String?,
    pesanSukses: String?,
    formatRupiah: (Long) -> String,
    onTutup: () -> Unit,
    onNyalakanKunci: (pinOwner: String) -> Unit,
    onBukaMarginBarang: (productId: ByteArray, skuKey: String, pinOwner: String) -> Unit,
) {
    var pinOwner by remember { mutableStateOf("") }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 620.dp)
                .testTag("sheet_margin_owner"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .padding(18.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = "Margin Owner (Terenkripsi)",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )
                Text(
                    text = "Kunci privat dilindungi Android Keystore + PIN owner. Karyawan tidak pernah menerima angka maupun petunjuk modal.",
                    fontFamily = PlusJakartaSans,
                    fontSize = 11.5.sp,
                    color = AtaSlateMuted,
                )

                OutlinedTextField(
                    value = pinOwner,
                    onValueChange = { pinOwner = it },
                    label = { Text("PIN Owner") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_pin_margin_owner"),
                )

                if (!kunciMarginAktif) {
                    Button(
                        onClick = { onNyalakanKunci(pinOwner) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_nyalakan_margin"),
                    ) {
                        Text("Nyalakan Kunci Margin Owner")
                    }
                } else {
                    Text(
                        text = "Kunci Margin: Aktif",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.5.sp,
                        color = AtaEmerald,
                        modifier = Modifier.testTag("status_kunci_margin_aktif"),
                    )
                    if (daftarBarang.isEmpty()) {
                        Text(
                            text = "Belum ada barang untuk diperiksa marginnya.",
                            fontFamily = PlusJakartaSans,
                            fontSize = 12.sp,
                            color = AtaSlateMuted,
                        )
                    } else {
                        daftarBarang.forEach { barang ->
                            val hasil = hasilMarginPerProduk[barang.sku]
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
                                        text = "${barang.name} (${barang.sku})",
                                        fontWeight = FontWeight.SemiBold,
                                        fontSize = 13.sp,
                                        color = AtaInk,
                                    )
                                    when (hasil) {
                                        is FfiStatusMarginOwner.Tersedia -> {
                                            Text(
                                                text = "Beli: Rp ${formatRupiah(hasil.hargaBeliRp)} · Jual: Rp ${formatRupiah(hasil.hargaJualRp)} · Margin: Rp ${formatRupiah(hasil.marginRp)}",
                                                fontSize = 12.sp,
                                                color = AtaEmerald,
                                                modifier = Modifier.testTag("teks_margin_${barang.sku}"),
                                            )
                                        }
                                        is FfiStatusMarginOwner.BelumBisaDibaca -> {
                                            Text(
                                                text = hasil.keterangan,
                                                fontSize = 12.sp,
                                                color = AtaSlateMuted,
                                                modifier = Modifier.testTag("teks_margin_${barang.sku}"),
                                            )
                                        }
                                        null -> Unit
                                    }
                                    OutlinedButton(
                                        onClick = { onBukaMarginBarang(barang.productId, barang.sku, pinOwner) },
                                        modifier = Modifier.testTag("btn_buka_margin_${barang.sku}"),
                                    ) {
                                        Text("Buka Margin", fontSize = 12.sp)
                                    }
                                }
                            }
                        }
                    }
                }

                if (!pesanError.isNullOrEmpty()) {
                    Text(pesanError, color = AtaRed, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }
                if (!pesanSukses.isNullOrEmpty()) {
                    Text(pesanSukses, color = AtaEmerald, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }

                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_margin_owner"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
