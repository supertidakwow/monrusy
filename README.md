# Monrusy

Pantau server Linux dan Windows dari terminal atau Telegram. Monrusy mencatat CPU, RAM, disk, trafik jaringan, dan uptime. **Monitoring dan peringatan berjalan tanpa token AI.** Model hanya dipanggil saat kamu meminta analisis.

[Diagram alur](docs/alur.md) · [Panduan konfigurasi](docs/operasi.md) · [API gateway](docs/operasi.md#api-v1)

![Panel monitor gateway dan chat AI berdampingan](docs/terminal.png)

*Tema pixel pada gateway dengan data simulasi. Warna latar mengikuti terminal kamu.*

## Pertama kali menjalankan Monrusy

Jalankan `monrusy` di terminal. Jika folder kerja belum memiliki `monrusy.toml`, pilih peran sebelum masuk dashboard.

| Pilihan | Fungsi |
| --- | --- |
| `1` Standalone | Pantau mesin ini secara mandiri. |
| `2` Agent | Kirim metrik ke gateway privat. |
| `3` Gateway | Kelola beberapa agen dari satu tempat. |

Panduan menyimpan konfigurasi dan menampilkan langkah berikutnya. Jalankan `monrusy start` untuk memulai layanan. Buka `monrusy tui` di terminal kedua untuk melihat dashboard. Jika hanya ingin melihat kondisi mesin tanpa konfigurasi, jalankan perintah berikut.

```sh
monrusy tui --local
```

Mode lokal mengambil sampel setiap detik. Riwayat hanya tersedia selama sesi terminal. Kamu bisa langsung melihat delapan proses dengan penggunaan CPU tertinggi tanpa menyiapkan database, bot, atau API key.

Di tab **Overview**, tekan `w` untuk membandingkan nilai terbaru dengan rata-rata dan puncak dari 15, 60, atau 120 sampel terakhir. Rentang waktunya mengikuti interval pengambilan sampel. Riwayat tetap menyimpan sampai 120 sampel.

Mulai 80 kolom, monitor tampil di kiri dan chat AI di kanan. Di layar sempit, tekan `F2` untuk berganti panel. Untuk melihat grafik penuh, tekan `F3` saat monitor aktif. Jika panel cukup lebar, indikator CPU, RAM, dan disk berubah menjadi grafik setelah delapan sampel. Skala ketiganya 0–100%. Grafik trafik mengikuti puncak pada rentang yang dipilih. Setiap kolom grafik menampilkan nilai tertinggi jika memuat beberapa sampel. Tanda `—` berarti data tidak tersedia.

| Tombol | Fungsi |
| --- | --- |
| `F2` | Pindah fokus antara monitor dan chat |
| `Ctrl+←` · `Ctrl+→` | Geser pemisah jika kedua panel punya cukup ruang |
| `F3` | Perbesar panel aktif atau kembali ke dua panel |
| `F4` | Sembunyikan panel aktif dan buka panel lainnya |
| `/` · `Esc` | Buka menu skill atau tutup menu |
| `Enter` · `PgUp` · `PgDn` | Kirim pesan atau gulir chat |
| `1` · `2` · `3` | Buka Overview, History, atau Processes. Saat membaca database, tab ketiga berisi Incidents. |
| `4` | Lihat lonjakan CPU, RAM, disk dan trafik di Anomalies. |
| `5` | Buka Logs. Tekan `[` atau `]` untuk memilih file. |
| `6` | Buka Disks untuk melihat penggunaan setiap drive atau mount. |
| `7` | Lihat semua container Docker pada mesin terpilih. Gunakan `Home` dan `End` untuk lompat ke awal atau akhir daftar. |
| `8` | Buka Security pada build dengan fitur `security`. |
| `w` | Ganti rentang grafik dan statistik di Overview |
| `Tab` · `Shift+Tab` | Pindah tab monitor. Saat chat masih kosong, `Tab` mengisi contoh pertanyaan. |
| `←` · `→` | Pilih mesin di gateway |
| `↑` · `↓` · `Home` | Gulir atau kembali ke data terbaru |
| `?` · `q` | Lihat bantuan atau keluar |

Untuk chat, [atur provider AI](docs/operasi.md#ai-opsional) di `monrusy.toml` dan aktifkan `[ai]` dengan `enabled = true`. Tekan `F2`, ketik pertanyaan, lalu tekan `Enter`. Chat mengirim metrik terbaru dan potongan satu pasang pesan sebelumnya. Gunakan `/clear` untuk menghapus riwayat sesi.

### Tool calling AI

Aktifkan `tools = true` di bagian `[ai]` untuk memberi model akses baca ke ringkasan mesin yang dipilih. Coba “Which disk will fill up first?” di TUI atau `/ask Ada lonjakan RAM hari ini?` di Telegram. Maksimal tiga panggilan tool per pertanyaan. Isi mentah log tetap lokal. [Lihat daftar tool, izin, dan biaya token](docs/operasi.md#tool-calling-baca-saja).

### Monrusy Security

Tekan `8` untuk melihat temuan dari laporan lokal Trivy atau OSV-Scanner. Monrusy memprioritaskan advisory kritis dan kecocokan katalog CISA KEV. Pembuatan laporan tetap dilakukan oleh alat terpisah. Tidak ada panggilan AI saat pemeriksaan atau alert.

![Tab Security dengan laporan simulasi](docs/security.png)

Build dengan `cargo build --release --locked -p monrusy --features security`. Lihat [konfigurasi laporan, gateway dan perintah Telegram](docs/operasi.md#monrusy-security).

### Container Docker

Tekan `7` untuk melihat semua container, termasuk yang berhenti, dijeda, atau belum pernah dijalankan. Pilih baris dengan `↑` dan `↓` untuk melihat uptime, jumlah restart, total trafik masuk dan keluar, serta batas memori. Tekan `F3` untuk memperlebar tabel.

![Tab Containers dengan sembilan container simulasi](docs/containers.png)

Pada mesin yang dipantau, build dengan `cargo build --locked -p monrusy --features docker` dan atur `enabled = true` pada bagian `[docker]`. Akses ke socket Docker umumnya memberi kendali setara root pada host. Gateway cukup membaca data dari agen. Lihat [panduan izin socket, doctor, dan perintah Docker di Telegram](docs/operasi.md#docker-dan-keamanan-socket).

### Disk per volume

Tekan `6` untuk melihat ruang terpakai, ruang kosong, dan kapasitas tiap volume pada mesin yang dipilih. Misalnya `C:\` dan `D:\` di Windows atau `/` dan `/data` di Linux. Agen mengurutkan volume dari yang paling penuh. Gunakan `↑` dan `↓` untuk menggulir, atau ketik `/disk` di chat lokal atau Telegram.

![Contoh tab Disks dengan empat volume simulasi](docs/disks.png)

**Proyeksi disk penuh** dihitung terpisah untuk setiap volume. Jika `/data` masih punya 120 GiB dan pemakaian naik 24 GiB per hari, Telegram bisa memberi peringatan “/data akan penuh dalam ~5 hari” meski pemakaian baru 40%.

Setelah minimal 6 jam pengamatan, tab Disks menampilkan laju pertumbuhan dan estimasi waktu tersisa bila trennya konsisten. Peringatan awal aktif saat estimasi mencapai 7 hari atau kurang. [Atur jangka peringatannya](docs/operasi.md#proyeksi-disk-penuh) lewat `disk_forecast_days`. Semua perhitungan berjalan tanpa AI.

Overview, History, deteksi anomali, dan aturan ambang disk tetap memakai persentase tertinggi pada setiap sampel.

### Anomali dan beberapa file log

Tab **Anomalies** membandingkan metrik dengan 10–60 pembacaan sebelumnya per mesin. Layanan standalone atau gateway mencatat perubahan sebagai insiden dan meneruskan alert ke Telegram jika aktif. Deteksi berjalan tanpa AI.

Untuk memantau beberapa file lokal di tab **Logs**, tambahkan tabel ini ke `monrusy.toml` dan buka ulang TUI.

```toml
[logs]
api = 'logs/api.log'
worker = 'logs/worker.log'
```

[Lihat aturan deteksi, batas pembacaan, dan contoh tampilan](docs/operasi.md#anomali-dan-log-lokal).

### Perintah chat

Tekan `/` dari monitor atau chat kosong untuk melihat perintah bawaan dan skill terpasang di komputer yang menjalankan Monrusy. Tanda `✦` menunjukkan skill dari file `SKILL.md`. Pilih dengan `↑` atau `↓`, lengkapi dengan `Tab`, lalu tekan `Enter` untuk membaca deskripsi dan lokasi file.

Gunakan `/findskill docker` untuk mencari nama atau deskripsi. [Daftar direktori dan pengaturan](docs/operasi.md#perintah-lokal). Pencarian berjalan offline tanpa token AI. Contoh berikut memakai tiga skill simulasi.

![Menu perintah dan pencarian skill](docs/perintah.png)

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

## Baca dokumentasi kode

Jalankan dari root repositori untuk membuat dokumentasi HTML, termasuk fungsi internal.

```sh
cargo doc --workspace --locked --no-deps --document-private-items
```

Buka `target/doc/monrusy/index.html` untuk CLI atau `target/doc/monrusy_server/index.html` untuk runtime. Pilih **Source** untuk membaca implementasinya.

| Alur | Mulai dari |
| --- | --- |
| Perintah dan tampilan terminal | [CLI](cli/src/main.rs) → [Navigasi](cli/src/tui.rs) → [Chat](cli/src/chat.rs) → [Tampilan](cli/src/screen.rs) |
| Konfigurasi dan startup | [Runtime](server/src/runtime.rs) → [Pemilihan mode](server/src/lib.rs) |
| Pengumpulan metrik dan alert | [Agen](agent/src/lib.rs) → [Format data](common/src/lib.rs) → [Aturan dan penyimpanan](server/src/store.rs) |
| Perintah dan izin restart | [Telegram](server/src/telegram.rs) → [Antrean tugas](server/src/tasks.rs) → [Kontrol layanan](services/src/lib.rs) |
| Analisis dan cache | [Provider AI](server/src/ai.rs) → [Skema SQLite](server/src/schema.sql) |
