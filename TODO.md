# Bratan — rencana pengembangan

Gunakan **Bratan** untuk nama yang tampil di layar dan `bratan` untuk nama teknis. Kerjakan fase 1–5 secara berurutan. Mulai kajian terminal default Windows pada fase 1 agar kebutuhan integrasinya diketahui sebelum membuat installer.

## Fase 1 — Nama aplikasi dan kompatibilitas

- [x] Ganti identitas Wraith menjadi Bratan pada UI, judul jendela, informasi versi, notifikasi Windows, ikon aplikasi, dokumentasi, dan situs.
- [x] Ubah nama executable utama menjadi `bratan.exe`. Selaraskan nama paket Rust, perintah CLI, variabel lingkungan, pipe IPC, skrip build, CI, dan artefak rilis. Pertahankan `wr.exe` sebagai alias `bratan-cli.exe` untuk skrip dan hook lama.
- [x] Siapkan [migrasi konfigurasi, tema, profil, dan sesi lama](README.md#moving-from-wraith) tanpa menimpa data Bratan yang sudah ada. Pisahkan identitas server lama dan baru.
- [x] Periksa persyaratan Windows untuk mendaftarkan Bratan sebagai terminal default. Catat [versi Windows, mekanisme peluncuran konsol, dan registrasi untuk fase 6–7](docs/windows-default-terminal.md).

**Uji kelulusan** — Jalankan build debug dan release. Pastikan instalasi baru dan migrasi dari Wraith bisa membuka terminal, menjalankan CLI, dan memulihkan sesi tanpa kehilangan data.

## Fase 2 — Ikon profil terminal

- [x] Pilih aset dari `profile-icons/` (40 PNG dan `cmd.ico`). Rapikan nama, pilih varian terbaik untuk ikon duplikat, konversi ICO bila diperlukan, dan optimalkan ukuran sambil mempertahankan transparansi. Simpan aset siap pakai di [`assets/profile-icons/` beserta atribusi](assets/profile-icons/README.md).
- [x] Petakan ikon menurut profil dan perintah peluncuran, termasuk CMD, Windows PowerShell, PowerShell 7, Git Bash, WSL per distro, dan SSH. Dahulukan ikon kustom `profile-icon` dan sediakan ikon pengganti untuk profil yang tidak dikenali.
- [x] Gunakan pemetaan dan [cache tekstur](crates/client/src/profile_icons.rs) yang sama di menu tab baru, daftar profil, dan palet perintah. Gunakan kembali cache ini untuk ikon pada tab di fase 5.

**Uji kelulusan** — Cek profil bawaan, impor, dan kustom pada skala 100%, 150%, dan 200%. Pastikan ikon tidak terdistorsi dan ikon yang hilang atau rusak tidak menghalangi pembukaan terminal.

## Fase 3 — Jarak konten Settings dan tooltip

- [x] Tambah padding kiri antara pembatas navigasi dan konten Settings. Selaraskan label, baris, area sorot, dan area klik di `SettingsView::layout` dan kode gambar, termasuk saat jendela sempit.
- [x] Tambahkan deskripsi wajib untuk setiap pengaturan di `crates/config/src/settings.rs`, termasuk opsi yang dibuat pada fase berikutnya. Tampilkan tooltip saat pointer berhenti di label atau kontrol. Pertahankan informasi peringatan konfigurasi dan asal nilai dari berkas include.
- [x] Perpanjang jeda tooltip dari 500 ms menjadi 800 ms dan tambahkan sakelar global **Behaviour → Tooltips** (`tooltips = true` secara bawaan). Batalkan timer saat target berganti, daftar digulir, atau tooltip dinonaktifkan. Bungkus teks panjang dan jaga popup di dalam jendela.

**Uji kelulusan** — Pastikan semua pengaturan punya deskripsi, timer dan sakelar bekerja setelah muat ulang, serta tooltip baris terakhir tetap terbaca. Indikator kesalahan harus tetap terlihat saat tooltip mati.

## Fase 4 — Dropdown dan tombol navigasi

- [x] Di penanganan `WM_MOUSEWHEEL` dalam `app.rs`, dahulukan popup di bawah pointer. Gulir daftar pilihan tanpa menggeser halaman Settings atau mengubah nilai sebelum dikonfirmasi. Tangani touchpad, batas awal/akhir, hasil pencarian, dan dropdown yang terbuka ke atas.
- [x] Tambahkan scrollbar tipis jika isi melebihi ruang yang tersedia. Tampilkan saat pointer masuk atau daftar digulir, lalu sembunyikan otomatis setelah tidak aktif. Sinkronkan posisinya dengan navigasi keyboard.
- [x] Ganti segitiga teks dengan `chevron-down.svg` dan `chevron-up.svg` dari `assets/icons/`. Selaraskan warna, sudut, garis tepi, jarak, dan sorotan item dengan tema Bratan. Bedakan item yang sedang disorot dari nilai terpilih.
- [x] Animasikan kemunculan dan penutupan popup dari sisi kontrol menggunakan `motion.rs`. Hormati opsi animasi aplikasi. Hentikan interaksi saat popup mulai menutup dan tangani buka-tutup cepat.
- [x] Ganti tanda `‹ ›` dengan tombol `chevron-left.svg` dan `chevron-right.svg` untuk pilihan, stepper, dan slider. Tambahkan sorotan lingkaran saat hover. Gunakan logika langkah yang sama untuk klik dan keyboard, termasuk batas nilai dan baris hanya baca.

**Uji kelulusan** — Pilih item terakhir di kedua arah buka dengan mouse dan keyboard. Cek Enter, Esc, klik di luar, daftar kosong, scrollbar otomatis, dan penutupan tanpa animasi. Sesuaikan uji kapasitas target Settings dengan kontrol baru.

## Fase 5 — Lebar tab, ikon profil, dan notifikasi

- [x] Tambahkan pengaturan lebar tab. Gunakan batas lebar saat ini di `chrome.rs` (200 piksel sebelum penskalaan DPI) sebagai nilai awal. Validasi rentang, pertahankan penyusutan saat ruang terbatas, dan sinkronkan area klik serta tombol tutup.
- [x] Tambahkan sakelar untuk menampilkan ikon terminal sesuai profil pada tab. Gunakan aset fase 2 dan perbarui ikon ketika profil pane aktif berubah. Sisakan ruang untuk judul, tombol tutup, dan indikator status.
- [x] Tampilkan ikon lonceng dari `assets/icons/` pada tab penerima notifikasi terminal. Telusuri BEL, OSC 9/777, dan `ServerMsg::Notify` dari pane ke tab, termasuk tab di latar belakang tanpa agen. Hindari duplikasi dengan indikator agen dan notifikasi sistem.
- [x] Tandai notifikasi yang belum dibaca sampai pengguna melihat tab terkait di jendela aktif. Gabungkan notifikasi berulang dan bersihkan status ketika pane atau tab ditutup.

**Uji kelulusan** — Uji banyak tab sempit, profil berbeda, split pane, dua jendela, dan notifikasi berulang. Pastikan hanya tab tujuan yang ditandai dan ikon notifikasi tetap berfungsi saat ikon profil dimatikan.

## Fase 6 — Bratan sebagai terminal default Windows

**Dijeda.** Pemilihan terminal default, pemasangan MSIX, dan uji paket bertanda tangan ditunda. Fase 7 sudah selesai.

- [x] Sediakan [skrip registrasi COM per pengguna](docs/windows-default-terminal.md#registrasi-com-per-pengguna) yang terpisah dari installer. Jalankan `make-default-term.ps1` tanpa argumen di folder `bratan.exe`. Pratinjau dan simulasi registrasi, konflik, serta penghapusan lulus di Windows PowerShell 5.1. Registrasi ini tidak menambahkan Bratan ke daftar terminal default.

Status implementasi dan prosedur uji ada di [integrasi terminal Windows](docs/windows-default-terminal.md). Uji COM lokal dengan OpenConsole dan `cmd.exe` memverifikasi satu pane, PID, input, ukuran, Ctrl+C, direktori kerja, dan kode keluar. Uji jendela Bratan juga memverifikasi input dan penutupan tanpa membuka shell pengganti. Simulasi installer mencakup kegagalan pencatatan pemilik, upgrade dan penghapusan, serta penolakan uninstall saat Bratan masih dipilih. Pemilihan melalui Windows serta upgrade dan uninstall nyata masih menunggu uji dengan paket bertanda tangan.

- [ ] Implementasikan registrasi dan penerimaan sesi konsol sesuai hasil kajian fase 1. Pisahkan pilihan terminal default Windows dari `default-profile` yang menentukan shell di dalam Bratan.
- [x] Tambahkan status dan tindakan “Jadikan Bratan terminal default” di Settings. Gunakan alur pemilihan yang didukung Windows, buka pengaturan sistem bila perlu, dan baca ulang status saat pengguna kembali. Beri penjelasan jika fitur belum tersedia.
- [ ] Siapkan pembaruan dan penghapusan registrasi bersama installer. Pertahankan pilihan pengguna ketika terminal default sudah diganti ke aplikasi lain.

**Uji kelulusan** — Pilih Bratan dari Windows, lalu jalankan aplikasi konsol dari luar Bratan untuk membuktikan sesi diterima. Uji pembatalan, penggantian ke terminal lain, dan Windows yang tidak mendukung fitur tersebut.

## Fase 7 — Installer Inno Setup 7 dan verifikasi rilis

- [x] Buat `packaging/bratan.iss` dan skrip build installer. Gunakan `C:\Program Files\Inno Setup 7\ISCC.exe` dan ambil versi dari `Cargo.toml`. Hasilkan `dist/Bratan-Setup-<versi>-x64.exe`.
- [x] Gunakan daftar berkas bersama dengan `scripts/dist.ps1` untuk menyertakan GUI, CLI, `OpenConsole.exe`, `conpty.dll`, tema, ikon, lisensi, dan pemberitahuan pihak ketiga. Pertahankan paket ZIP.
- [x] Siapkan instalasi per pengguna, shortcut Start Menu, opsi PATH untuk CLI, registrasi terminal, upgrade, dan uninstall. Pertahankan konfigurasi serta sesi pengguna dan jangan mengubah terminal default tanpa pilihan pengguna.
- [x] Perbarui dokumentasi instalasi dan alur rilis. Jalankan `cargo test --workspace --no-fail-fast -- --test-threads=1`, `cargo clippy --workspace --all-targets -- -D warnings`, dan `git diff --check`. Jalankan uji latensi terpisah dari build.

[Installer dan alur rilis](docs/packaging.md) sudah diuji dengan build debug 0.6.10 dan Inno Setup 7.1.1. Kedua paket berisi 927 berkas aplikasi yang identik. Instalasi bersih, shortcut, CLI, upgrade, penolakan lokasi atau pemilik yang berbeda, uninstall, instalasi ulang tanpa PATH, dan peluncuran ZIP lulus. Uji transisi dari Setup 0.6.9 memakai biner debug 0.6.10 yang sama. Konfigurasi dan sesi tersimpan tetap utuh. Windows Terminal tetap dipilih. Uji paket bertanda tangan masih mengikuti fase 6.

Uji workspace dengan CI nonaktif lulus setelah build inkremental (773 lulus, 0 gagal, 7 diabaikan). Clippy dan pemeriksaan diff juga lulus. Keempat uji latensi lulus dalam satu rangkaian terpisah dengan median UI 521 µs serta p99 input saat banjir keluaran 507,3 µs, pencarian 480,1 µs, dan input jarak jauh 1,8044 ms. Hasil masih bervariasi saat mesin sibuk. Pada pengulangan terpisah, median UI mencapai 8,535 ms dengan beban CPU latar belakang 32%. Ambang batas tetap sama.

**Uji kelulusan** — Kompilasi installer dan uji instalasi bersih, upgrade, peluncuran dari shortcut dan CLI, integrasi terminal default, uninstall, serta instalasi ulang. Pastikan paket ZIP juga dapat dijalankan.
