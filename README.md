# Monrusy

Pantau server Linux dan Windows dari terminal atau Telegram. Monrusy mencatat CPU, RAM, disk, trafik jaringan, dan uptime. **Monitoring dan peringatan berjalan tanpa token AI.** Model hanya dipanggil saat kamu meminta analisis.

[Diagram alur](docs/alur.md) · [Panduan konfigurasi](docs/operasi.md) · [API gateway](docs/operasi.md#api-v1)

## Coba langsung

Jika `monrusy` sudah ada di PATH, jalankan perintah ini untuk melihat kondisi mesin sekarang.

```sh
monrusy tui --local
```

Mode lokal mengambil sampel setiap detik. Riwayat hanya tersedia selama sesi terminal. Kamu bisa langsung melihat delapan proses dengan penggunaan CPU tertinggi tanpa menyiapkan database, bot, atau API key.

| Tombol | Fungsi |
| --- | --- |
| `1` · `2` · `3` | Buka Ringkas, Riwayat, atau Proses. Saat membaca database, tab ketiga berisi Insiden. |
| `Tab` · `Shift+Tab` | Pindah tab |
| `←` · `→` | Pilih mesin di gateway |
| `↑` · `↓` · `Home` | Gulir atau kembali ke data terbaru |
| `?` · `q` | Lihat bantuan atau keluar |

## Instalasi

Unduh artefak untuk OS kamu dari [GitHub Actions](https://github.com/supertidakwow/monrusy/actions/workflows/ci.yml) atau build dari root repositori dengan Rust stable dan compiler C. Di Windows, gunakan MSVC Build Tools.

```sh
cargo build --release --locked -p monrusy
```

Tambahkan direktori `target/release` ke PATH atau panggil binary langsung dengan `./target/release/monrusy` di Linux dan `.\target\release\monrusy.exe` di Windows.

## Pilih cara memantau

```mermaid
flowchart TD
    A{"Perlu menyimpan riwayat atau menerima alert?"}
    A -->|Tidak| B["monrusy tui --local"]
    A -->|Ya| C{"Perlu satu bot untuk banyak mesin atau deteksi mati total?"}
    C -->|Tidak| D["Standalone di mesin yang dipantau"]
    C -->|Ya| E["Gateway di mesin terpisah"]
    F["Connect di tiap mesin"] -->|Metrik via HTTPS| E
    D --> G["SQLite lokal"]
    E --> H["SQLite dan dashboard privat"]
    D -.->|Opsional| I["Telegram per mesin"]
    E -.->|Opsional| J["Telegram terpusat"]
```

### Satu mesin

Jalankan panduan konfigurasi, pilih **1 — Standalone**, lalu tekan Enter untuk melewati fitur yang belum diperlukan.

```sh
monrusy init
monrusy doctor
monrusy start
```

Biarkan proses berjalan. Di terminal kedua, buka direktori yang sama dan jalankan `monrusy tui`. Sampel pertama muncul setelah sekitar 15 detik dengan pengaturan bawaan. Gunakan `monrusy status` untuk ringkasan teks.

Konfigurasi tersimpan di `monrusy.toml`. Lihat [contoh konfigurasi](monrusy.example.toml). Jika kamu mengaktifkan Telegram, atur `TELEGRAM_BOT_TOKEN` sebelum menjalankan `doctor`. Simpan semua kunci di lingkungan proses.

### Banyak mesin

Jalankan `monrusy init gateway.toml` dan pilih **3 — Gateway** di mesin pusat. Di setiap mesin yang dipantau, jalankan `monrusy init node.toml` dan pilih **2 — Connect**. Gunakan token unik per mesin dan HTTPS untuk koneksi jarak jauh.

Gateway dapat memperingatkan kamu saat mesin lain berhenti mengirim data. Jika mesin standalone mati total, bot di mesin itu juga berhenti. [Panduan gateway](docs/operasi.md#gateway-opsional) mencakup autentikasi, koneksi agen, dan dashboard.

## Telegram dan AI

Kirim `/start` untuk membuka menu bot. Di gateway, pilih mesin lewat `/servers`.

| Tujuan | Perintah |
| --- | --- |
| Periksa kondisi mesin | `/status`, `/top`, `/history` |
| Tinjau insiden | `/alerts`, `/incidents` |
| Ubah ambang atau jeda peringatan | `/rules disk 85`, `/mute 30m` |
| Kelola layanan yang diizinkan | `/services`, `/restart nginx`, `/audit` |
| Minta analisis AI | `/diagnose`, `/ask Kenapa CPU tinggi?`, `/analyze 1` |

Restart memerlukan izin lokal dan konfirmasi admin dalam 60 detik. AI hanya memberi saran. Pilih Ollama, OpenAI, OpenRouter, atau provider yang kompatibel dengan Chat Completions. Provider cloud dapat mengenakan biaya.

[Konfigurasi Telegram](docs/operasi.md#telegram) · [Izin restart](docs/operasi.md#restart-layanan) · [Provider AI](docs/operasi.md#ai-opsional) · [systemd dan Windows Service](docs/operasi.md#layanan-dan-pengujian)
