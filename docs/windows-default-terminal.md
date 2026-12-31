# Bratan sebagai terminal default Windows

## Registrasi COM per pengguna

Installer dan ZIP portabel menyertakan [make-default-term.ps1](../scripts/make-default-term.ps1)
di samping `bratan.exe`. Lokasi bawaan installer adalah
`%LOCALAPPDATA%\Programs\Bratan`. Untuk mendaftarkan server COM Bratan,
buka Windows PowerShell 5.1 di folder itu dan jalankan skrip secara manual.

```powershell
.\make-default-term.ps1
```

Skrip selalu mencari `bratan.exe` di folder skrip, termasuk ketika dipanggil
dari direktori lain. Gunakan `-WhatIf` untuk melihat pratinjau sebelum
mendaftar atau `-Status` untuk memeriksa registrasi COM dan paket
`Bratan.Terminal`. Jika paket tersedia, skrip juga memeriksa pilihan Windows.
Jika muncul `Bratan.Terminal is missing`, ikuti langkah
[pemasangan paket identitas](#membuat-dan-memasang-paket-identitas).

Skrip ini tidak memasang MSIX, mendaftarkan OpenConsole atau proxy global,
maupun mengubah terminal pilihan pengguna. Bratan **tidak akan muncul
di pemilih terminal hanya dengan registrasi COM**.
[Windows Terminal](https://github.com/microsoft/terminal/blob/main/src/propslib/DelegationConfig.cpp)
mencari pasangan ekstensi host konsol dan terminal dari paket yang sama.

Skrip memeriksa nama berkas dan nama produk Bratan, lalu mengisi nilai
bawaan `REG_SZ` pada
`HKCU\Software\Classes\CLSID\{C57C5853-136D-4968-94A8-5A402F38D150}\LocalServer32`.
Perintahnya berupa jalur absolut dalam tanda kutip diikuti
`--terminal-handoff`. [COM menambahkan `-Embedding`](https://learn.microsoft.com/en-us/windows/win32/com/localserver32)
saat peluncuran. Pendaftaran ulang dengan perintah yang sama tidak mengubah
apa pun. Skrip menolak menimpa perintah lain atau menutupi registrasi tingkat
mesin.

Installer tidak mengelola entri ini. Jika Anda mendaftar secara manual,
jalankan perintah berikut di folder instalasi sebelum menghapus Bratan
agar skrip masih tersedia. Perintah ini tetap berfungsi setelah
`bratan.exe` dipindahkan. Jika perintah yang terdaftar berbeda atau ada
nilai atau subkunci tambahan, skrip berhenti.

```powershell
.\make-default-term.ps1 -Unregister
```

Dari direktori proyek, jalankan
`powershell.exe -NoProfile -File .\scripts\test-make-default-term.ps1`
untuk menguji skrip dengan `target\debug\bratan.exe` dan registri simulasi.
Uji ini tidak mengaktifkan server COM atau menulis ke registri Windows.

## Implementasi fase 6

Buka **Settings → Behaviour** untuk melihat status terminal Windows. Jika
terdaftar, pilih **Make Bratan the default terminal**. Setelah konfirmasi,
buka **Settings → Startup → Default terminal application** di Windows Terminal,
pilih Bratan lalu simpan. Ketika jendela Bratan aktif lagi, status dibaca
ulang. Membatalkan pilihan tidak mengubah apa pun. Opsi `default-profile`
tetap hanya memilih shell untuk tab baru Bratan.

Integrasi ini membutuhkan Windows Terminal stabil x64 versi 1.24 atau yang
lebih baru. Paket `Bratan.Terminal` menyatakan dua ekstensi dalam satu
identitas. Ekstensi host merujuk kelas OpenConsole milik Windows Terminal
stabil. Bratan hanya mendaftarkan kelas terminalnya sendiri. Pertahankan
instalasi Windows Terminal selama memakai integrasi ini.

Aktivasi `bratan.exe --terminal-handoff` melayani satu sesi melalui
`ITerminalHandoff3`. Saat build, MIDL membuat proxy yang ditautkan ke
aplikasi dan didaftarkan hanya dalam proses penerima. Penerima memeriksa
SID pengguna dan tingkat integritas pemanggil. Bratan menggunakan
`ConptyPackPseudoConsole` untuk mengambil alih koneksi konsol. Jendela ini
memiliki server dalam proses yang sama tanpa penyimpanan sesi. Tab baru
di jendela tersebut juga hanya bertahan selama proses masih hidup. Jendela
ini tidak mengubah posisi tersimpan jendela utama atau membuka workspace
awal dari konfigurasi. Server privat memakai workspace pertama untuk pane
konsol agar tidak ada workspace kosong yang membuka shell pengganti saat
pane terakhir ditutup. Jika klien konsol keluar sebelum jendela tersambung,
Bratan menyampaikan kode keluar saat jendela pertama tersambung agar
pengaturan penutupan pane tetap berlaku.

## Membuat dan memasang paket identitas

1. Jalankan `scripts\build-terminal-package.ps1` dari Windows PowerShell.
   Jika perlu, beri `-MakeAppx` dengan jalur lengkap ke MakeAppx dari SDK.
   Skrip mengambil versi Cargo dan menghasilkan berkas
   `dist\Bratan.Terminal-<versi>-x64.unsigned.msix`. Biner aplikasi tetap
   di luar paket. Opsi `/nv` mengikuti petunjuk Microsoft untuk paket ini.
2. Ikuti [petunjuk penandatanganan Microsoft](https://learn.microsoft.com/en-us/windows/msix/package/sign-app-package-using-signtool)
   dengan sertifikat tepercaya yang sesuai dengan penerbit `CN=Bratan`.
   Simpan salinan bertanda tangan sebagai `Bratan.Terminal.msix`. Jangan
   mengubah identitas atau CLSID saat memperbarui. Skrip tidak membuat
   sertifikat atau mengubah daftar sertifikat tepercaya.
3. Letakkan `Bratan.Terminal.msix` di sebelah `Bratan-Setup-<versi>-x64.exe`.
   Setup menampilkan opsi pendaftaran hanya jika Windows memercayai tanda
   tangan dan paket sesuai dengan sistem. Centang opsi itu untuk mendaftar
   atau memperbarui paket. Opsi ini tidak dicentang secara otomatis. Setup
   tanpa MSIX tetap bisa memperbarui aplikasi dan mempertahankan pemilik
   registrasi. Memilih terminal default tetap dilakukan di Windows.

   Untuk instalasi melalui skrip ZIP, di direktori yang sudah diekstrak jalankan
   `.\install.ps1 -TerminalPackage .\Bratan.Terminal.msix` dengan Windows
   PowerShell sebagai pengguna yang akan menjalankan Bratan. Saat upgrade,
   berikan paket versi baru dengan parameter yang sama. Sebelum menyalin
   berkas, installer memeriksa kelas OpenConsole pada Windows Terminal x64,
   pasangan ekstensi Bratan, perintah aktivasi COM, lokasi pemilik, dan
   versi paket. Installer mencatat lokasi pemilik sebelum mendaftarkan
   paket pertama kali. Jika pendaftaran gagal, installer menghapus catatan
   baru tersebut. Jika upgrade gagal, catatan pemilik lama tetap ada.
   Installer memeriksa tanda tangan sebelum menyalin berkas. Windows
   memeriksanya kembali saat memasang paket.
   Instalasi biasa tanpa parameter itu tidak mengubah registrasi.
   `bratan.exe --register` hanya membuat shortcut notifikasi seperti sebelumnya.
4. Sebelum menghapus aplikasi pilih terminal lain jika Bratan masih aktif.
   Uninstaller Setup di **Settings → Apps** dan `uninstall.ps1` untuk
   instalasi skrip menolak menghapus terminal yang masih dipilih. Penghapusan
   hanya melepas paket milik lokasi instalasi tersebut. Jalankan
   `uninstall.ps1 -DryRun` untuk memeriksa pilihan dan melihat paket yang
   akan dilepas. Jika lokasi pemilik paket dan lokasi instalasi berbeda,
   penghapusan berhenti. Jika data pemilik gagal dibaca, installer dan
   uninstaller berhenti sebelum mengubah berkas.
   Penghapusan paket juga berhenti jika pilihan pengguna gagal dibaca.
   Jika kunci pilihan belum ada, Windows menentukan terminal secara otomatis.

## Verifikasi

- Dengan paket MSIX terdaftar, sematkan Bratan dari Start Menu ke taskbar.
  Tutup semua jendela Bratan lalu klik ikon yang disematkan. Indikator aktif
  harus muncul pada ikon itu tanpa membuat tombol kedua. Ulangi setelah
  upgrade dengan pin yang sama.
  `cargo test -p bratan-client --test notify -- --test-threads=1`
  memeriksa bahwa sebelum tampil, jendela biasa memakai AppUserModelID
  `Bratan.Terminal` yang sama dengan pintasan installer.
- `cargo test -p bratan-client --lib -- --include-ignored --test-threads=1`
  menjalankan `cmd.exe` di OpenConsole bawaan Bratan sebelum serah terima
  melalui COM dengan CLSID uji. Uji memeriksa balasan status, satu pane dengan
  PID asli, ukuran 113 × 37 yang dibaca dari konsol, Ctrl+C, direktori kerja,
  kode keluar 37, dan penutupan server privat. Uji kedua membuka jendela
  Bratan di desktop dengan konfigurasi sementara. Setelah ukuran konsol
  berubah dan judul dari klien terlihat, uji mengirim Enter ke jendela itu
  dan memeriksa bahwa input diterima. Dengan `close-on-exit = always`,
  jendela harus menutup tanpa membuka shell pengganti atau mengubah posisi
  jendela yang disimpan. Kedua uji memakai perantara I/O dan handle berkas
  pengganti untuk referensi sesi. Pemilih Windows dan aktivasi paket tidak
  terlibat.
- `cargo test -p bratan-server --test session handoff_delivers_early_exit -- --test-threads=1`
  menguji klien yang keluar sebelum jendela tersambung. Server privat harus
  memiliki satu workspace dengan satu tab, mengirim peristiwa keluar tepat
  sekali dan membiarkan pane server utama tetap berjalan.
- `powershell.exe -NoProfile -File scripts/test-terminal-registration.ps1`
  memeriksa manifes dan menyimulasikan kegagalan pencatatan pemilik,
  pemasangan ulang, upgrade yang gagal maupun berhasil saat Bratan dipilih,
  upgrade setelah beralih, penolakan downgrade, pratinjau dan penghapusan
  tanpa menulis registri. Tambahkan
  `-UnsignedPackage .\dist\Bratan.Terminal-<versi>-x64.unsigned.msix`
  untuk memeriksa kelas OpenConsole yang terpasang, membaca manifes hasil
  build, dan memastikan installer menolak paket tanpa tanda tangan.

### Uji serah terima melalui Windows

Setelah memasang paket bertanda tangan dan menyimpan pilihan Bratan di
Windows Terminal, jalankan perintah berikut dari direktori proyek. Sesuaikan
`-Location` dengan direktori instalasi.

```powershell
powershell.exe -NoProfile -File .\scripts\test-terminal-handoff.ps1 -Location "$env:LOCALAPPDATA\Programs\Bratan"
```

Uji ini memeriksa manifes dan kedua nilai pilihan Windows, lalu membuka
`cmd.exe` dengan judul unik selama delapan detik. Uji berhasil jika judul
tersebut muncul di jendela baru milik `bratan.exe --terminal-handoff` dari
direktori yang diminta dan klien keluar dengan kode 0. Skrip tidak mengubah
pilihan terminal, registrasi paket, atau kepercayaan sertifikat.

Pada Windows 10 22H2 build 19045.7850 dengan Windows Terminal x64
1.25.3551.0, katalog Windows mencantumkan kedua ekstensi dari paket
`Bratan.Terminal` 0.6.12.0. Bratan muncul di pemilih dan uji di atas
berhasil saat Bratan sudah berjalan. Pratinjau penghapusan juga menolak
melepas paket selama Bratan dipilih. Siklus upgrade dan penghapusan nyata
dengan dua versi paket masih perlu diuji sesuai langkah di bagian akhir.

## Catatan kajian fase 1

## Dukungan sistem

Menurut [Microsoft Learn](https://learn.microsoft.com/en-us/windows/terminal/install#set-your-default-terminal-application),
pemilih terminal default tersedia di semua versi Windows 11 dan di Windows 10
22H2 mulai [KB5026435, build 19045.3031](https://support.microsoft.com/en-us/topic/may-23-2023-kb5026435-os-build-19045-3031-preview-2751b693-5544-4110-bc0c-feb8dd7336b3).
Bratan tetap bisa dibuka langsung pada versi Windows 10 yang lebih lama dalam
rentang dukungan aplikasi. Sembunyikan atau nonaktifkan tindakan pemilihan
jika fitur sistem atau registrasi paket belum tersedia.

## Cara Windows membuka sesi

1. Aplikasi konsol yang diluncurkan dari luar terminal memerlukan konsol baru.
   Windows memulai `conhost.exe`, yang memeriksa pilihan delegasi pengguna.
   Peluncuran yang mewarisi konsol dapat tetap menggunakan konsol yang ada.
   Lihat [rancangan delegasi Microsoft](https://github.com/microsoft/terminal/blob/main/doc/specs/%23492%20-%20Default%20Terminal/spec.md).
2. Host bawaan mengaktifkan server COM untuk host konsol terpilih. Antarmuka
   [IConsoleHandoff](https://github.com/microsoft/terminal/blob/main/src/host/proxy/IConsoleHandoff.idl)
   meneruskan koneksi klien dan kanal sinyal. Windows Terminal memakai
   `OpenConsole.exe` sebagai host konsol.
3. Host konsol mengaktifkan server COM terminal. Kontrak saat ini adalah
   [ITerminalHandoff3::EstablishPtyHandoff](https://github.com/microsoft/terminal/blob/main/src/host/proxy/ITerminalHandoff.idl).
   Terminal menyediakan pasangan pipe I/O dan menerima handle sinyal,
   referensi sesi, proses host dan klien serta informasi startup. Bratan perlu
   membuat pane untuk koneksi tersebut tanpa menjalankan shell kedua.
   Pertahankan kepemilikan handle, ukuran, input, sinyal, dan status keluar
   klien hingga sesi selesai. Lihat [contoh penerima](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalConnection/CTerminalHandoff.cpp).

## Alternatif dari kajian awal untuk host mandiri

- [Kode enumerasi Microsoft](https://github.com/microsoft/terminal/blob/main/src/propslib/DelegationConfig.cpp)
  memasangkan ekstensi `com.microsoft.windows.console.host` dan
  `com.microsoft.windows.terminal.host` dari paket yang sama. Publikasikan
  keduanya sebagai `windows.appExtension` dengan properti `Clsid`. Sediakan
  identitas, nama dan ikon paket Bratan untuk daftar pilihan.
- Ikuti [manifest Windows Terminal](https://github.com/microsoft/terminal/blob/main/src/cascadia/CascadiaPackage/Package.appxmanifest)
  untuk `windows.comServer`, kelas server EXE dan `windows.comInterface`
  beserta proxy/stub yang diperlukan. Pakai CLSID milik Bratan dan IID sesuai
  kontrak Microsoft. Pastikan host konsol benar-benar mendaftarkan kelas yang
  dideklarasikan. Uji kemampuan aktivasi COM dari versi OpenConsole yang
  dipakai proyek sebelum memilih apakah perlu build host dan proxy tersendiri.
  ZIP saat ini menyertakan `conpty.dll` dan `OpenConsole.exe` untuk membuat
  ConPTY lokal. Untuk delegasi, gunakan paket identitas terpisah.
- Untuk Inno Setup, uji [paket identitas bertanda tangan dengan lokasi eksternal](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps)
  yang merujuk ke direktori instalasi per pengguna. Buktikan kedua ekstensi
  terdeteksi dan COM dapat diaktifkan pada kedua versi Windows. Siapkan MSIX
  penuh jika batasan paket eksternal menghalangi aktivasi. Pertahankan ZIP
  portabel yang dapat digunakan tanpa registrasi.
- Arahkan pengguna ke pemilih Windows atau **Windows Terminal → Settings →
  Startup → Default terminal application**. Baca ulang pilihan setelah pengguna
  kembali. Nilai `DelegationConsole` dan `DelegationTerminal` di
  `HKCU\Console\%%Startup` menunjukkan pasangan CLSID. Bedakan pilihan otomatis
  Windows, host bawaan, Bratan, dan terminal lain. Jangan menulis paksa pilihan
  pengguna dari Settings, installer, atau proses pembaruan.
- Pertahankan identitas dan CLSID saat upgrade. Saat uninstall, lepas hanya
  registrasi milik Bratan. Bila Bratan masih dipilih, tawarkan pemilihan ulang
  dan verifikasi perilaku fallback setelah penghapusan.

## Uji kelulusan berikutnya

Gunakan lingkungan uji yang mengizinkan pemasangan dan dua versi paket
bertanda tangan yang sudah dipercaya. Catat pilihan terminal awal.

1. Pasang versi pertama. Pastikan Bratan muncul di pemilih Windows. Batalkan
   pilihan dan periksa bahwa terminal awal tetap aktif. Pilih Bratan, simpan,
   lalu kembali ke **Settings → Behaviour** dan periksa statusnya.
2. Luncurkan `cmd.exe` melalui Win+R saat Bratan tertutup dan saat sudah
   berjalan. Pastikan ada tepat satu pane baru untuk setiap klien. Uji input,
   perubahan ukuran, Ctrl+C, direktori kerja, dan keluarnya klien. Ulangi
   dengan hak administrator dan periksa pemisahan server.
3. Tutup Bratan, pasang versi kedua di lokasi yang sama, lalu periksa bahwa
   Bratan tetap dipilih dan ulangi uji Win+R. Pastikan `uninstall.ps1 -DryRun`
   dan `uninstall.ps1` menolak penghapusan selama Bratan masih dipilih.
4. Pilih terminal lain, periksa perubahan status, lalu hapus Bratan. Pastikan
   paket hilang dan Win+R membuka terminal pilihan pengguna.
5. Pasang kembali versi pertama. Pilih Bratan lalu beralih ke terminal lain
   **sebelum** upgrade. Pasang versi kedua dan hapus Bratan. Pastikan pilihan
   tetap sama setelah setiap langkah. Pulihkan dan verifikasi pilihan awal.

Uji juga Windows tanpa fitur ini dan instalasi ZIP tanpa paket.
