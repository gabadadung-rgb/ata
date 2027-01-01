//! Pembuat UUIDv7 (RFC 9562) 16 byte monotonik di `ata-core` (PR-2.7).
//!
//! Memakai `aws_lc_rs::rand::SystemRandom` yang sudah menjadi dependensi `ata-core`
//! (tanpa library baru, tanpa `unsafe`, dan tanpa `unwrap`/`expect`/`panic!`).

use std::sync::{Mutex, OnceLock};

use aws_lc_rs::rand::{SecureRandom, SystemRandom};

/// Kesalahan saat membangkitkan byte acak, membaca jam, atau mengunci state UUIDv7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorUuid {
    /// Sumber acak sistem gagal menghasilkan byte.
    AcakGagal,
    /// Jam dinding perangkat tidak valid untuk stempel waktu UUIDv7.
    JamTidakValid,
    /// Mutex internal sedang rusak (*poisoned*).
    KunciRusak,
}

impl std::fmt::Display for ErrorUuid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AcakGagal => f.write_str("gagal menghasilkan angka acak untuk UUIDv7"),
            Self::JamTidakValid => f.write_str("jam dinding tidak valid untuk UUIDv7"),
            Self::KunciRusak => f.write_str("kunci pembuat UUIDv7 tidak dapat digunakan"),
        }
    }
}

impl std::error::Error for ErrorUuid {}

struct StateUuidV7 {
    ms_terakhir: i64,
    urut_terakhir: u16,
}

/// Pembuat UUIDv7 RFC 9562 yang aman dipakai lintas thread dan monotonik per milidetik.
pub struct PembuatUuidV7 {
    state: Mutex<StateUuidV7>,
    rng: SystemRandom,
}

impl Default for PembuatUuidV7 {
    fn default() -> Self {
        Self::baru()
    }
}

impl PembuatUuidV7 {
    /// Membuat instance pembuat UUIDv7 baru.
    #[must_use]
    pub fn baru() -> Self {
        Self {
            state: Mutex::new(StateUuidV7 {
                ms_terakhir: -1,
                urut_terakhir: 0,
            }),
            rng: SystemRandom::new(),
        }
    }

    /// Membentuk UUIDv7 16 byte berdasarkan `sekarang_ms` (milidetik sejak epoch UTC).
    pub fn buat_bytes(&self, sekarang_ms: i64) -> Result<[u8; 16], ErrorUuid> {
        let mut acak = [0u8; 16];
        self.rng.fill(&mut acak).map_err(|_| ErrorUuid::AcakGagal)?;
        let acak_awal = (u16::from(acak[6]) << 8 | u16::from(acak[7])) & 0x07FF;

        let mut st = self.state.lock().map_err(|_| ErrorUuid::KunciRusak)?;
        let st_ref = &mut *st;
        let (ms, rand_a) = hitung_ms_dan_urut(
            sekarang_ms,
            &mut st_ref.ms_terakhir,
            &mut st_ref.urut_terakhir,
            acak_awal,
        );
        drop(st);

        Ok(format_uuid_v7_bytes(ms, rand_a, acak))
    }
}

/// Menghitung timestamp dan penghitung monotonik 12-bit (`rand_a`) untuk UUIDv7.
///
/// Perilaku sama persis dengan `PembuatUuidV7` di `PlatformKasir.kt` pada `main`:
/// - Jika `ms == ms_terakhir`: naikkan `urut_terakhir` (12-bit). Bila penuh (wrap ke 0),
///   geser `ms = ms_terakhir + 1` dan mulai ulang dari `acak_awal` (`0..0x0800`).
/// - Jika `ms < ms_terakhir` (jam mundur): tahan `ms = ms_terakhir` dan naikkan `urut_terakhir`.
/// - Jika `ms > ms_terakhir`: pakai `ms` baru dan `acak_awal`.
fn hitung_ms_dan_urut(
    sekarang_ms: i64,
    ms_terakhir: &mut i64,
    urut_terakhir: &mut u16,
    acak_awal: u16,
) -> (i64, u16) {
    let mut ms = sekarang_ms;
    let acak_terbatas = acak_awal & 0x07FF;
    let rand_a = if ms == *ms_terakhir {
        let next = (*urut_terakhir + 1) & 0x0FFF;
        if next == 0 {
            ms = ms_terakhir.saturating_add(1);
            *urut_terakhir = acak_terbatas;
            acak_terbatas
        } else {
            *urut_terakhir = next;
            next
        }
    } else if ms < *ms_terakhir {
        ms = *ms_terakhir;
        let next = (*urut_terakhir + 1) & 0x0FFF;
        *urut_terakhir = next;
        next
    } else {
        *urut_terakhir = acak_terbatas;
        acak_terbatas
    };
    *ms_terakhir = ms;
    (ms, rand_a)
}

/// Menyusun 16 byte UUIDv7 (48-bit timestamp big-endian, versi `7`, 12-bit `rand_a`,
/// varian RFC 9562 `10xxxxxx`, dan sisa bit acak).
#[must_use]
pub fn format_uuid_v7_bytes(ms: i64, rand_a: u16, mut hasil: [u8; 16]) -> [u8; 16] {
    let ms_u64 = ms.max(0).cast_unsigned();
    hasil[0] = ((ms_u64 >> 40) & 0xFF) as u8;
    hasil[1] = ((ms_u64 >> 32) & 0xFF) as u8;
    hasil[2] = ((ms_u64 >> 24) & 0xFF) as u8;
    hasil[3] = ((ms_u64 >> 16) & 0xFF) as u8;
    hasil[4] = ((ms_u64 >> 8) & 0xFF) as u8;
    hasil[5] = (ms_u64 & 0xFF) as u8;

    // 4-bit versi (7 = 0111) + 4-bit teratas rand_a.
    hasil[6] = 0x70 | (((rand_a >> 8) & 0x0F) as u8);
    // 8-bit terbawah rand_a.
    hasil[7] = (rand_a & 0xFF) as u8;
    // 2-bit varian RFC 9562 (10xxxxxx).
    hasil[8] = (hasil[8] & 0x3F) | 0x80;
    hasil
}

static PEMBUAT_GLOBAL: OnceLock<PembuatUuidV7> = OnceLock::new();

/// Membentuk UUIDv7 baru menggunakan pembuat global yang monotonik sepanjang proses.
pub fn buat_uuid_v7_baru(sekarang_ms: i64) -> Result<[u8; 16], ErrorUuid> {
    PEMBUAT_GLOBAL
        .get_or_init(PembuatUuidV7::baru)
        .buat_bytes(sekarang_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuidv7_versi_7_varian_rfc9562_dan_timestamp_big_endian() {
        let ms = 1_766_672_000_123_i64;
        let bytes = format_uuid_v7_bytes(ms, 0x0ABC, [0xFF; 16]);
        assert_eq!(bytes.len(), 16);
        assert_eq!((bytes[6] & 0xF0) >> 4, 7);
        assert_eq!(bytes[6] & 0x0F, 0x0A);
        assert_eq!(bytes[7], 0xBC);
        assert_eq!((bytes[8] & 0xC0) >> 6, 2);

        let ms_kembali = (u64::from(bytes[0]) << 40)
            | (u64::from(bytes[1]) << 32)
            | (u64::from(bytes[2]) << 24)
            | (u64::from(bytes[3]) << 16)
            | (u64::from(bytes[4]) << 8)
            | u64::from(bytes[5]);
        assert_eq!(ms_kembali, ms as u64);
    }

    #[test]
    fn uuidv7_monotonik_dalam_ms_sama_jam_mundur_dan_wrap_12bit() {
        let pembuat = PembuatUuidV7::baru();
        let mut hasil = Vec::new();
        for _ in 0..100 {
            hasil.push(pembuat.buat_bytes(1_766_672_000_000).unwrap());
        }
        // Jam mundur 500 ms tetap wajib naik.
        for _ in 0..10 {
            hasil.push(pembuat.buat_bytes(1_766_671_999_500).unwrap());
        }
        // Jam maju 10 ms.
        for _ in 0..10 {
            hasil.push(pembuat.buat_bytes(1_766_672_000_010).unwrap());
        }
        for pasangan in hasil.windows(2) {
            assert!(pasangan[0] < pasangan[1], "UUIDv7 wajib urut naik");
        }

        // Uji wrap penghitung 12-bit: 0x0FFF + 1 -> 0 -> ms geser +1.
        let mut ms_terakhir = 1_000_i64;
        let mut urut_terakhir = 0x0FFF_u16;
        let (ms_baru, rand_baru) =
            hitung_ms_dan_urut(1_000, &mut ms_terakhir, &mut urut_terakhir, 0x0123);
        assert_eq!(ms_baru, 1_001);
        assert_eq!(rand_baru, 0x0123);
        assert_eq!(ms_terakhir, 1_001);
        assert_eq!(urut_terakhir, 0x0123);
    }
}
