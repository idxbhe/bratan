# Bratan 0.6.10 — Perbaikan input terminal

**Keenam fase selesai.** Kesebelas temuan fungsional berhasil direproduksi dan diperbaiki. Keempat tes kinerja lulus. Pengguna juga mengonfirmasi bahwa ketiga uji manual pada fase 6 lulus. Riwayat pekerjaan sebelumnya tersedia lewat `git show 6cdd678:TODO.md`.

## Hasil validasi ulang

Pada 30 Desember 2026, **244 tes fungsional terkait lulus** di folder kerja berbasis `6cdd678`, termasuk perubahan lokal yang sudah ada. Uji tambahan memakai jendela tersembunyi, pesan sintetis, clipboard uji dan rekaman perintah keluar dari klien. Perilaku encoder diuji dengan libghostty dan scrollback diuji pada ConPTY bawaan. Pengujian ini belum mencakup interaksi manual dengan semua perangkat atau IME.

Nomor temuan mengikuti laporan audit. Untuk setiap butir, tambahkan tes regresi yang gagal pada kondisi awal, lakukan perbaikan, lalu centang setelah hasil yang diharapkan terbukti. Gunakan waktu sintetis untuk menguji batas waktu shortcut.

## Fase 1 — Pastikan input mencapai panel yang dimaksud

[App::send_all dan App::mouse](crates/client/src/app.rs) · [WindowView](crates/client/src/view.rs) · [Tes view](crates/client/tests/view.rs)

- [x] **#1 Fokus saat berpindah panel.** Dengan fokus awal di panel 2, klik panel 1 atau tekan `Alt+Left`. Sebelum snapshot baru, klien mengirim `FocusPane(1)` tetapi tombol dan teks IME masih ke panel 2. Setelah permintaan fokus berhasil dikirim, perbarui tujuan lokal untuk panel yang valid. Tangani snapshot lama, kegagalan kirim dan panel yang ditutup.
  - Uji perpindahan cepat 2 → 1 → 2, termasuk saat zoom. Tombol, teks IME dan paste baru harus menuju panel yang dipilih tepat sekali. Konfirmasi paste yang sudah terbuka tetap terikat ke panel asal.
- [x] **#4 Klik di luar Command Palette.** Klik kanan di atas panel 1 menghasilkan `Paste("demo")` saat palet terbuka. Klik kiri di titik yang sama tidak mengirim perintah. Tangani klik luar sebelum aksi panel dan konsumsi pasangan tekan–lepas.
  - Uji klik kiri dan kanan pada baris, area kosong dan luar palet. Klik luar menutup palet tanpa paste, pembukaan menu panel, seleksi atau event mouse ke TUI. Klik kiri pada baris tetap menjalankan satu aksi.

**Verifikasi fase 1.** Sebanyak 206 tes klien lulus, termasuk tiga tes regresi baru. Di jendela tersembunyi, klik panel 1 lalu Alt+Right ke panel 2 mengarahkan tombol, teks IME dan paste sintetis ke panel yang dipilih sebelum snapshot tiba. Klik kiri dan kanan di luar palet menutupnya tanpa perintah ke panel, baik saat pelacakan mouse aktif maupun mati. Uji zoom juga mencakup perpindahan cepat, snapshot terlambat dan pemulihan layout dengan revisi nol.

## Fase 2 — Jaga urutan tombol dan batasi pengulangan shortcut

[App::on_key dan App::idle](crates/client/src/app.rs) · [KeybindMatcher](crates/client/src/shortcuts.rs) · [Tes shortcut](crates/client/tests/app.rs) · [Tes keyboard](crates/client/tests/input.rs) · [Tes target](crates/client/tests/view.rs)

- [x] **#2 Shortcut tertunda saat fokus berubah.** Dengan `ctrl+a>c=new_tab`, tekan dan lepas `Ctrl+A` di panel 2, pindah ke tab panel 3, lalu tunggu 1,1 detik. Panel 2 menerima pelepasan A dan panel 3 menerima penekanannya. Ikat urutan tertunda ke konteks asal dan batalkan saat target berubah atau hilang. Uji juga perpindahan workspace, kehilangan fokus, pembukaan dialog dan koneksi ulang.
- [x] **#6 Urutan tekan dan lepas.** Pada panel yang sama, timeout dan tombol lanjutan yang tidak cocok menghasilkan `Release` sebelum `Press`. Saat shortcut cocok, kedua pelepasan tetap lolos. Simpan urutan event selama menunggu dan catat tombol yang dipakai aksi lokal hingga dilepas.
  - Saat cocok, jalankan aksi sekali tanpa mengirim tombol yang dikonsumsi. Saat gagal atau kedaluwarsa di target yang sama, teruskan semua event berurutan tepat sekali. Uji modifier yang sudah diteruskan, Kitty dengan pelaporan event dan Win32 mode 9001.
- [x] **#3 Aksi ganda saat tombol ditahan.** `Press → Repeat → Release` pada `Ctrl+Shift+V/T/W` masing-masing menghasilkan dua permintaan paste, tab baru atau `CloseTabIfIdle`. Jalankan aksi ini hanya pada penekanan pertama. Uji penekanan kedua setelah dilepas, perubahan modifier saat ditahan dan pintasan kustom. Pertahankan pengulangan untuk mengetik, navigasi, scroll dan zoom.

**Verifikasi fase 2.** Sebanyak 280 tes terkait lulus. Uji jendela tersembunyi dengan waktu dan clipboard sintetis memastikan pembatalan saat berpindah target lalu kembali, kehilangan fokus, membuka dialog atau simulasi koneksi ulang. Urutan yang cocok hanya membuka satu tab. Saat batas waktu tercapai, encoder Kitty dengan pelaporan event dan Win32 mode 9001 sama-sama menghasilkan A ditekan, A dilepas, lalu Ctrl dilepas. Menahan `Ctrl+Shift+V/T/W` hanya memicu satu aksi per penekanan. Menahan `Ctrl+Tab` tetap melewati tab Settings.

## Fase 3 — Pertahankan scrollback dan jumlah ketikan

[InputMode dan to_ghostty_key](crates/server/src/keymap.rs) · [Penanganan input panel](crates/server/src/pane.rs) · [Tes pane](crates/server/tests/pane.rs) · [Tes VT](crates/server/tests/m0_vt.rs)

- [x] **#5 Scrollback kembali ke bawah.** Klien mengirim `Scroll(PageUp)` lalu `PageUp/Release`. Pada ConPTY bawaan posisi berubah 128 → 104 → 128 setelah gambar ulang. Tanpa pelepasan posisi tetap 104. Setelah fase 2, pisahkan penulisan event ke PTY dari keputusan menggulir ke bawah.
  - Uji `Shift+PageUp` berulang, `Shift+PageDown`, pelepasan modifier dan gambar ulang. Pertahankan posisi setelah pelepasan, teruskan pelepasan yang dibutuhkan aplikasi dan pastikan pengetikan biasa kembali ke baris terbaru.
- [x] **#10 Pengulangan pada VT dan Kitty.** Klien mempertahankan `repeat_count = 4` dari `WM_KEYDOWN`. Encoder VT menghasilkan satu `a` dan Kitty dengan pelaporan lengkap menghasilkan satu event. Terapkan jumlah pengulangan di jalur encoder yang memerlukannya tanpa menggandakan hitungan Win32.
  - Uji hitungan 1 dan 4 untuk karakter dan panah. Empat ketikan menghasilkan empat karakter atau event setara, diikuti satu pelepasan. Mode 9001 tetap membawa hitungan 4 sekali. Periksa kembali AltGr, dead key, IME dan Shift+Enter.

**Verifikasi fase 3.** Setelah dua PageUp, pelepasan Shift tetap dikirim ke ConPTY dan gambar ulang mempertahankan posisi 79. PageDown kembali ke 103 dan mengetik kembali ke 127 tanpa menunggu echo. Untuk A dan panah atas, hitungan 1 dan 4 sesuai dengan rangkaian event terpisah pada VT dan Kitty. Mode 9001 membawa hitungan sekali. Dari 102 tes yang dijalankan, 101 langsung lulus dan dua tes tambahan untuk delegasi COM diabaikan. Tes pencarian saat output padat gagal sekali (P99 2,8996 ms, maksimum 17,0317 ms), lalu lulus saat diulang (1,9656 ms dan 2,2397 ms). Tanpa pencarian, uji ulang mencatat 0,3603 ms dan 0,3798 ms.

## Fase 4 — Akhiri drag dan salin seleksi dengan benar

[App::mouse dan App::on_msg](crates/client/src/app.rs) · [Selection](crates/client/src/selection.rs) · [Drag panel](crates/client/src/view.rs)

- [x] **#8 Seleksi tersangkut.** Setelah `WM_MOUSELEAVE` tanpa pelepasan yang diterima jendela, gerakan tanpa tombol masih mengirim `SetSelection`. Perilaku sama muncul setelah fokus hilang dan kembali. Tangkap mouse selama drag, periksa status tombol dan bersihkan `mouse_down` serta titik awal seleksi saat batal. Uji pelepasan di luar jendela dan penutupan panel asal. Gerakan berikutnya tidak boleh mengubah seleksi atau clipboard.
- [x] **#9 Pembatas panel tersangkut.** Setelah `WM_CAPTURECHANGED`, gerakan tanpa tombol masih mengirim `SetRatio`. Akhiri drag pembatas saat capture atau fokus hilang. Uji bahwa rasio tetap, drag berikutnya berfungsi dan pembatalan drag tab tetap mengembalikan urutannya.
- [x] **#11 Copy on select.** Klik ganda dan tiga kali menghasilkan `SelectWord` dan `SelectLine` tanpa `CopySelection`. Drag biasa menyalin dengan benar. Saat opsi aktif, salin sekali setelah seleksi kata, baris, karakter atau persegi panjang berhasil. Uji opsi mati, klik tunggal, seleksi kosong dan drag batal agar teks lama tidak ikut tersalin.

**Verifikasi fase 4.** Jendela tersembunyi menerima pesan Windows sintetis. Melepas tombol di luar jendela menyalin sekali. Kehilangan fokus, capture atau status tombol menghentikan drag tanpa menyalin. Penutupan panel melepaskan capture. Setelah pembatalan, pembatas bisa digeser lagi dan tab kembali ke urutan semula. Tes panel juga memastikan seleksi gagal atau kosong tidak menyalin teks lama.

## Fase 5 — Teruskan mouse ke aplikasi terminal

[Pengiriman mouse klien](crates/client/src/app.rs) · [MouseEvent](crates/proto/src/input.rs) · [Encoder panel](crates/server/src/pane.rs)

- [x] **#7 Drag dan modifier pada TUI.** Saat Ctrl atau Alt ditahan, klien mengirim `Mods(0)`. Saat drag, gerakan kehilangan identitas tombol. Pada mode 1002 + SGR, ukuran pesan tekan/gerak/lepas adalah 9/0/9 byte. Dengan status tombol lengkap hasilnya 9/10/9 byte.
  - Pertahankan panel dan tombol asal sampai pelepasan, teruskan modifier pada klik dan roda, lalu sinkronkan `set_any_button_pressed` dengan status drag. Gunakan penanganan pembatalan fase 4.
  - Uji mode 1000, 1002 dan 1003. Periksa isi laporan SGR saat bergerak dengan dan tanpa tombol, termasuk lintas panel. Pertahankan Shift untuk seleksi lokal, Ctrl+klik tautan dan scroll normal ketika pelacakan mati.

**Verifikasi fase 5.** Tes klien memeriksa tombol kiri, tengah, kanan, Ctrl, Alt, roda, seleksi Shift, perpindahan lintas panel dan pembatalan. Di jendela tersembunyi, Ctrl+drag kanan melewati pembatas tetap mengirim tiga event dengan Ctrl dan tombol kanan ke panel awal. Encoder diuji dengan isi laporan SGR. Mode 1000 hanya melaporkan klik dan roda, 1002 juga melaporkan drag dan 1003 juga melaporkan gerakan tanpa tombol. Identitas tombol pada gerakan sudah cukup untuk menghasilkan laporan drag pada versi libghostty ini. Status tombol juga diselaraskan pada setiap event.

## Fase 6 — Selidiki latensi dan verifikasi akhir

[Uji beban panel](crates/server/tests/pane.rs) · [Uji perjalanan klien–server](crates/server/tests/session.rs) · [Skrip tes](scripts/test.ps1)

Pada uji ulang, P99 input saat output padat adalah 0,347 ms dan dengan pencarian 0,276 ms. Keduanya lulus. `remote_input_round_trip_is_fast` gagal pada ketiga percobaan berikut. Batas lokal P99 < 3 ms dan maksimum < 10 ms.

| Percobaan | P99 (ms) | Maksimum (ms) | Batas terlewati |
| --- | ---: | ---: | --- |
| 1 | 7,8833 | 9,7870 | P99 |
| 2 | 3,7440 | 8,3198 | P99 |
| 3 | 2,3052 | 13,1754 | Maksimum |

Ulangi tes berikut tiga kali secara berurutan dengan pengaturan debug di [AGENTS.md](AGENTS.md).

```powershell
cargo test --offline --locked --workspace --test session -- --test-threads=1 --exact --nocapture remote_input_round_trip_is_fast
```

- [x] **Cari sumber keterlambatan.** Pada sampel 13,1754 ms, waktu tunggu di panel hanya 0,0303 ms. Ukur antrean klien, pengiriman pipe, pemrosesan server dan penerimaan balasan pada sampel yang sama. Bandingkan kondisi diam dan output padat. Catat semua percobaan serta beban mesin sebelum menyimpulkan penyebab.
- [x] **Verifikasi otomatis.** Jalankan `.\scripts\test.ps1 Functional` lalu `.\scripts\test.ps1 Performance` berurutan di target debug standar. Pertahankan ambang asli. Catat hasil, tes yang diabaikan dan kegagalan yang masih berulang. Jalankan `git diff --check`.
- [x] **Verifikasi manual.** Pengguna mengonfirmasi ketiga skenario berikut lulus dengan IME dan mouse fisik.
  - **Fokus IME.** Saat fokus berpindah 2 → 1 → 2 sebelum snapshot berikutnya, setiap teks yang dikomit masuk tepat sekali ke panel tujuan.
  - **Seleksi.** Setelah tombol mouse dilepas di luar jendela, gerakan berikutnya tidak mengubah seleksi.
  - **Drag lintas panel.** Pada TUI dengan pelacakan mouse aktif, Ctrl+drag kanan mengirim peristiwa tekan, gerak dan lepas ke panel awal. Ctrl tetap aktif pada ketiganya.

### Hasil fase 6 setelah `0f62d41`

Tiga percobaan awal menggunakan perintah di atas. Selanjutnya, enam percobaan memakai pencatat waktu sementara dalam proses yang sama, dengan satu permintaan aktif dan 50 sampel per percobaan. Kondisi diam menjalankan `cmd.exe /d /q /k`, kondisi padat menjalankan `emit-seq flood`. CPU adalah rata-rata seluruh mesin (4 prosesor logis) selama perintah Cargo, termasuk kompilasi 7,74 detik pada percobaan pertama. Pencatat waktu sudah dilepas. Semua ambang pengujian tetap.

| Percobaan | CPU | P99 (ms) | Maksimum (ms) | Hasil |
| --- | ---: | ---: | ---: | --- |
| Padat 1 | 28,2% | 9,5264 | 21,7874 | Gagal keduanya |
| Padat 2 | 72,6% | 1,8144 | 1,8208 | Lulus |
| Padat 3 | 79,7% | 1,4394 | 2,0160 | Lulus |
| Ukur diam 1 | 45,7% | 2,7417 | 15,7671 | Gagal maksimum |
| Ukur padat 1 | 73,7% | 1,9887 | 2,2928 | Lulus |
| Ukur diam 2 | 29,7% | 0,7443 | 1,3376 | Lulus |
| Ukur padat 2 | 69,7% | 0,8268 | 1,3192 | Lulus |
| Ukur diam 3 | 17,4% | 4,0695 | 16,0260 | Gagal keduanya |
| Ukur padat 3 | 66,8% | 3,2735 | 5,4103 | Gagal P99 |

Rincian berikut dalam mikrodetik dan dibulatkan ke bawah. Setiap baris mengikuti satu permintaan. Klien tes menulis langsung tanpa antrean kirim. Durasi pipe mencakup serialisasi, penjadwalan dan pembacaan sampai pesan terurai. Kolom penerusan mencakup perjalanan dari penulisan PTY sampai `forward_event` di server. Kolom terakhir mencakup antrean penerima klien dan pemrosesan sampai `pump_until` kembali.

| Sampel | Siapkan | Pipe masuk | Dispatch server | Antre panel | Tulis PTY | Penerusan | Antre penulis | Pipe keluar | Klien |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Diam 1 maks. | 5 | 78 | 30 | 27 | 11 | 3943 | 28 | 70 | 11573 |
| Diam 3 maks. | 5 | 50 | 47 | 1001 | 75 | 14662 | 20 | 57 | 106 |
| Padat 3 P99 | 6 | 81 | 41 | 28 | 12 | 2087 | 599 | 177 | 242 |
| Padat 3 maks. | 6 | 69 | 42 | 34 | 11 | 1348 | 34 | 79 | 3786 |

**Kesimpulan sementara.** Keterlambatan terbesar berpindah antara penerusan event dan penerimaan klien, termasuk saat diam. Pada percobaan awal padat 1, waktu panel sendiri mencapai 21,0605 ms pada sampel maksimum. Tidak ada satu penyebab yang konsisten. Untuk memisahkan waktu tunggu thread dan biaya pemrosesan, ukur waktu pengambilan event oleh thread penerus, pemrosesan `Ev::Pane` oleh loop server dan pengambilan balasan oleh klien.

**Verifikasi otomatis awal.** `.\scripts\test.ps1 Functional` meluluskan 861 tes dan melewati empat tes kinerja. Tujuh tes diabaikan, dua untuk delegasi COM dan lima untuk WSL. `.\scripts\test.ps1 Performance` meluluskan tiga dari empat tes. Tanpa pencarian, P99 panel 0,3433 ms dan maksimum 0,5140 ms. Dengan pencarian, hasilnya 0,3991 ms dan 3,9434 ms. `remote_input_round_trip_is_fast` gagal pada P99 6,3096 ms (waktu panel 0,0360 ms), maksimum 6,5993 ms (waktu panel 0,0720 ms). Clippy pada target terkait, rustfmt pada berkas yang diubah dan `git diff --check` lulus. Uji jendela tersembunyi memakai pesan sintetis, termasuk teks IME setelah perpindahan panel. Saat itu, verifikasi manual dengan IME dan mouse fisik serta aplikasi TUI belum dilakukan.

### Hasil fase 6 setelah `5166a9d`

**Jalur balasan.** [Pengukuran tiap tahap dan seluruh percobaan](docs/input-latency.md) menunjukkan jeda panjang saat mengambil pesan yang sudah dikirim. Pada satu sampel diam 25,3506 ms, jeda dari penerus panel ke loop server mencapai 24,8410 ms. [SessionReceiver](crates/server/src/session/receiver.rs) kini memakai `Select` pada antrean yang sama di server, klien GUI dan klien tes. Enam percobaan pembanding baru lulus. Dua tes baru memeriksa tenggat, urutan pesan dan penutupan antrean.

**Uji ulang tanpa penanda waktu.** Perintah Cargo di atas dijalankan tiga kali secara berurutan dengan output padat. Ketiganya lulus dengan ambang asli.

| Percobaan | CPU | P99 (ms) | Maksimum (ms) |
| --- | ---: | ---: | ---: |
| 1 | 64,1% | 1,2984 | 1,9603 |
| 2 | 66,7% | 1,0486 | 1,2206 |
| 3 | 58,7% | 0,6438 | 0,6651 |

**Verifikasi otomatis.** `.\scripts\test.ps1 Functional` meluluskan 863 tes. Tujuh tes diabaikan, dua untuk delegasi COM dan lima untuk WSL. Empat tes kinerja dijalankan terpisah sesudahnya lewat `.\scripts\test.ps1 Performance` dan semuanya lulus.

| Tes | P99 (ms) | Maksimum (ms) |
| --- | ---: | ---: |
| Input saat output padat | 0,4130 | 0,6364 |
| Input saat output padat dengan pencarian | 0,2667 | 0,5622 |
| Perjalanan klien–server | 0,6677 | 0,7022 |

Median waktu tunggu UI 485 µs pada 24 frame. Clippy untuk target terkait serta `git diff --check` lulus. Rustfmt lulus pada empat berkas Rust. Di `crates/server/src/session.rs`, tujuh perbedaan format sudah ada di `4ff2292` dan tidak berubah.

**Uji aplikasi konsol.** Aplikasi sementara di ConPTY mengaktifkan mode 1002 dan 1006. Klien tes mengirim Ctrl+drag kanan dan teks `漢` lewat pipe. `ReadConsoleInputW` menerima tekan di (0, 1), gerak ke (1, 1) dan lepas di (1, 1), semuanya dengan Ctrl. Rekaman berikutnya memuat U+6F22. Keempat penulisan dikonfirmasi. Uji ini memakai perintah sintetis dan belum mencakup komposisi IME atau mouse fisik.
