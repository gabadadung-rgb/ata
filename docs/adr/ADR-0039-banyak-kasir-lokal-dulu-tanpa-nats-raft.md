# ADR-0039: Banyak Kasir Lokal Dulu (LAN + Bluetooth + Estafet) Tanpa NATS, Raft, dan Jatah Offline di MVP

- **Tanggal:** 2026-12-29
- **Status:** Disetujui pemilik
- **Disetujui oleh:** Pemilik proyek (2026-12-29)
- **Acuan:** `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md`, `docs/rencana-pembuktian-banyak-kasir.md`, `docs/ROADMAP.md`
- **Menggantikan sementara (untuk cakupan MVP):** bagian hub **NATS** di `docs/Rancangan_Ata_revisi.md` bagian 4 dan 6, serta status luar-MVP retur di `ADR-0007` dan cetak printer fisik di `ADR-0012` (ADR lama tidak diubah).

## Konteks

Toko sasaran (grosir sembako dan warung eceran) sering mengalami **mati listrik** dan **hilang sinyal internet**, serta membutuhkan **lebih dari 5 HP kasir aktif bersamaan** (rancang untuk 10 HP, uji 5–8 HP asli). Pemilik mengarahkan agar MVP benar-benar siap dipakai operasional toko tanpa menyetel HP induk maupun pengaturan sinkronisasi.

## Keputusan

1. **Arsitektur MVP — lokal dulu, baru cloud:**
   - Semua HP setara; tidak ada HP induk permanen.
   - Catatan bersifat *append-only* (`command_id`, `device_seq`, rantai hash BLAKE3, tanda tangan Ed25519 per perintah, dan *ciphertext* untuk bidang sensitif seperti `harga_beli` / `harga_setor`).
   - Stok dihitung dari mutasi, bukan menimpa angka stok akhir.
   - HP bertukar catatan secara otomatis lewat **LAN (router/hotspot) dan Bluetooth**.
   - HP yang mendapat sinyal internet meneruskan (*relay*) catatan HP lain ke server. HP perantara hanya menjadi kurir buta.
   - Antrean di HP **hanya boleh dibuang** setelah `device_seq <= durable_seq` dari server untuk `device_id` asalnya. Salinan di HP lain tidak dihitung aman.
2. **NATS, Raft/koordinator LAN, dan jatah offline keluar dari MVP:**
   - Ketiganya dipindah ke tahap **Pengembangan** (`docs/ROADMAP.md` Bagian B).
   - Server menjadi wasit tunggal saat online. Penjualan tunai biasa tidak pernah menunggu siapa pun.
   - Hub lokal opsional baru dipertimbangkan bila uji lapangan membuktikan perlu (rencana mundur pada `docs/rencana-pembuktian-banyak-kasir.md`).
3. **Otorisasi aksi berbatas saat offline (kasbon, retur, saldo agen):**
   - **PIN pemilik** selalu berlaku (tanpa batas tambahan sistem).
   - **PIN supervisor offline** **aktif sebagai fitur** dengan batas nominal yang diatur pemilik — **nilai bawaan `Rp 0`** (mati sampai pemilik menaikkannya). Di atas batas tetap wajib PIN pemilik.
   - Layar selalu menampilkan peringatan bahwa data mungkin belum terbaru. Bentrok yang terdeteksi saat data sampai di server **tidak dihapus** dan wajib ditandai untuk diperiksa pemilik.
4. **Kandidat teknologi Bluetooth/Wi-Fi Android untuk uji `4M.1`:**
   - Bandingkan **kandidat bawaan Android** (`NSD/Socket LAN` + `Bluetooth Classic/BLE`) dengan **`Google Nearby Connections`** pada **purwarupa buangan di luar repo utama** (data palsu + server tiruan penerima titipan).
   - Belum ada library baru yang ditambahkan ke repo utama sampai uji `4M.1` lulus dan ADR pemilihan library disetujui.
5. **Gerbang wajib sebelum skema dikunci:**
   - Model TLA+ (`tla/BanyakKasir.tla`) dan percobaan fisik **5–8 HP asli** (`U1`–`U12`, 10 kriteria lulus) pada `4M.1` **wajib lulus sebelum skema stok, kasbon, dan retur dikunci**.
   - Urutan pengerjaan `4M.1`: **model TLA+ dulu**, lalu **lapor rencana purwarupa buangan** sebelum menulis kode purwarupa.
6. **Status RFC lain:** `RFC-0019` s/d `RFC-0022` **tetap berstatus `Usulan`** (belum disetujui oleh ADR ini).

## Alasan

- Lebih sederhana, lebih tahan mati listrik/hilang sinyal, dan tidak menuntut perangkat hub khusus maupun kerumitan Raft/kuorum di MVP.
- Memisahkan purwarupa buangan di luar repo menjaga kode utama tetap bersih dan bebas library tak terpakai sebelum bukti lapangan tersedia.
- Bawaan `Rp 0` untuk PIN supervisor offline memberi pilihan fleksibel bagi pemilik tanpa membuka celah kerugian secara diam-diam.

## Akibat

- `docs/Rancangan_Ata_revisi.md` bagian 4 & 6 tidak lagi mewajibkan NATS untuk MVP (akan ditinjau ulang bila hub opsional diperlukan di Pengembangan).
- Penguncian skema stok (`4E`), kasbon (`4D.1`), dan retur (`4D.4`) menunggu kelulusan `4M.1`.
- Setelah `4M.1` selesai, perlu ADR baru untuk: (a) pilihan library/API Bluetooth & Wi-Fi Android, dan (b) format tanda tangan per perintah, estafet server, serta `store_device_roster`.
