# Alur kerja Monrusy

[Mulai cepat](../README.md) · [Panduan operasi](operasi.md)

## Monitoring dan peringatan

Standalone memproses data di mesin yang dipantau. Dalam mode connect, agen mengirim sampel ke gateway. Hanya gateway yang memeriksa apakah mesin lain berhenti mengirim data.

```mermaid
flowchart TD
    A["Ambil sampel CPU, RAM, disk, trafik, dan uptime"] --> B{"Mode agen"}
    B -->|Standalone| C["Simpan di SQLite lokal"]
    B -->|Connect| D["Kirim sampel ke gateway via HTTPS"]
    D --> E{"Diterima?"}
    E -->|Ya| F["Simpan di SQLite gateway"]
    E -->|Tidak| G["Tunggu sampel berikutnya"]
    G --> A
    C --> H["Evaluasi ambang, durasi dan lonjakan dari riwayat per mesin"]
    F --> H
    I["Gateway memeriksa heartbeat setiap 5 detik"] --> J{"Status insiden berubah?"}
    H --> J
    H --> R["Ukur tren ruang bebas tiap volume"]
    R --> S{"Baru masuk batas hari menuju penuh?"}
    S -->|Ya| M
    S -->|Tidak| T["Perbarui proyeksi tanpa pesan"]
    J -->|Tidak| K["Tanpa notifikasi baru"]
    J -->|Ya| L["Buka atau tutup insiden"]
    L --> M{"Notifikasi dijeda?"}
    M -->|Ya| K
    M -->|Tidak| N["Masukkan pesan ke antrean"]
    N --> O{"Telegram aktif?"}
    O -->|Ya| P["Kirim pesan dan coba lagi jika gagal"]
    O -->|Tidak| Q["Simpan hingga terkirim atau retensi berakhir"]
```

TUI membaca sampel dan insiden dari SQLite. Perintah `monrusy tui --local` langsung membaca metrik mesin dan menyimpan riwayat di memori selama sesi.

## Restart layanan dari Telegram

Hanya admin yang meminta restart dapat mengonfirmasinya. Tugas tetap terikat pada mesin dan layanan yang dipilih saat permintaan dibuat.

```mermaid
flowchart TD
    A["Admin meminta restart"] --> B{"Chat dan pengirim diizinkan?"}
    B -->|Tidak| C["Abaikan"]
    B -->|Ya| D["Buat permintaan untuk mesin dan layanan"]
    D --> E{"Admin yang sama mengonfirmasi dalam 60 detik?"}
    E -->|Tidak| F["Batalkan atau biarkan kedaluwarsa"]
    E -->|Ya| G["Tandai tugas siap diambil"]
    G --> H{"Siapa yang mengambil tugas?"}
    H -->|Standalone| I["Pekerja lokal"]
    H -->|Gateway| J["Agen terautentikasi mengambil tugas via HTTPS"]
    I --> K{"Layanan diizinkan di mesin tujuan?"}
    J --> K
    K -->|Tidak| L["Tolak restart"]
    K -->|Ya| M["Minta systemd atau Windows Service Manager melakukan restart"]
    M --> N["Catat hasil dan beri tahu admin"]
    L --> N
```

Tugas hanya dapat diambil sekali. Jika hasilnya tidak diketahui, periksa `/service NAMA` sebelum mengirim permintaan baru. [Atur izin layanan](operasi.md#restart-layanan).

## Chat terminal

```mermaid
flowchart LR
    A["Monitor dan draf chat"] --> B{"Enter pada pesan?"}
    B -->|Tidak| A
    B -->|Ya| C{"AI aktif dan sampel tersedia?"}
    C -->|Tidak| D["Tampilkan petunjuk"]
    C -->|Ya| E["Kirim pertanyaan, metrik tanpa ID dan konteks ke provider"]
    E --> G{"Model meminta tool baca?"}
    G -->|Tidak| F["Tampilkan jawaban"]
    G -->|Ya| H{"Tool aktif, argumen valid dan anggaran cukup?"}
    H -->|Ya| I["Baca data mesin pilihan dan batasi ringkasan"]
    I --> J["Kirim hasil ke model"]
    H -->|Akses ditolak| J
    H -->|Batas terlampaui| K["Hentikan permintaan"]
    J --> G
```

## Analisis AI sesuai permintaan

```mermaid
flowchart TD
    A["Permintaan analisis dari Telegram, dashboard, atau API"] --> B{"AI aktif?"}
    B -->|Tidak| C["Tampilkan status AI nonaktif"]
    B -->|Ya| D{"Jenis permintaan"}
    D -->|Insiden| E["Ambil snapshot saat insiden dibuka"]
    D -->|Diagnosis atau pertanyaan| F["Ambil sampel terbaru"]
    E --> G{"Ada hasil di cache?"}
    F --> G
    G -->|Ya| H["Tampilkan hasil tersimpan"]
    G -->|Tidak| I["Hapus ID mesin dari metrik"]
    I --> J["Kirim ke provider melalui Rig"]
    J --> K{"Berhasil?"}
    K -->|Ya| L["Catat penggunaan dan cache jawaban tanpa tool"]
    L --> H
    K -->|Tidak| M["Laporkan kegagalan analisis"]
```

Monitoring tetap berjalan saat provider gagal. Pertanyaan dikirim ke provider. Jawaban Telegram yang menggunakan tool tidak masuk ke cache. Jangan sertakan kredensial. [Pilih provider AI](operasi.md#ai-opsional).

## Laporan keamanan opsional

```mermaid
flowchart TD
    A["Laporan Trivy atau OSV-Scanner lokal"] --> B{"Semua sumber terbaca dan cukup baru?"}
    B -->|Ya| C["Ringkas temuan dan cocokkan KEV jika tersedia"]
    B -->|Tidak| D["Tandai Incomplete"]
    C --> E["Standalone atau gateway terautentikasi"]
    D --> E
    E --> F{"Laporan lengkap?"}
    F -->|Ya| G["Bandingkan dengan temuan sebelumnya"]
    F -->|Tidak| H["Pertahankan temuan sebelumnya"]
    G --> I["SQLite dan tab Security"]
    H --> I
    I --> J{"Perubahan memenuhi aturan dan tidak dibisukan?"}
    J -->|Ya| K["Antrean notifikasi"]
```
