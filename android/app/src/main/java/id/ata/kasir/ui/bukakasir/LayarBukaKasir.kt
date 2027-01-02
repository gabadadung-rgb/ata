package id.ata.kasir.ui.bukakasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.R
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LatarIlustrasiUmkm
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.NavigasiBawahAta
import id.ata.kasir.ui.komponen.TitikStatusKoneksi
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiViewState

private val NOMINAL_CEPAT = listOf(0L, 100_000L, 200_000L, 500_000L)

@Composable
fun LayarBukaKasir(
    viewState: FfiViewState,
    dataTerenkripsi: Boolean,
    modeLatihanAktif: Boolean,
    modalAwalDibukaTeks: String?,
    pesanError: String?,
    formatRupiah: (Long) -> String,
    formatDigitModal: (String) -> String,
    onBukaShift: (String) -> Unit,
    onHapusError: () -> Unit,
    onKeluar: () -> Unit,
    onPilihLayar: (FfiScreen) -> Unit = {},
) {
    var inputDigit by remember { mutableStateOf("0") }
    val tampilanRupiah = formatDigitModal(inputDigit)
    val namaKasir = viewState.cashier?.name ?: ""

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White),
    ) {
        LatarIlustrasiUmkm(modifier = Modifier.align(Alignment.BottomCenter))

        Column(
            verticalArrangement = Arrangement.SpaceBetween,
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(horizontal = 24.dp, vertical = 16.dp),
        ) {
            // Header: logo ata ringkas + badge LATIHAN (bila aktif di debug) + titik koneksi + Keluar
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    LogoAta(ukuranIkon = 30.dp, ukuranTeks = 24.sp)
                    if (modeLatihanAktif) {
                        Spacer(modifier = Modifier.width(8.dp))
                        Text(
                            text = "LATIHAN",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            letterSpacing = 0.8.sp,
                            color = AtaAmberText,
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(AtaAmberBg)
                                .border(1.dp, AtaAmberBorder, RoundedCornerShape(999.dp))
                                .padding(horizontal = 8.dp, vertical = 3.dp),
                        )
                    }
                }

                Row(verticalAlignment = Alignment.CenterVertically) {
                    TitikStatusKoneksi(terhubung = viewState.sync.connected)
                    Spacer(modifier = Modifier.width(10.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable(onClick = onKeluar)
                            .padding(horizontal = 10.dp, vertical = 6.dp)
                            .testTag("btn_keluar"),
                    ) {
                        Image(
                            painter = painterResource(id = R.drawable.ic_ata_logout),
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(modifier = Modifier.width(4.dp))
                        Text(
                            text = "Keluar",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.5.sp,
                            color = AtaSlateMuted,
                        )
                    }
                }
            }

            // Konten Utama
            Column(
                verticalArrangement = Arrangement.Center,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = "Siap membuka shift",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Medium,
                    fontSize = 13.sp,
                    color = AtaSlateMuted,
                )
                Spacer(modifier = Modifier.height(4.dp))
                Text(
                    text = "Halo, $namaKasir",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 24.sp,
                    letterSpacing = (-0.6).sp,
                    color = AtaSlateDark,
                    modifier = Modifier.testTag("teks_sapaan_kasir"),
                )
                Spacer(modifier = Modifier.height(24.dp))

                Surface(
                    shape = RoundedCornerShape(16.dp),
                    color = Color.White.copy(alpha = 0.96f),
                    border = BorderStroke(1.dp, AtaBorder),
                    shadowElevation = 3.dp,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(modifier = Modifier.padding(20.dp)) {
                        Text(
                            text = "Modal Awal",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.5.sp,
                            color = AtaSlateMuted,
                        )
                        Spacer(modifier = Modifier.height(8.dp))

                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(56.dp)
                                .clip(RoundedCornerShape(12.dp))
                                .background(AtaSurfaceSoft)
                                .border(1.dp, AtaBorder, RoundedCornerShape(12.dp))
                                .padding(horizontal = 16.dp),
                        ) {
                            Text(
                                text = "Rp",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 15.sp,
                                color = AtaSlateHint,
                            )
                            Spacer(modifier = Modifier.width(12.dp))
                            BasicTextField(
                                value = tampilanRupiah.ifEmpty { inputDigit },
                                onValueChange = { mentah ->
                                    onHapusError()
                                    val hanyaDigit = mentah.filter { it.isDigit() }
                                    inputDigit = hanyaDigit.ifEmpty { "" }
                                },
                                singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                textStyle = TextStyle(
                                    fontFamily = PlusJakartaSans,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 20.sp,
                                    color = AtaInk,
                                ),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("input_modal_awal"),
                            )
                        }

                        if (tampilanRupiah.isNotEmpty()) {
                            Spacer(modifier = Modifier.height(6.dp))
                            Text(
                                text = "Rp $tampilanRupiah",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Medium,
                                fontSize = 12.5.sp,
                                color = AtaSlateMuted,
                                modifier = Modifier.testTag("pratinjau_modal_rupiah"),
                            )
                        }

                        Spacer(modifier = Modifier.height(14.dp))

                        // Tombol nominal cepat (diformat oleh Rust)
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            NOMINAL_CEPAT.chunked(2).forEach { pasangan ->
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    pasangan.forEach { nominal ->
                                        val teksNominal = nominal.toString()
                                        val terpilih = inputDigit == teksNominal
                                        val labelChip = "Rp ${formatRupiah(nominal)}"
                                        Surface(
                                            shape = RoundedCornerShape(12.dp),
                                            color = if (terpilih) AtaSlateDark else Color.White,
                                            border = BorderStroke(
                                                1.dp,
                                                if (terpilih) AtaSlateDark else AtaBorder,
                                            ),
                                            modifier = Modifier
                                                .weight(1f)
                                                .height(40.dp)
                                                .clip(RoundedCornerShape(12.dp))
                                                .clickable {
                                                    onHapusError()
                                                    inputDigit = teksNominal
                                                }
                                                .testTag("chip_modal_$nominal"),
                                        ) {
                                            Box(contentAlignment = Alignment.Center) {
                                                Text(
                                                    text = labelChip,
                                                    fontFamily = PlusJakartaSans,
                                                    fontWeight = FontWeight.SemiBold,
                                                    fontSize = 13.sp,
                                                    color = if (terpilih) Color.White else AtaSlateDark,
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        if (!pesanError.isNullOrEmpty()) {
                            Spacer(modifier = Modifier.height(12.dp))
                            Text(
                                text = pesanError,
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Medium,
                                fontSize = 12.5.sp,
                                color = AtaRed,
                                modifier = Modifier.testTag("pesan_error_modal"),
                            )
                        }
                    }
                }

                // Kartu hijau status shift berhasil dibuka (persis HTML)
                if (!modalAwalDibukaTeks.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(16.dp))
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = Color(0xFFECFDF5),
                        border = BorderStroke(1.dp, Color(0xFFA7F3D0)),
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("kartu_shift_berhasil"),
                    ) {
                        Column(modifier = Modifier.padding(16.dp)) {
                            Text(
                                text = "Shift berhasil dibuka",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 13.5.sp,
                                color = Color(0xFF064E3B),
                            )
                            Spacer(modifier = Modifier.height(2.dp))
                            Text(
                                text = "Modal awal laci tercatat Rp $modalAwalDibukaTeks.",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.Normal,
                                fontSize = 12.5.sp,
                                color = Color(0xFF047857),
                            )
                        }
                    }
                }

                Spacer(modifier = Modifier.height(24.dp))

                // Tombol Buka Shift di luar kartu putih (persis HTML)
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = AtaSlateDark,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .clickable { onBukaShift(inputDigit) }
                        .testTag("btn_buka_shift"),
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Text(
                            text = "Buka Shift",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 15.sp,
                            color = Color.White,
                        )
                    }
                }
            }

            Column(modifier = Modifier.fillMaxWidth()) {
                if (!modalAwalDibukaTeks.isNullOrEmpty()) {
                    NavigasiBawahAta(
                        layarAktif = FfiScreen.JUAL,
                        bolehKelolaBarang = viewState.cashier?.bolehKelolaBarang == true,
                        onPilihLayar = onPilihLayar,
                    )
                }
                FooterTerenkripsi(dataTerenkripsi = dataTerenkripsi)
            }
        }
    }
}
