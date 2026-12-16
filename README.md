# Monrusy

Agen Rust mengirim metrik setiap 15 detik ke satu server Axum. Server menyimpan data di SQLite, mengevaluasi aturan, menampilkan dashboard privat, dan bisa mengirim notifikasi Telegram. Semua fungsi ini berjalan tanpa panggilan model. Hanya permintaan analisis eksplisit yang memanggil model lokal atau cloud melalui [Rig](https://github.com/0xPlaygrounds/rig).

## Coba di Linux

Gunakan Rust stable dengan Cargo, compiler C dan OpenSSL CLI. Jika memakai instalasi lokal di workspace cloud ini, aktifkan dahulu di shell yang digunakan.

```sh
if [ -x /workspace/cargo/bin/cargo ]; then
  export CARGO_HOME=/workspace/cargo RUSTUP_HOME=/workspace/rustup
  export PATH="$CARGO_HOME/bin:$PATH"
fi
cargo build --locked --workspace
cargo test --locked --workspace
```

Dari direktori repositori, jalankan demo di satu shell. Masukkan kata sandi admin unik minimal 16 karakter. Contoh ini membuat kunci agen sementara baru setiap kali dijalankan.

```bash
read -rs -p 'Password admin: ' MONRUSY_ADMIN
echo
export MONRUSY_ADMIN
export NODE01_TOKEN="$(openssl rand -hex 32)"
target/debug/monrusy-server server.example.toml &
server_pid=$!
MONRUSY_TOKEN="$NODE01_TOKEN" target/debug/monrusy-agent agent.example.toml
# Setelah Ctrl+C pada agen
kill "$server_pid"
```

Buka dashboard pada 127.0.0.1 port 8080 dengan pengguna `admin` dan kata sandi tadi. Server muncul setelah sampel pertama. Klik nama untuk memilih grafik. Untuk simulasi insiden, salin konfigurasi contoh ke `server.toml`, ubah ambang disk menjadi 0 lalu jalankan server dengan file tersebut. Kembalikan ambang untuk menguji pemulihan.

## Pasang beberapa server

- Salin contoh ke `server.toml` dan `agent.toml`. Kedua binary menerima path konfigurasi sebagai argumen pertama. Restart setelah mengubah konfigurasi.
- Isi bagian `[agents]` dengan satu entri per mesin, misalnya `db02 = "DB02_TOKEN"`. Nama di kanan adalah **nama variabel lingkungan** di server pusat. Gunakan nilai acak berbeda per agen, misalnya hasil `openssl rand -hex 32`. ID terdiri dari 1–64 huruf ASCII, angka, tanda hubung atau garis bawah.
- Di mesin agen atur `id` yang sesuai dan `server` ke origin HTTPS milik pusat. Berikan hanya kunci mesin itu melalui `MONRUSY_TOKEN` atau file teks privat yang ditunjuk `MONRUSY_TOKEN_FILE` (lebih diutamakan).
- Pusat hanya mendengarkan di loopback. Untuk koneksi jarak jauh gunakan reverse proxy privat dengan sertifikat TLS tepercaya, teruskan Authorization dan batasi laju permintaan. Contoh Caddyfile untuk domain yang Anda kelola:

```caddy
monitor.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

Simpan database pada penyimpanan persisten privat. Tabel sampel dan antrean notifikasi memiliki retensi 7 hari. Snapshot insiden, hasil analisis dan status terakhir mesin disimpan sampai database dibersihkan secara manual. Mesin yang pernah terdaftar tetap tampil setelah kuncinya dicabut.

### Layanan sistem

Build dengan `cargo build --release --locked` di platform tujuan. Untuk agen saja gunakan `-p monrusy-agent`.

**Linux dengan systemd** — Pasang binary ke `/usr/local/bin/` dan unit `deploy/monrusy@.service` ke `/etc/systemd/system/`. Di `/etc/monrusy/`, siapkan konfigurasi TOML yang dapat dibaca layanan serta file lingkungan milik root dengan mode 0600, satu baris `NAMA=nilai` per variabel. Gunakan `server.toml` dan `server.env` untuk pusat, `agent.toml` dan `agent.env` untuk agen. Jalankan `systemctl daemon-reload` lalu `systemctl enable --now monrusy@server` atau `systemctl enable --now monrusy@agent`. Database default berada di /var/lib/monrusy-server/. Periksa log dengan journalctl. DynamicUser membatasi akses filesystem sehingga volume yang terlihat dapat berbeda dari sesi admin.

**Windows** — Gunakan Rust stable MSVC dan Visual Studio C++ Build Tools. Tempatkan binary agen, `agent.toml`, `agent.key` (kunci saja, UTF-8 tanpa BOM), dan `deploy/MonrusyAgent.xml` dalam direktori privat. Beri LocalService izin baca dan eksekusi serta batasi hak tulis ke administrator. Unduh [WinSW](https://github.com/winsw/winsw/releases) sesuai arsitektur dan beri nama `MonrusyAgent.exe` di direktori yang sama. Dari PowerShell administrator jalankan `.\MonrusyAgent.exe install`, lalu `.\MonrusyAgent.exe start`. Periksa dengan `Get-Service MonrusyAgent`.

## Perilaku dan integrasi

- CPU >90% selama 300 detik, RAM >90% selama 180 detik, disk tertinggi >85%, atau heartbeat hilang selama 60 detik memicu insiden. Pemeriksaan offline berjalan tiap 5 detik. Disk tanpa data dilaporkan sebagai null.
- Trafik adalah jumlah byte masuk dan keluar per detik dari antarmuka yang dilaporkan OS. Deteksi lonjakan menggunakan maksimal 60 sampel sebelumnya, minimal 10, dengan ambang rata-rata ditambah 3 kali simpangan baku (minimum 1024 B/s untuk simpangan). Sesuaikan di `[rules]`.
- Saat koneksi gagal, agen mencoba lagi pada interval berikutnya dengan sampel baru. Tidak ada pengiriman ulang data lama. Satu insiden aktif per mesin per aturan. Peringatan dan pemulihan dicatat ke stderr.
- Telegram opsional. Atur `TELEGRAM_BOT_TOKEN` dan `TELEGRAM_CHAT_ID` numerik pada pusat. Gunakan chat pribadi, karena semua anggota chat yang diizinkan dapat memicu analisis. Bot menggunakan long polling tanpa webhook. Perintah tersedia melalui `/servers`, `/status node01`, `/alerts` dan `/analyze 1`. Saat diaktifkan, bot juga mengirim antrean yang belum terkirim selama periode retensi.

## Analisis AI opsional

Pilih satu provider di awal `server.toml`, sebelum `[agents]`. Ganti nilai `provider` dan `model` yang ada. Untuk Ollama, jalankan layanan lokal dan `ollama pull qwen2.5:3b`. Konfigurasi lama tanpa `provider` tetap menggunakan Ollama.

| provider | Contoh model | Kunci di environment server |
| --- | --- | --- |
| `ollama` | `qwen2.5:3b` | Tidak perlu |
| `openai` | `gpt-4.1-mini` | `OPENAI_API_KEY` |
| `openrouter` | `openai/gpt-4.1-mini` | `OPENROUTER_API_KEY` |
| `custom` atau `compatible` | ID model dari gateway | `MONRUSY_AI_API_KEY` |

Misalnya, untuk OpenRouter gunakan pengaturan berikut dan masukkan kunci melalui pengelola secret atau file `server.env` milik systemd. Restart proses server setelah perubahan.

```toml
provider = "openrouter"
model = "openai/gpt-4.1-mini"
```

### Provider kustom

Ganti pengaturan AI di [server.example.toml](server.example.toml) dengan contoh berikut, lalu simpan sebagai `server.toml`. Pertahankan konfigurasi database, port, agen dan aturan. Ganti URL dan model sesuai dokumentasi provider.

```toml
provider = "custom"
provider_name = "Gateway Saya"
api_base_url = "https://gateway.example.com/v1"
api_key_env = "GATEWAY_API_KEY"
model = "nama-model"
```

Atur nilai `GATEWAY_API_KEY` di environment server lalu restart. Kolom `api_key_env` berisi nama variabel berakhiran `_API_KEY`. Jika dihilangkan, server membaca `MONRUSY_AI_API_KEY`. Nama provider tampil di dashboard dan memisahkan cache analisis. Konfigurasi lama dengan `compatible` tetap didukung.

Untuk `compatible`, tambahkan `api_base_url = "https://gateway.example.com/v1"` dengan alamat gateway tepercaya. Monrusy menambahkan `/chat/completions` dan memakai autentikasi Bearer. Gunakan HTTPS kecuali di loopback. Endpoint OpenAI dan OpenRouter sudah ditentukan dan mengabaikan URL kustom. Pilih model yang mendukung Chat Completions dan batas keluaran 512 token. Simpan kunci hanya pada server pusat. Kunci yang belum diatur tidak menghentikan monitoring.

Tombol **Analisis AI**, perintah `/analyze` dan API analisis mengirim jenis insiden, OS, uptime dan metrik saat insiden dibuka (sampel terakhir untuk offline). ID mesin dihapus. Provider cloud dapat mengenakan biaya. Tidak ada perpindahan provider otomatis atau pemanggilan AI saat alert. Timeout 90 detik. Agen tidak menjalankan perintah dari model.

Hasil disimpan per insiden, provider, endpoint dan model. Mengganti salah satunya dapat menghasilkan panggilan berbayar baru saat analisis diminta. Cache versi lama tetap tersimpan tetapi tidak digunakan karena tidak memiliki informasi model.

## API v1

Semua rute di bawah memakai prefiks `/api/v1`. Waktu berupa Unix detik. Gunakan HTTP Basic admin kecuali untuk ingest.

| Metode dan rute | Hasil |
| --- | --- |
| POST /metrics | Bearer token per agen, JSON seperti di bawah, sukses 204 |
| GET /servers | Status dan sampel terakhir tiap mesin |
| GET /servers/{id}/metrics | Maksimal 40.320 sampel, urut dari paling lama |
| GET /incidents | Maksimal 500 insiden, aktif lebih dulu |
| POST /incidents/{id}/analyze | Sertakan header `X-Monrusy: 1`, hasil JSON dengan field `analysis`, 404 jika ID tidak ada, 503 jika model gagal |

```json
{"id":"node01","os":"linux","cpu":34.2,"ram":58.5,"disk":77.0,"bytes_sec":10240,"uptime":300}
```

Dashboard menggunakan Askama dan HTMX 2.0.4 yang disertakan secara lokal dengan lisensinya. CI menjalankan format, Clippy, pengujian dan build rilis di Linux dan Windows. Tes menggunakan SQLite sementara, 50 agen simulasi serta server tiruan Telegram, Ollama dan Chat Completions tanpa kredensial eksternal.
