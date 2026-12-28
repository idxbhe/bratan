# Bratan sebagai terminal default Windows

Kajian Fase 1 untuk implementasi Fase 6 dan installer Fase 7. Saat ini Bratan
meluncurkan shell sendiri melalui ConPTY. Opsi `default-profile` memilih shell
untuk tab baru. Opsi `bratan.exe --register` hanya membuat shortcut Start Menu
dengan AppUserModelID `Bratan.Terminal` untuk notifikasi.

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

## Registrasi untuk Fase 6–7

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
  ConPTY lokal. ZIP itu belum menyediakan registrasi dan penerima delegasi.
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

Uji instalasi baru, upgrade, batal pilih, ganti terminal dan uninstall.
Luncurkan `cmd.exe` melalui Win+R saat Bratan tertutup dan saat sudah berjalan.
Pastikan ada tepat satu pane untuk klien tersebut, lalu uji perubahan ukuran,
Ctrl+C, direktori kerja, dan keluarnya klien. Ulangi dengan hak administrator
dan periksa pemisahan server. Uji juga Windows tanpa fitur ini dan instalasi ZIP
tanpa paket. Pengujian delegasi ini menjadi pekerjaan Fase 6–7.
