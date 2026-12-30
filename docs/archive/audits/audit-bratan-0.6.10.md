# Audit fungsional dan performa Bratan 0.6.10

Acuan kode `e9e28bc` pada Windows x64. Audit ini mencakup alur input, tata letak, pergantian workspace, siklus hidup shell, notifikasi agen, konfigurasi, penyimpanan sesi, dan sebagian pekerjaan CPU saat menggambar. Tidak ada perubahan perilaku aplikasi dalam audit ini.

**Prioritas pertama adalah menjaga agar tujuan input selalu terlihat.** Setelah itu, benahi panic ketika workspace berpindah dan cegah penyimpanan Settings saling menimpa. Ketiganya berpotensi mengganggu pekerjaan pengguna secara langsung. Urutan ini mempertimbangkan dampak dan kemudahan pemulihan. Frekuensi kejadian di komputer pengguna belum diketahui.

## Tujuh kasus yang dapat diulang

| Urutan | Temuan | Bukti terkuat | Batas bukti |
| --- | --- | --- | --- |
| 1 | Input menuju panel tersembunyi | Model, tampilan, pesan input, dan pemuatan ulang JSON | Pesan diperiksa sebelum dikirim ke shell |
| 2 | Panic ketika workspace diambil jendela lain | Pemanggilan langsung `bar_slots` pada keadaan transisi | Bergantung pada urutan pemrosesan pesan UI |
| 3 | Perubahan Settings hilang meski dua penyimpanan sukses | Dua penulis pada satu file uji | Urutan tumpang tindih sengaja diatur |
| 4 | Ukuran terminal tertinggal setelah workspace kembali | Dua klien, pipe, shell dan frame server nyata | Ukuran jendela disimulasikan |
| 5 | Restart menghilangkan tanda gagal padahal shell tidak ada | Server dan `List` melalui pipe | Diuji dengan executable yang tidak ditemukan |
| 6 | Panel hasil pemulihan memakai batas tetap | Konfigurasi, JSON dan `restore_effects` | Tidak mengukur konsumsi RAM atau jumlah baris yang hilang |
| 7 | Membatalkan paste menghapus status agen yang menunggu | Hook uji, server, dialog dan snapshot | Tanpa clipboard sistem atau layanan agen eksternal |

### 1. Fokus dan panel yang diperbesar bisa berbeda

Buat satu tab berisi panel 1 dan 2. Perbesar panel 2 dengan `toggle_split_zoom`, lalu jalankan `goto_split:next`. Pada model yang dihasilkan, hanya panel 2 terlihat, sedangkan `WindowView::input(Text("x"))` menghasilkan pesan ke panel 1. Setelah simpan dan muat ulang, nilai tetap `focused = 1` dan `zoomed = Some(2)`.

[GotoSplit](../../../crates/client/src/view.rs#L1865) memakai semua panel untuk Next dan Previous. Navigasi arah memakai daftar yang terlihat, sehingga pengujian dengan Alt+panah saja tidak mewakili kasus ini. [FocusPane](../../../crates/server/src/model.rs#L339) mengubah fokus tanpa menyelaraskan zoom. [Tampilan](../../../crates/client/src/view.rs#L1566) mengikuti zoom, sedangkan [input](../../../crates/client/src/view.rs#L2071) mengikuti fokus. Klik agen juga memakai [FocusPane](../../../crates/client/src/view.rs#L1260).

**Perbaikan yang disarankan.** Jika fokus berpindah dalam tab yang sedang diperbesar, pindahkan zoom ke panel baru. Normalisasi juga pasangan yang tidak konsisten saat memuat layout lama. Uji Next, Previous, klik agen dan muat ulang. Pastikan panel tujuan input termasuk dalam daftar panel terlihat dan langganan frame. [Tes zoom sekarang](../../../crates/client/tests/view.rs#L290) hanya memeriksa visibilitas dan langganan.

### 2. Posisi gulir tab lama bisa menyebabkan panic

Pada jendela 600 × 600 dengan empat slot terlihat, buat 12 tab, buka Settings di akhir, lalu panggil `on_workspace_taken(1)` dan `bar_slots()` sebelum snapshot berikutnya. Hasil aktual di [view.rs baris 2177](../../../crates/client/src/view.rs#L2177) adalah `index out of bounds: the len is 0 but the index is 8`.

[on_workspace_taken](../../../crates/client/src/view.rs#L1364) melepas workspace dan mempertahankan posisi gulir. Settings masih menyumbang satu slot, sementara daftar tab terminal kosong. [Pemrosesan pesan](../../../crates/client/src/app.rs#L2294) dibatasi jumlah pesan saat mulai. Jika snapshot berikutnya datang setelah batas itu, [idle](../../../crates/client/src/app.rs#L2414) atau [render](../../../crates/client/src/app.rs#L2648) bisa membaca slot sebelum tata letak dihitung kembali. Panic tertangkap di pengujian komponen. Belum ada pengukuran seberapa sering jendela nyata memproses urutan ini.

**Perbaikan yang disarankan.** Reset `first_tab` dan `last_tab_layout` saat melepas workspace. Pastikan indeks awal tetap valid terhadap jumlah slot saat ini. Uji Settings aktif dan terbuka di latar, dengan pembacaan slot sebelum dan sesudah snapshot. Pertahankan pengguliran manual saat workspace stabil.

### 3. Dua perubahan Settings yang berbeda bisa saling menimpa

Tes mengatur urutan dua pemanggilan [edit::write](../../../crates/config/src/edit.rs#L155) pada file sementara. A membaca versi awal lalu berhenti sejenak. B mengubah Paste Warning dan selesai. A melanjutkan perubahan ukuran font dari versi awal.

| Tahap | font-size | paste-warning |
| --- | ---: | --- |
| Awal | 12 | true |
| B selesai dengan `Ok(())` | 12 | false |
| A selesai dengan `Ok(())` | 16 | true |
| Hasil yang diharapkan jika keduanya sukses | 16 | false |

Penggantian file bersifat atomik, tetapi tahap baca, ubah dan simpan dapat bertumpang tindih. Tes ini bahkan menyelesaikan penulisan B sebelum A membuat file sementara. Nama sementara unik saja belum menyelesaikan kasus ini. [Settings](../../../crates/client/src/app.rs#L982) dan [impor profil](../../../crates/config/src/wt.rs#L689) menggunakan fungsi yang sama.

**Perbaikan yang disarankan.** Serialkan seluruh transaksi antarpenulis Bratan dengan penguncian lintas proses berdasarkan jalur tujuan yang sudah diresolusi. Baca ulang setelah memperoleh kunci. Jika editor luar mengubah file, deteksi konflik sejauh memungkinkan dan tampilkan pesan yang jelas. Pertahankan encoding, komentar, symlink dan penanganan file read-only. Uji dua penulis dengan batas waktu agar tes tidak macet ketika penguncian sudah diterapkan.

### 4. Workspace kembali dengan jumlah kolom milik jendela lain

Dua klien GUI uji memakai server yang sama. Tinggi kedua jendela 600 piksel, lebar A 1.000 dan B 600. Sel berukuran 8 × 16 dengan padding dua piksel. Hasil berikut berasal dari frame penuh setelah penyesuaian tinggi, sehingga frame awal shell 80 × 24 tidak ikut dihitung.

| Pemilik | Pesan Resize | Frame server |
| --- | --- | --- |
| A | 124 × 35 | 124 × 35 |
| B mengambil workspace | 74 × 35 | 74 × 35 |
| A mengambil kembali | Tidak dikirim | 74 × 35 |

[set_workspace](../../../crates/client/src/view.rs#L1392) mempertahankan `sent_size`. [relayout](../../../crates/client/src/view.rs#L1614) menganggap ukuran terakhir kiriman A masih berlaku. [Reattach](../../../crates/server/src/pane.rs#L546) meminta frame penuh pada ukuran server saat ini.

**Perbaikan yang disarankan.** Kosongkan cache ukuran saat menerima kepemilikan workspace, termasuk ketika berpindah secara sukarela. Tetap lakukan deduplikasi selama kepemilikan tidak berubah. Server sudah [mengabaikan ukuran identik](../../../crates/server/src/pane.rs#L484). Tes harus menerima kembali 124 × 35 dan tidak mengirim resize berulang pada snapshot berikutnya yang identik.

### 5. Enter menghapus status gagal tanpa memulai shell

Buat tab dengan nama executable yang tidak ada. `List` melaporkan `(exited = Some(1), shell_pid = 0)`. Kirim `PaneCmd::Restart` yang digunakan [Enter](../../../crates/client/src/view.rs#L2059), lalu minta `List` lagi. Hasil berubah menjadi `(None, 0)`. Enter berikutnya kehilangan syarat untuk mencoba ulang.

Saat [start_pane gagal](../../../crates/server/src/session.rs#L933), model mempunyai metadata tetapi tidak ada handle. [Penanganan Restart](../../../crates/server/src/session.rs#L773) menghapus status keluar meski tidak menemukan handle. Pada jalur dengan handle, kegagalan [restart PTY](../../../crates/server/src/pane.rs#L727) hanya dicatat di log. Jalur kedua disimpulkan dari kode.

**Perbaikan yang disarankan.** Pertahankan status keluar sampai ada konfirmasi proses berhasil berjalan. Jika handle tidak ada, sediakan percobaan ulang dengan opsi peluncuran yang sesuai atau tampilkan kegagalan yang bisa ditindaklanjuti. Uji executable yang hilang, percobaan ulang yang berhasil, dan Enter berulang. Hindari menyimpan seluruh environment ke layout untuk mendukung retry.

### 6. Pemulihan sesi mengabaikan tiga opsi panel

Konfigurasi uji menggunakan `scrollback-limit = 100000000`, `image-storage-limit = 16777216` dan satu aturan `agent-detect`. Pada 80 kolom, opsi berubah sebagai berikut setelah `to_json → from_json → restore_effects`.

| Opsi | Panel baru | Panel dipulihkan |
| --- | ---: | ---: |
| Batas baris riwayat | 104.166 | 10.000 |
| Batas gambar | 16 MiB | 320 MiB |
| Aturan deteksi tambahan | 1 | 0 |

[Panel baru](../../../crates/client/src/view.rs#L122) mengambil nilai konfigurasi. [Pemulihan](../../../crates/server/src/model.rs#L595) memakai konstanta. Server menerapkan batas [riwayat dan gambar](../../../crates/server/src/pane.rs#L294) serta [aturan deteksi](../../../crates/server/src/pane.rs#L356). Ini menunjukkan perbedaan opsi efektif. Batas gambar menunjukkan kapasitas maksimum. Alokasi aktual bergantung pada gambar yang dimuat.

**Perbaikan yang disarankan.** Tentukan apakah pemulihan mengikuti konfigurasi saat server dimulai atau opsi terakhir per panel. Jika ingin mempertahankan opsi tiap panel, simpan hanya tiga bidang yang diperlukan dengan nilai bawaan untuk layout lama. Uji layout lama, nilai eksplisit, dan riwayat aktual di atas 10.000 baris sebelum menyimpulkan retensi data.

### 7. Cancel menghapus tanda agen menunggu jawaban

Kirim sinyal Ask pada panel uji dan tunggu `(Asking, true)`. Kirim `PaneCmd::Paste` berisi dua baris. Server mengirim `PasteNeedsConfirm`. Tombol Cancel tidak mengirim pesan lanjutan, tetapi snapshot sudah berubah menjadi `(Idle, false)`.

[Server](../../../crates/server/src/session.rs#L774) memanggil [typed](../../../crates/agent/src/state.rs#L105) saat menerima permintaan paste. [Pemeriksaan panel](../../../crates/server/src/pane.rs#L469) baru menentukan kemudian apakah perlu konfirmasi.

**Perbaikan yang disarankan.** Akui paste sebagai input ketika benar-benar diteruskan ke PTY. Pertahankan pengakuan untuk paste satu baris yang langsung diterima. Uji Cancel, Esc, konfirmasi, satu baris, serta Paste Warning Off. Menghapus semua `PaneCmd::Paste` dari klasifikasi input akan melewatkan paste satu baris.

## Optimisasi menurut risiko dan bukti

### A. Pindahkan event asli ke penerima terakhir

[Server::pane_event](../../../crates/server/src/session.rs#L1145) memanggil `ev.clone()` untuk setiap penerima, termasuk saat hanya ada satu. Frame memuat vektor baris dan teks. [ImageUpload](../../../crates/proto/src/pane.rs#L73) memuat seluruh byte RGBA. Gunakan pola [push_snapshot](../../../crates/server/src/session.rs#L447) yang sudah ada. Untuk nol penerima, selesai. Untuk N penerima, klon ke N−1 penerima pertama lalu pindahkan event asli ke penerima terakhir. Pertahankan urutan, pemilihan penerima, dan penanganan antrean penuh.

Satu klon gambar 512 × 512 menyalin 1.048.576 byte dengan median 0,471 ms. Untuk 1.920 × 1.080, hasilnya 8.294.400 byte dan 3,651 ms. Masing-masing 31 sampel, memakai `PaneEvent::ImageUpload` sintetis dan data yang sama berulang kali. Pengukuran hanya mencakup pemanggilan clone, di luar serialisasi, pengiriman dan GPU. Jumlah salinan yang dapat dihilangkan pasti untuk jalur ini. Keuntungan waktu aplikasi belum diukur. Uji nol, satu dan beberapa penerima, termasuk urutan upload sebelum frame dan Ready setelah frame.

### B. Hitung indikator dari panel yang membutuhkan perhatian

[App::render](../../../crates/client/src/app.rs#L2624) memanggil [tab_agent, sidebar_rows dan agent_rows](../../../crates/client/src/view.rs#L1143) untuk membentuk himpunan indikator. Jalur ini melakukan pencarian berulang, membuat daftar panel, menyalin teks, dan mengurutkan agen walau hanya perlu mengetahui keanggotaan himpunan.

Prototipe memindai metadata panel satu kali. Untuk tiap agen dengan `attention = true`, cari tab yang memuat panel lalu tambahkan ID agen, tab dan workspace ke himpunan. Peringkat `tab_agent` mendahulukan attention. Pada layout valid, satu agen yang membutuhkan perhatian cukup untuk menyalakan indikator tab. Prototipe menghasilkan himpunan identik pada 8.192 kombinasi dari 13 panel dalam empat workspace, termasuk split vertikal, horizontal dan grid.

| Tab | Agen yang perlu perhatian | Saat ini, µs | Prototipe, µs |
| ---: | ---: | ---: | ---: |
| 8 | 0 | 10,39 | 0,20 |
| 8 | 8 | 33,41 | 24,11 |
| 64 | 0 | 113,91 | 0,89 |
| 64 | 4 | 75,49 | 12,30 |
| 64 | 64 | 280,95 | 198,78 |
| 256 | 0 | 1.077,75 | 3,21 |
| 256 | 16 | 567,23 | 65,57 |
| 256 | 256 | 1.598,12 | 1.145,74 |

Satu workspace, satu panel per tab, tiga pola agen sintetis. Median dari 11 kelompok pengukuran waktu per panggilan menggunakan `Instant` dan `black_box`. Tiap kelompok berisi 500, 100 atau 12 iterasi untuk 8, 64 atau 256 tab. Pada pola tanpa agen, pencarian perhatian workspace saat ini memeriksa seluruh tab. Jika agen pertama sudah membutuhkan perhatian, pencarian itu berhenti lebih awal.

**Batas interpretasi.** Pada delapan tab, selisih absolut sekitar 10 µs. Prototipe masih mencari tab secara linear untuk setiap agen yang perlu perhatian. Hindari mengekstrapolasi hasil ini menjadi persentase percepatan aplikasi. Pertahankan perhitungan urutan sidebar, pemilihan ikon dan animasi yang ada. Uji juga perpindahan tab antar-workspace dan pelepasan agen sebelum mengintegrasikan perubahan.

### C. Ambil dua warna tanpa membangun palet

[App::render](../../../crates/client/src/app.rs#L2582) meminta foreground dan background dari [SpawnCtx::colors](../../../crates/client/src/view.rs#L77) lalu membuang palet 256 entri. Pisahkan resolusi skema dan pasangan warna dari pembuatan palet. Gunakan sumber skema yang sama untuk panel baru dan `SetColors`. Payload RGB yang dihindari berukuran 768 byte per panggilan pada jalur tersebut. Dampak waktu belum diukur. Uji profil tanpa skema, skema yang hilang dan penggantian tema.

### D. Hindari menulis ulang layout ketika hanya status sementara berubah

`note_notification` lalu `tab_seen` menaikkan revisi model dari 1 ke 3 meski JSON identik. Pada server dengan file uji, satu Ask mengubah waktu modifikasi file sementara isinya tetap identik. Pemeriksaan dilakukan setelah jeda 2,2 detik dan permintaan `List` agar server sempat menyelesaikan penyimpanan.

[Penjadwalan simpan](../../../crates/server/src/session.rs#L383) mengikuti revisi semua perubahan. [to_json](../../../crates/server/src/model.rs#L525) memang menghapus agen dan tanda belum dibaca. Akibatnya perubahan sementara bisa memicu serialisasi, penulisan, `sync_all` dan rename pada thread server. Perubahan yang berdekatan dapat tergabung dalam satu simpan.

Risiko implementasi lebih tinggi dibanding A dan C. Pisahkan penanda perubahan persisten dari revisi snapshot. Pertahankan penyimpanan perubahan judul, direktori, struktur tab dan urutan penggunaan workspace, percobaan ulang jika penulisan gagal, dan penyimpanan terakhir saat shutdown. Uji dengan penghitung operasi simpan dan pembacaan ulang layout.

## Verifikasi dan batas cakupan

Semua perintah Cargo dijalankan berurutan, dengan `--locked --offline`, profil dev/test tanpa simbol debug, dua job build, satu thread tes, target standar, serta direktori sementara di `.temp`. Tiga proses Bratan aktif tetap berjalan. Rangkaian integrasi GUI lengkap yang memerlukan penggantian executable aktif tidak dijalankan. Dua tes COM bawaan berstatus diabaikan. Pengukuran di atas memakai build debug dan beban sintetis. Tidak ada pengukuran FPS, latensi keyboard menyeluruh, atau perbandingan dengan angka release di README.

| Perintah setelah `cargo test --locked --offline` | Lulus |
| --- | ---: |
| `--workspace --lib` | 11 |
| `-p bratan-server --test model` | 22 |
| `-p bratan-server --test session` | 51 |
| `-p bratan-server --test pane -- --test-threads=1 exit_is_reported multiline_paste resize reattach scrollback_keeps` | 5 |
| `-p bratan-config --tests` | 126 |
| `-p bratan-agent --tests` | 14 |
| `-p bratan-proto --tests` | 22 |
| **Total tes bawaan** | **251** |

Eksperimen tambahan dihitung terpisah. Tes dua penulis gagal pada syarat bahwa dua perubahan sukses harus dipertahankan. Program diagnostik menangkap panic di kasus 2 agar kasus lain tetap bisa dijalankan. Keberhasilan proses diagnostik berarti pengukuran selesai, termasuk ketika perilaku yang diuji bermasalah.

Bukti lokal yang tidak masuk Git terdapat di `.temp/audit-run.log`, `.temp/audit-interleaved.log` dan `.temp/audit-*.log` untuk tiap rangkaian. Sumber diagnostik disimpan di `.temp/audit_local.rs` dan `.temp/audit_write_local.rs`. Saat pengujian, yang pertama ditempatkan sementara di `crates/client/examples/audit_local.rs` dan dijalankan dengan `cargo run --locked --offline -p bratan-client --example audit_local`. Yang kedua ditempatkan di `crates/config/tests/audit_write_local.rs` dan dijalankan dengan `cargo test --locked --offline -p bratan-config --test audit_write_local -- --test-threads=1 --nocapture`. Keduanya sudah dikeluarkan dari direktori crate setelah pengujian.
