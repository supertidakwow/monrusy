# Panduan Monrusy

[Mulai cepat](../README.md) · [Diagram alur](alur.md) · [Contoh konfigurasi](../monrusy.example.toml)

## Dashboard terminal

Saat `monrusy` atau `monrusy tui` dijalankan di terminal interaktif tanpa `monrusy.toml`, panduan meminta pilihan Standalone (1), Agent (2) atau Gateway (3). Agent tetap disimpan sebagai `mode = "connect"`. Alias `mode = "agent"` juga diterima. Panduan tidak menyalakan layanan secara otomatis. Setelah mengatur kredensial, jalankan `monrusy start`. Buka kembali `monrusy` di folder yang sama untuk memakai konfigurasi tersimpan.

```sh
monrusy tui --local       # Pantau langsung tanpa database
monrusy tui --local monitor.toml  # Gunakan provider dari monitor.toml
monrusy tui               # Gunakan monrusy.toml jika tersedia
monrusy tui gateway.toml  # Baca data gateway dari SQLite
```

TUI Ratatui memakai latar dan warna teks bawaan terminal. Logo ASCII bergradasi jingga muncul di terminal mulai 80 kolom. Pada ukuran lebih kecil, judul diringkas untuk memberi ruang bagi metrik.

TUI membaca SQLite tanpa menulis data. Pemantauan tidak menjalankan bot, membuka port, mengirim metrik ke gateway atau memanggil AI. Jalankan `monrusy start` secara terpisah untuk menyimpan data dan memproses alert. Gunakan direktori kerja yang sama dengan layanan jika database memakai path relatif.

- **Overview** menampilkan status, usia sampel, uptime, CPU, RAM, disk dan trafik. Grafik CPU, RAM dan disk memakai skala 0–100%. Grafik trafik mengikuti nilai tertinggi yang terlihat.
- **History** memuat hingga 120 sampel terbaru.
- **Processes** tersedia dalam mode lokal dan menampilkan delapan proses teratas menurut CPU. Dengan `--local` atau konfigurasi connect, TUI mengambil sampel lokal tiap detik dan hanya menyimpannya selama sesi.
- **Incidents** menggantikan Processes untuk konfigurasi standalone dan gateway. TUI membaca SQLite setiap detik dan mendahulukan insiden aktif. Frekuensi pengumpulan tetap mengikuti konfigurasi layanan.
- **Disks** (`6`) menampilkan volume terpasang yang kapasitasnya terbaca oleh agen. Satu disk fisik bisa memiliki beberapa volume. Tekan `F3` untuk memperlebar panel atau ketik `/disk` untuk membaca path lengkap. Dashboard web menampilkan volume mesin yang dipilih.
- **Containers** (`7`) mengurutkan semua container dari sampel terakhir berdasarkan nama. Gunakan **↑ ↓** untuk memilih, **Home** dan **End** untuk menuju awal dan akhir daftar. Tanda kuning `↻` muncul selama 60 detik setelah restart terdeteksi untuk ID yang sama. Kode keluar selain nol ditampilkan merah. Tanda `—` berarti metrik belum tersedia. RX dan TX menunjukkan jumlah byte, bukan laju per detik.

Gunakan **Tab** atau **1–7** untuk berpindah halaman, **← →** untuk memilih mesin gateway, **↑ ↓** untuk menggulir, **Home** untuk kembali ke data terbaru, **?** untuk bantuan dan **q** untuk keluar. Gunakan terminal UTF-8 dengan dukungan warna 24-bit, disarankan 80×24 atau lebih besar. Tampilan ringkas tersedia mulai 48×18.

### Proyeksi disk penuh

Atur jangka peringatan pada layanan standalone atau gateway. Nilai bawaan 7 hari. Gunakan 1–365 hari atau `0` untuk mematikan peringatan awal sambil tetap menghitung proyeksi. Ambang persentase bekerja secara terpisah.

```toml
[rules]
disk = 85
disk_forecast_days = 7
```

- Monrusy menyimpan satu titik per jam untuk tiap mesin dan mount selama maksimal 48 jam. Perhitungan dimulai setelah tujuh titik, paling cepat enam jam sejak sampel volume pertama. SQLite menyimpan tren saat layanan dimulai ulang. Mode `--local` menyimpannya selama sesi.
- Regresi linier mengukur penurunan ruang bebas terhadap waktu. Estimasi muncul bila R² minimal 0,8 dan penggunaan naik di kedua bagian rentang serta dalam tiga interval terakhir. Durasi tersisa sama dengan ruang bebas terbaru dibagi laju pertumbuhan. Angka ini mengasumsikan tren berlanjut.
- Volume yang hilang, berubah kapasitas, atau melewati jeda lebih dari dua jam sejak titik terakhir memulai pengamatan baru. Data lama tanpa rincian volume tetap terbaca.
- Overview menyorot estimasi terdekat dalam batas peringatan. Tekan `6` untuk rincian atau gunakan `/disk` untuk melihat sampel terakhir beserta usianya. Dashboard web juga menampilkan proyeksi.
- Layanan mencatat peringatan dan mengantrekannya untuk Telegram jika mesin tidak sedang di-mute. Pesan dikirim sekali per volume saat memasuki batas. Pada evaluasi per jam, peringatan dapat aktif lagi bila tren hilang atau estimasi melewati 125% batas. Proyeksi tidak membuka insiden ambang disk.

### Anomali dan log lokal

Tekan **4** untuk membuka tab **Anomalies**. Angka merah pada tab menunjukkan jumlah metrik yang melewati batas pada sampel terbaru. Tanda ▲ menandai barisnya. Saat data kembali normal atau kedaluwarsa, angka menghilang. Riwayat tetap terlihat selama sampelnya tersedia. Kolom NOW, AVG dan LIMIT menampilkan nilai terbaru, rata-rata sebelumnya dan batas atas. Selama masa belajar, LIMIT menunjukkan jumlah sampel yang sudah terkumpul. Tekan `w` di Overview untuk mengubah grafik tanpa mengubah aturan deteksi.

![Contoh deteksi kenaikan RAM](anomalies.png)

Setiap mesin memiliki riwayat terpisah. Setelah 10 nilai valid, batas atas dihitung dari maksimal 60 nilai sebelumnya dengan rumus `rata-rata + sigma × max(simpangan baku, batas minimum)`. Nilai `sigma` bawaan di `[rules]` adalah 3. Simpangan minimum CPU, RAM dan disk masing-masing 5, 2 dan 1 poin persentase. Trafik memakai 1024 B/s. Batas persentase maksimal 100%. Sampel disk kosong dilewati. Jeda sepanjang `offline_seconds` memulai riwayat baru. Pada standalone, batas jeda minimal tiga interval kolektor.

Lonjakan ke atas memicu insiden tersendiri saat layanan berjalan. Aturan ambang tetap dan durasi beban tinggi masih berlaku. SQLite menyimpan riwayat detektor dan antrean notifikasi. TUI menghitung ulang tampilan dari maksimal 120 sampel yang tersedia, sehingga bagian awal grafik dapat berbeda dari insiden historis. Mode `--local` hanya menampilkan hasil selama sesi.

Tekan **5** untuk membuka **Logs**. Tambahkan tabel berikut ke file konfigurasi yang dibuka oleh TUI.

```toml
[logs]
api = 'logs/api.log'
worker = 'logs/worker.log'
# nginx = '/var/log/nginx/error.log'
# windows = 'C:\Logs\service.log'
```

![Contoh dua sumber log lokal](logs.png)

Jalur relatif dihitung dari direktori file TOML. Pilih hingga 32 file teks biasa dengan nama sumber 1–24 karakter ASCII berupa huruf, angka, titik, garis bawah atau tanda hubung. Selama tab Logs aktif, TUI membaca maksimal 32 KiB terbaru per file setiap detik. TUI menunggu akhir baris, membatasi setiap baris hingga 4096 byte dan menyimpan hingga 100 baris per sumber di memori. File yang tidak dapat dibaca dicoba lagi. Rotasi terdeteksi saat ukuran menyusut atau bagian akhir data lama berubah.

Gunakan `[` dan `]` untuk memilih satu sumber atau semua file. Baris terbaru dari tiap file ditampilkan berselang-seling berdasarkan waktu pembacaan. Gunakan panah vertikal untuk menggulir, panah horizontal untuk membaca baris panjang, dan `Home` untuk kembali ke awal. File dibaca di komputer tempat TUI berjalan, termasuk saat membuka database gateway. Isi mentah log lokal tidak dikirim ke agen lain, Telegram atau AI. Jika tool calling diaktifkan, AI dapat meminta hitungan pola pada satu sumber lokal.

### Panel chat

Mulai 80 kolom, monitor dan chat tampil berdampingan. Gunakan `F2` untuk mengganti fokus, `F3` untuk memperbesar panel aktif atau mengembalikan pembagian, dan `F4` untuk menyembunyikan panel aktif. Tekan `Ctrl+←` atau `Ctrl+→` untuk menggeser pemisah empat kolom jika ada ruang. Garis jingga menandai tab monitor aktif dan garis biru muda menandai fokus chat. Di layar sempit, `F2` bergantian menampilkan satu panel.

Chat memakai [konfigurasi AI](#ai-opsional) standalone atau gateway dari file yang dipilih, dengan `monrusy.toml` sebagai bawaan. Variabel API key harus tersedia di proses terminal. Status Ready menunjukkan konfigurasi lolos pemeriksaan lokal. Koneksi baru dicoba saat mengirim pesan.

Tekan `F2` dari monitor. Ketik hingga 500 karakter atau tekan `Tab` untuk memilih contoh pertanyaan sebelum percakapan dimulai. Kamu bisa menyunting contoh sebelum menekan `Enter` untuk mengirim. Provider menerima pertanyaan, sampel terbaru tanpa ID mesin, usia sampel dan potongan percakapan terakhir (maksimal 120 karakter pertanyaan dan 240 karakter jawaban). Jangan masukkan kredensial. Gunakan `PgUp` dan `PgDn` untuk menggulir, `End` untuk melihat jawaban terbaru, `Ctrl+U` untuk mengosongkan draf dan `Esc` untuk kembali ke monitor.

Terminal menyimpan hingga 20 pasang pesan di memori. Perintah `/clear`, pergantian mesin dan keluar dari TUI menghapus percakapan lokal. Permintaan yang sudah terkirim dapat tetap diproses provider. Chat terminal tidak masuk cache atau laporan penggunaan SQLite.

### Perintah lokal

Saat fokus di chat, ketik `/` untuk membuka menu. Ketik sebagian nama perintah untuk menyaring hasil. Gunakan `↑` dan `↓` untuk memilih, `Tab` untuk melengkapi, `Enter` untuk menjalankan atau `Esc` untuk menutup menu. Dari monitor, `/` membuka menu jika draf kosong. Jika ada draf, tombol ini mengembalikan fokus ke draf.

| Perintah | Hasil |
| --- | --- |
| `/findskill` | Cari skill terpasang berdasarkan nama dan deskripsi. Coba `/findskill docker`. |
| `/status` | Lihat ringkasan sampel terakhir. |
| `/cpu`, `/ram`, `/disk` | Lihat persentase penggunaan sumber daya. |
| `/traffic`, `/uptime` | Lihat laju jaringan atau lama mesin aktif. |
| `/model` | Lihat provider dan model yang dikonfigurasi. |
| `/help`, `/clear` | Tampilkan menu atau hapus riwayat dan hasil lokal. |

Setiap kali menu dibuka, Monrusy memindai direktori skill di komputer tempat TUI berjalan. Memilih mesin gateway lain tidak mengubah daftar skill. Entri `✦` berasal dari `SKILL.md`. Tekan `Enter` untuk melihat deskripsi dan lokasi file. Monrusy tidak memasang atau menjalankan skill.

- Monrusy mencari subfolder `skills` dalam `.agents`, `.codex`, `.claude`, `.cursor`, `.github`, `.gemini`, `.gemini/antigravity`, `.copilot`, `.opencode`, `.config/opencode`, `.config/agents` dan `.monrusy` di direktori pengguna serta direktori kerja hingga akar repositori.
- `CODEX_HOME/skills` dan `CLAUDE_CONFIG_DIR/skills` ikut diperiksa jika variabel tersebut tersedia. Tambahkan direktori absolut lewat `MONRUSY_SKILL_PATH`. Gunakan pemisah PATH sesuai sistem operasi.
- Contoh file pengguna adalah `~/.agents/skills/docker-logs/SKILL.md`. Menu membaca `name` dan `description` dari header YAML. Tanpa header, nama folder dipakai. Pencarian dibatasi empat tingkat di bawah direktori skill. Berkas yang sama ditampilkan sekali. Nama yang bentrok diberi akhiran angka seperti `/disk-2`.

 Menu tetap tersedia saat AI nonaktif. Perintah berawalan `/`, termasuk yang tidak dikenali, dan hasil lokal tidak dikirim ke model.

Gunakan `monrusy --help` untuk panduan teks. Saat output dialihkan, perintah tanpa argumen menampilkan panduan teks.

## Telegram

Buat bot lewat @BotFather, lalu buka chat privat dan kirim `/start`. Isi `admin_ids` dengan ID pengguna Telegram kamu. Simpan token bot di variabel `TELEGRAM_BOT_TOKEN`. Gunakan satu proses polling per token.

```toml
[telegram]
enabled = true
token_env = "TELEGRAM_BOT_TOKEN"
admin_ids = [123456789]
```

Untuk grup privat, isi juga `chat_id` numerik grup serta daftar ID admin. Pesan dan callback diperiksa berdasarkan chat dan pengirim. Seluruh anggota grup bisa membaca balasan, daftar proses dan notifikasi. Gunakan chat tepercaya. Long polling memerlukan webhook bot dinonaktifkan.

| Perintah | Fungsi |
| --- | --- |
| `/start`, `/menu` | Tombol interaktif untuk navigasi dan refresh |
| `/servers`, `/select node01` | Pilihan mesin tersimpan per admin di gateway |
| `/status`, `/status node01`, `/cpu`, `/ram`, `/uptime` | Sampel terbaru |
| `/resources`, `/top`, `/disk`, `/network` | Proses CPU tertinggi tanpa argumen, kapasitas volume dan total trafik per antarmuka |
| `/history`, `/alerts`, `/incidents` | Ringkasan 120 sampel, insiden aktif semua mesin dan riwayat mesin pilihan |
| `/settings`, `/rules`, `/rules disk 85` | Atur ambang cpu, ram atau disk 0–100% per mesin |
| `/mute 30m`, `/unmute` | Hentikan alert dan pemulihan baru selama 1–1440 menit. Riwayat tetap dicatat |
| `/services`, `/service nginx`, `/restart nginx` | Status layanan dan permintaan restart dengan konfirmasi |
| `/audit` | 20 tindakan terbaru untuk mesin terpilih |
| `/ai`, `/diagnose`, `/ask Kenapa CPU tinggi?`, `/analyze 1`, `/usage` | Analisis dan statistik penggunaan AI |

Pengaturan dari Telegram tersimpan di SQLite, mengesampingkan nilai TOML per mesin. Hasil tugas pemeriksaan dan restart dikirim lewat antrean. Bila Telegram gagal, monitoring terus berjalan dan pengiriman dicoba lagi. Pesan dapat terkirim ulang bila koneksi terputus saat pengiriman.

## Monrusy Security

Monrusy membaca laporan kerentanan yang sudah dibuat oleh alat tepercaya. Pemantauan ini berjalan tanpa model, Python, akses root tambahan, atau koneksi langsung ke API OSV, NVD, dan CISA. Siapkan pembuatan dan pembaruan laporan secara terpisah. Biaya pemindaian dan kebijakan jaringan alat tersebut bergantung pada konfigurasinya.

Build dengan `cargo build --release --locked -p monrusy --features security`. Tambahkan Docker dengan `--features docker,security`. Jalankan binary hasil build di `target/release/`. Fitur tetap nonaktif sampai `enabled = true`.

### Sumber laporan

Pada standalone atau agen, edit bagian berikut. Nama sumber bebas, misalnya `os`, `api` atau `dependencies`. Cantumkan hanya file yang tersedia. Jalur relatif dihitung dari direktori kerja proses.

```toml
[security]
enabled = true
interval_hours = 6
max_age_hours = 48
# kev_path = "/var/lib/monrusy/kev.json"

[security.reports]
os = "/var/lib/monrusy/os.json"
api = "/var/lib/monrusy/api.json"
```

- **Trivy JSON v2** mendukung hasil paket OS dan bahasa pemrograman dalam laporan mesin, image, atau aplikasi. Versi perbaikan mengikuti `FixedVersion`.
- **OSV-Scanner JSON** memerlukan `results` berisi sumber beserta paketnya. Prioritas mengikuti `database_specific.severity`. Jika tidak tersedia, statusnya `Unknown`. Monrusy tidak menebak versi perbaikan dari rentang versi.
- **CISA KEV** bersifat opsional. Gunakan salinan JSON [katalog resmi](https://www.cisa.gov/known-exploited-vulnerabilities-catalog) yang diperbarui berkala. Monrusy mencocokkan ID CVE atau alias OSV. Tanpa katalog, angka KEV hanya menunjukkan jumlah kecocokan yang diketahui.

Gunakan laporan lengkap tanpa filter dan perbarui file secara atomik. Batasi izin tulis pada pembuat laporan. Batas per mesin adalah 16 sumber, 8 MiB per file, dan 1.000 temuan unik. Usia file dihitung dari waktu modifikasi, jadi menyalin ulang laporan lama bisa membuatnya terlihat baru. Interval 1–168 jam. Batas usia minimal sama dengan interval dan maksimal 8.760 jam.

Jalankan `monrusy doctor monrusy.toml` untuk memeriksa file sebelum `monrusy start`. Pembacaan pertama dilakukan saat layanan mulai. Laporan yang gagal dibaca, kedaluwarsa, atau tanpa cakupan yang dikenali menghasilkan status `Incomplete`. Temuan terakhir dipertahankan. Status `Stale` menandai keterlambatan lebih dari lima menit setelah jadwal penerimaan. `Updated` berarti laporan berhasil dibaca, bukan jaminan sistem bebas kerentanan.

### Alert dan gateway

Gateway dan agen perlu dibangun dengan fitur `security` dan diaktifkan pada kedua sisi. Pada gateway, atur kebijakan berikut tanpa `reports` atau `kev_path`. Untuk standalone, gabungkan opsi ke bagian `[security]` yang sama, sebelum `[security.reports]`.

```toml
[security]
enabled = true
minimum_severity = "high"
notify_exploited = true
notify_resolved = true
```

Agen mengirim nama sumber, ID advisory, paket, versi, tingkat dampak, tanda KEV dan status laporan ke gateway melalui koneksi terautentikasi. Isi kode, path target, deskripsi laporan, dan katalog lengkap tetap lokal. Gunakan nama sumber yang tidak sensitif. Ringkasan disimpan di SQLite. Riwayat mengikuti `monitoring.retention_days`.

Secara bawaan, alert dikirim untuk temuan High atau Critical, kecocokan KEV, kenaikan prioritas, dan pemulihan yang relevan. Laporan berulang tidak mengirim alert yang sama. `/mute` tetap berlaku. Status resolved berarti advisory tidak lagi muncul untuk kombinasi sumber dan paket yang sama di laporan berikutnya. Perubahan cakupan atau filter juga dapat menghilangkan temuan. Periksa laporan asli sebelum menyimpulkan patch berhasil.

Tekan `8` di TUI lalu gunakan `↑ ↓` dan `Home` atau `End` untuk memilih temuan. Mode lokal membaca file saat tab dibuka dan sesuai interval selama tab aktif. Mode arsip mengambil status dari SQLite saat tab dibuka dan memperbaruinya tiap 30 detik.

| Telegram | Hasil untuk mesin pilihan |
| --- | --- |
| `/security` | Status dan jumlah temuan |
| `/cve` · `/cve 2` | Lima temuan per halaman beserta versi perbaikan bila tersedia |
| `/critical` | Temuan Critical, dengan nomor halaman opsional |
| `/security history` | Sepuluh pemeriksaan terakhir |
| `/security resolved` | Ringkasan tiga pemeriksaan terakhir yang mencatat pemulihan |

Gunakan chat admin tepercaya karena pesan dapat memuat nama paket dan versi. Perintah ini hanya membaca data. Monrusy tidak memasang patch otomatis atau mengirim laporan keamanan ke model.

## Docker dan keamanan socket

Aktifkan Docker pada mesin standalone atau agen `connect`. Gateway membaca sampel dari agen dan tidak memerlukan akses ke socket Docker. Untuk build dari repositori, jalankan `cargo build --release --locked -p monrusy --features docker`. Gunakan binary hasil build di `target/release/` untuk pemeriksaan dan layanan.

**Akses ke socket Docker dengan daemon yang berjalan sebagai root praktis setara akses root pada host.** Anggota grup `docker` dapat membuat container yang mengubah berkas host. Daftar izin Monrusy hanya membatasi perintah aplikasi. Akun yang menguasai socket tetap bisa mengakses API Docker secara langsung. Jangan membuka socket ke jaringan atau memberi semua pengguna izin tulis lewat `chmod 666`.

### Izin Linux

Cek pemilik dan grup dengan `ls -l /var/run/docker.sock`. Jika socket dimiliki grup `docker`, tambahkan hanya akun layanan tepercaya. Contoh ini memakai akun tetap bernama `monrusy` yang sudah ada.

```sh
getent group docker || sudo groupadd docker
sudo usermod -aG docker monrusy
id monrusy
```

Mulai sesi baru atau restart layanan agar keanggotaan grup berlaku. Untuk [unit systemd bawaan](../deploy/monrusy.service) yang memakai `DynamicUser=yes`, gunakan `sudo systemctl edit monrusy` dan tambahkan pengaturan berikut sebagai pengganti langkah `usermod`.

```ini
[Service]
SupplementaryGroups=docker
```

Jalankan `sudo systemctl restart monrusy`. Untuk Docker rootless, gunakan akun pemilik daemon dan arahkan `socket_path` ke socket pengguna, misalnya `/run/user/1000/docker.sock`. Sesuaikan UID. Di Windows, pastikan akun proses boleh membuka named pipe Docker Engine.

### Konfigurasi dan pemeriksaan

Edit bagian yang sudah ada di `monrusy.toml` atau konfigurasi agen. Kedua daftar izin boleh dibiarkan kosong untuk pemantauan saja.

```toml
[docker]
enabled = true
# socket_path = "/var/run/docker.sock"
logs_allowed = ["web", "worker"]
restart_allowed = ["worker"]
```

Jalankan `monrusy doctor monrusy.toml` dengan akun, grup, dan variabel lingkungan yang dipakai layanan. Untuk agen, ganti nama file sesuai konfigurasi dan sediakan `MONRUSY_TOKEN` atau `MONRUSY_TOKEN_FILE`. Pemeriksaan menghubungi daemon dan meminta daftar container tanpa membaca log atau melakukan restart. Keberhasilan pemeriksaan tidak menjamin izin untuk operasi lainnya.

Jika Docker aktif tetapi fitur build tidak tersedia, socket tidak terjangkau, atau API menolak permintaan, `doctor` mengembalikan kode keluar gagal. Periksa pesan kesalahan, status daemon, jalur socket, dan izin akun. Saat `start`, kegagalan koneksi Docker hanya menonaktifkan kolektor Docker dan pemantauan host tetap berjalan. Setelah memperbaiki akses, mulai ulang Monrusy.

### Perintah Docker di Telegram

Gunakan admin yang terdaftar di konfigurasi bot. Pada gateway, pilih mesin dengan `/select node01` terlebih dahulu. Nama container harus cocok persis dengan daftar izin lokal pada mesin tujuan.

| Perintah | Fungsi |
| --- | --- |
| `/containers` | Tampilkan daftar dari sampel terakhir, status, jumlah restart, dan kode keluar jika tersedia. |
| `/logs worker` | Ambil hingga 50 baris terakhir dari container di `logs_allowed`. Hasil dibatasi panjangnya dan dikirim ke chat pribadi admin peminta. |
| `/restart worker` | Minta restart container di `restart_allowed`. Hanya admin peminta yang bisa mengonfirmasi dalam 60 detik. |
| `/restart container worker` · `/restart service worker` | Pilih target secara eksplisit jika nama container dan layanan sama. |

Buka chat pribadi dengan bot sebelum meminta log. Log dapat memuat token atau data sensitif dan akan melewati Telegram. Izinkan hanya container yang aman dibaca lewat kanal tersebut. Restart terikat pada mesin dan ID container saat permintaan dibuat. Jika container dibuat ulang, periksa `/containers` dan ajukan permintaan baru.

## Restart layanan

Aktifkan secara eksplisit pada mesin standalone atau agen connect. Hanya izinkan nama unit systemd atau nama internal Windows Service yang dikelola administrator tepercaya.

```toml
[services]
enabled = true
allowed = ["nginx", "postgresql"]
```

Pilih layanan dan tekan Konfirmasi dalam 60 detik. Hanya admin peminta bisa menyetujui satu kali untuk mesin dan layanan tersebut. Perubahan mesin aktif tidak mengalihkan tugas. AI tidak dapat menjalankan tindakan. Tidak ada akses shell bebas. Agen mengecek izin lokal sebelum memanggil systemctl atau sc.exe. Beri akun layanan izin minimum untuk unit yang dipilih melalui polkit atau Windows service ACL. Hindari akses root dan jangan izinkan layanan yang konfigurasi atau executable-nya bisa ditulis agen.

Setelah konfirmasi, tugas berlaku 60 detik dan hanya bisa diambil satu kali. Sinkronkan jam mesin. Agen menyimpan bukti penerimaan restart di `monrusy-receipts/` pada direktori kerja yang harus persisten dan dapat ditulis. Jika hasil tidak diketahui setelah timeout, periksa status dahulu. Restart tidak dicoba ulang otomatis. Windows menggunakan stop lalu start, sehingga kegagalan di tengah dapat meninggalkan layanan berhenti.

## Gateway opsional

1. Pada gateway jalankan `monrusy init gateway.toml`, pilih 3. Atur `MONRUSY_ADMIN` minimal 16 karakter sebagai kata sandi Basic untuk pengguna `admin`. Isi `NODE01_TOKEN` dengan kunci unik minimal 16 karakter, misalnya hasil `openssl rand -hex 32`. Tambahkan ID dan nama environment variable lain ke tabel `[agents]`. Gunakan token berbeda per mesin.
2. Jalankan `monrusy start gateway.toml`. Dashboard lokal tersedia di 127.0.0.1 port 8080. Untuk akses jarak jauh gunakan reverse proxy HTTPS privat yang meneruskan Authorization, misalnya Caddy dengan sertifikat valid. Batasi akses ke jaringan tepercaya.
3. Pada setiap mesin jalankan `monrusy init node.toml`, pilih 2, isi ID terdaftar dan origin gateway HTTPS. Atur `MONRUSY_TOKEN` sesuai kunci mesin atau gunakan `MONRUSY_TOKEN_FILE` (diprioritaskan). Jalankan `monrusy start node.toml`. Cek dengan `monrusy status node.toml`. Hanya gateway memerlukan kunci AI dan Telegram.
4. Amankan gateway seperti sistem administrasi. Gateway tepercaya dapat mengirim tugas ke agen. Aktifkan izin restart lokal hanya jika diperlukan. Agen tidak membuka port masuk. Tanpa gateway yang dapat dijangkau, sampel gagal dikirim dan agen mencoba lagi dengan sampel baru.

### Kompatibilitas

Konfigurasi lama tanpa mode dikenali melalui `server` untuk connect atau `[agents]` untuk gateway. Binary `monrusy-agent` dan `monrusy-server` tetap tersedia lewat `cargo build --release --workspace --locked`. [Contoh agen lama](../agent.example.toml) dan [contoh gateway lama](../server.example.toml) tetap didukung. Chat privat lama menggunakan `TELEGRAM_CHAT_ID` sebagai ID admin. Grup wajib menambahkan `[telegram]` dengan `enabled=true` dan `admin_ids`. Backup SQLite sebelum upgrade. Tabel baru dibuat saat startup. Gunakan file database terpisah untuk setiap mode dan mesin. Upgrade gateway dan agen agar fitur tugas tersedia.

## Metrik dan penyimpanan

- Default 15 detik per sampel, retensi 7 hari. Sesuaikan `[monitoring]` dengan `interval_seconds` (1–3600) dan `retention_days` (1–365). Atur `offline_seconds` di gateway lebih besar dari interval seluruh agen.
- CPU >90% selama 300 detik, RAM >90% selama 180 detik, disk tertinggi >85% atau kehilangan heartbeat 60 detik memicu insiden. Atur di `[rules]`. Gateway memeriksa mesin yang pernah mengirim sampel setiap 5 detik.
- Trafik memakai byte masuk dan keluar per detik. Lihat [aturan anomali](#anomali-dan-log-lokal).
- Retensi berlaku untuk sampel, antrean notifikasi, tugas dan cache tanya jawab. Status terbaru, insiden, analisis insiden, pengaturan, penggunaan dan audit tetap tersimpan. Lindungi direktori data dan backup seperti data administratif.

## AI opsional

Gunakan tabel berikut pada standalone atau gateway. Untuk Ollama lokal pilih `provider = "ollama"`, jalankan Ollama dan unduh model dengan `ollama pull qwen2.5:3b`. Untuk cloud pilih model yang mendukung Chat Completions.

```toml
[ai]
enabled = true
provider = "custom"
provider_name = "Gateway Saya"
api_base_url = "https://gateway.example.com/v1"
api_key_env = "GATEWAY_API_KEY"
model = "nama-model"
```

| Provider | Model contoh | Environment |
| --- | --- | --- |
| ollama | qwen2.5:3b | Tidak perlu |
| openai | gpt-4.1-mini | OPENAI_API_KEY |
| openrouter | openai/gpt-4.1-mini | OPENROUTER_API_KEY |
| custom / compatible | ID dari gateway model | MONRUSY_AI_API_KEY atau nama berakhiran _API_KEY |

Kunci hanya di environment. Rig mengirim metrik tanpa ID host dan pertanyaan pengguna atau jenis insiden saat diminta. Jangan masukkan rahasia dalam pertanyaan. Pertanyaan ikut tersimpan di cache lokal. Endpoint kustom memakai Bearer dan akhiran `/chat/completions`. Gunakan HTTPS kecuali loopback. Tidak ada fallback ke provider lain. Batas keluaran 256 token per respons, konteks Ollama 2.048 token, timeout 90 detik. Cache terpisah per provider, endpoint, model dan insiden atau sampel serta pertanyaan. Penggunaan menghitung respons sukses, termasuk jumlah respons tanpa laporan token. Provider cloud bisa mengenakan biaya.

### Tool calling baca saja

Pilih model yang mendukung function calling. Tambahkan `tools = true` pada bagian `[ai]` yang aktif, lalu mulai ulang Monrusy dan buka kembali TUI. Konfigurasi lama tanpa opsi ini tetap memakai chat biasa. Untuk konfigurasi gateway lama yang menyimpan `model` di tingkat atas, letakkan `tools` di tingkat yang sama.

```toml
[ai]
enabled = true
provider = "ollama"
model = "qwen2.5:3b"
tools = true
```

TUI menampilkan **Read-only tools** saat opsi aktif. Coba “Which disk will fill up first?” atau `/ask Ada lonjakan RAM hari ini?` di Telegram. Model memilih tool saat pengguna bertanya lewat chat, `/ask` atau `/diagnose`. Analisis insiden dengan `/analyze` memakai snapshot saat insiden dibuka. Monitoring, alert, dan menu perintah lokal tetap berjalan tanpa model.

| Tool | Data yang bisa diterima provider |
| --- | --- |
| `get_memory` | RAM saat ini di TUI lokal, rata-rata dan puncak hingga 60 sampel di arsip |
| `get_disk_forecast` | Hingga lima mount, penggunaan, ruang kosong, dan estimasi waktu penuh |
| `get_containers` | Jumlah container dan hingga lima nama beserta status, restart, exit, CPU dan memori |
| `get_anomalies` | Hingga lima lonjakan di sesi lokal atau insiden anomali aktif maupun dibuka dalam 24 jam terakhir |
| `get_incidents` | Hingga lima insiden aktif atau dibuka dalam 24 jam terakhir, hanya dari SQLite |
| `get_security_summary` | Status laporan, jumlah temuan, Critical dan KEV saat Security aktif |
| `get_processes` | Hingga lima nama proses, CPU dan RAM tanpa argumen perintah |
| `get_logs` | Jumlah baris yang memuat error, warn, timeout, denied dan panic pada satu alias `[logs]` |
| `get_container_logs` | Penghitung yang sama untuk satu container di `[docker].logs_allowed` saat fitur Docker aktif |

**Batas akses.** Model tidak memilih mesin, menjalankan shell, mengubah konfigurasi, atau me-restart layanan. Gateway hanya menawarkan data agen yang tersimpan. Proses dan log tersedia pada standalone dan TUI lokal. Untuk log, sebutkan alias atau nama container secara persis, misalnya “How many errors are in the api log?”. Monrusy menghitung pola secara lokal dari maksimal 50 baris terakhir (16 KiB untuk file, 3.200 karakter untuk Docker). Baris mentah tidak masuk ke prompt. Angka nol hanya berlaku untuk potongan yang terbaca.

**Privasi dan biaya.** Jika diaktifkan, nama proses, nama container, mount dan jenis insiden dapat dikirim ke provider pilihanmu. Gunakan provider tepercaya. Tiap hasil dibatasi sekitar 420 karakter. Satu pertanyaan boleh memakai maksimal tiga panggilan tool secara total, termasuk panggilan paralel, dan hingga empat permintaan model dalam 90 detik. Skema tool dan hasilnya memakai token. Jawaban yang memakai tool tidak disimpan di cache jawaban server. Statistik penggunaan server mencatat tiap respons provider, sedangkan TUI tetap hanya membaca SQLite. Jika model menolak skema tool, gunakan model yang mendukungnya atau atur `tools = false`.

## Layanan dan pengujian

**Linux** — Pasang binary di `/usr/local/bin/monrusy`, konfigurasi di `/etc/monrusy/monrusy.toml` dan variabel rahasia dalam `/etc/monrusy/monrusy.env` (root, 0600). Salin [unit systemd](../deploy/monrusy.service) ke /etc/systemd/system/. Jalankan `systemctl daemon-reload` lalu `systemctl enable --now monrusy`. State tersimpan di /var/lib/monrusy. DynamicUser dapat membatasi volume yang terlihat. Gunakan akun khusus bila perlu delegasi izin restart.

**Windows** — Gunakan [WinSW](https://github.com/winsw/winsw/releases) bernama `MonrusyService.exe`, [XML layanan](../deploy/MonrusyService.xml), `monrusy.exe` dan `monrusy.toml` dalam direktori yang hanya dapat diubah administrator. Buat `%ProgramData%\Monrusy\state` dan beri LocalService izin tulis hanya pada direktori state. Sediakan environment untuk proses service secara aman. Jalankan `.\MonrusyService.exe install` dan `.\MonrusyService.exe start` dari PowerShell administrator.

Jalankan `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, dan `cargo test --workspace --locked`. CI menjalankan pemeriksaan di Linux dan Windows serta mengemas binary dan contoh konfigurasi.

## API v1

Semua rute di bawah memakai prefiks `/api/v1`. Waktu berupa Unix detik. Gunakan HTTP Basic admin untuk dashboard, riwayat dan analisis. Ingest, status agen dan tugas memakai Bearer.

| Metode dan rute | Hasil |
| --- | --- |
| POST /metrics | Bearer token per agen, JSON seperti di bawah, sukses 204 |
| GET /servers | Status dan sampel terakhir tiap mesin |
| GET /servers/{id}/metrics | Maksimal 40.320 sampel, urut dari paling lama |
| GET /incidents | Maksimal 500 insiden, aktif lebih dulu |
| POST /incidents/{id}/analyze | Sertakan header `X-Monrusy: 1`, hasil JSON dengan field `analysis`, 404 jika ID tidak ada, 503 jika model gagal |

```json
{"id":"node01","os":"linux","cpu":34.2,"ram":58.5,"disk":77.0,"volumes":[{"mount":"/data","total":100000000000,"free":23000000000},{"mount":"/","total":50000000000,"free":30000000000}],"bytes_sec":10240,"uptime":300}
```

Field `volumes` bersifat opsional agar sampel lama tetap terbaca. Setiap entri memuat `mount` serta `total` dan `free` dalam byte. Nilai `disk` harus sesuai dengan persentase tertinggi dari semua volume. Jika tidak ada volume terukur, agen mengirim `disk: null`. Perbarui agen dan gateway untuk melihat rincian baru.

Layanan menghitung ulang `volumes[].forecast` saat menerima sampel. Hasil API menyertakan `learning`, `bytes_per_day`, `seconds` (durasi tersisa saat sampel diambil atau `null`) dan `warning`.

Nama mount tersimpan di SQLite dan ikut terkirim ke gateway jika dipakai. Monrusy menghapus daftar volume dari metrik sebelum meminta analisis AI. Perintah `/disk` berjalan tanpa AI.

Endpoint tambahan menggunakan Bearer token agen terikat ID mesin.

| Metode dan rute | Fungsi |
| --- | --- |
| GET /agents/{id}/status | Waktu heartbeat terakhir dan status online |
| POST /tasks/{id} | Ambil satu tugas mesin secara atomik atau 204 |
| POST /tasks/{id}/result | Laporkan ID tugas dan hasil. Duplikat ditolak dengan 409 |

Dashboard menggunakan Askama dan HTMX 2.0.4 dengan lisensi yang disertakan.
