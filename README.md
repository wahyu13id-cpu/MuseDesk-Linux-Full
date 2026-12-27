# MuseDesk Linux Full

MuseDesk Linux Full adalah aplikasi desktop Linux untuk memakai banyak akun AI dalam satu tempat. Aplikasi ini ringan karena dibuat dengan **Rust + GTK4 + WebKitGTK**, tanpa Electron.

Akun utama di aplikasi ini adalah **Muse**. Halaman Muse tampil penuh, tanpa toolbar, tanpa tab bar, dan tanpa kolom alamat di atas. Kalau mau pakai AI lain seperti Claude, Gemini, atau ChatGPT, tinggal tambah akun baru dan pilih preset-nya.

> Status: sudah bisa dipakai, masih terus dikembangkan. Login ke situs AI asli, isolasi cookie antar akun, dan beberapa penerimaan di desktop asli masih perlu diuji di laptop kamu.

## Cara install paling mudah

Buka terminal, lalu jalankan perintah ini:

```sh
curl -fsSL https://github.com/wahyu13id-cpu/MuseDesk-Linux-Full/raw/main/install.sh | bash
```

Perintah di atas akan:
1. Mengunduh aplikasi MuseDesk untuk Linux x86_64.
2. Memeriksa SHA-256-nya, supaya file yang diunduh benar dan tidak rusak.
3. Memasang ke `~/.local/bin/musedesk`.
4. Membuat pintasan di menu aplikasi Linux kamu.

Kalau library GTK4 / WebKitGTK 6 belum ada di Debian / Ubuntu dan `apt-get` tersedia, installer akan memasangnya otomatis.

Setelah install, jalankan dari menu aplikasi, atau dari terminal:

```sh
musedesk
```

### Install ke folder lain

```sh
curl -fsSL https://github.com/wahyu13id-cpu/MuseDesk-Linux-Full/raw/main/install.sh | MUSEDESK_INSTALL_DIR="$HOME/bin" bash
```

### Hapus aplikasi

```sh
curl -fsSL https://github.com/wahyu13id-cpu/MuseDesk-Linux-Full/raw/main/install.sh | bash -s -- --uninstall
```

Perintah hapus hanya menghapus aplikasi dan pintasannya. Akun, pengaturan, dan profil login kamu tetap tersimpan.

## Fitur utama

- **Banyak akun, masing-masing terpisah.** Setiap akun punya profil WebKit sendiri, jadi login akun satu tidak bocor ke akun lain. Popup login juga memakai sesi akun yang membukanya.
- **Muse sebagai default.** Buka aplikasi, langsung tampil halaman Muse penuh.
- **Tambah AI lain saat tambah akun.** Pilih preset: Muse, ChatGPT, Gemini, Claude, DeepSeek, Kimi, Grok, Manus, Perplexity, Doubao, atau Custom URL. Custom URL harus HTTP/HTTPS dan hanya diisi saat tambah akun.
- **Sidebar bersih.** Sidebar hanya menampilkan daftar akun Muse, tombol + Add account, dan Import / Export. Semua yang lain — Tabs, Appearance, Group filter, Split view, dan Workspace — ada di balik satu tombol **Tools** di bawah daftar akun. Panel Tools tertutup secara default, bisa dibuka-tutup, dan tidak menutupi halaman Muse.
- **Tab per akun.** Setiap akun punya daftar tab sendiri di panel Tools. Tab tersimpan dan dibuka lagi saat aplikasi dijalankan ulang.
- **Split-screen.** Buka dua akun berdampingan dari panel Tools, lebarnya bisa diatur 25–75%, dan akun pane kanan bisa dipilih sendiri.
- **Download.** Pilih folder download, nama file diamankan, ada riwayat download dengan tombol Buka dan Tampilkan di file manager.
- **Broadcast prompt.** Kirim satu prompt ke beberapa akun sekaligus, lalu bandingkan jawabannya side-by-side. Tidak ada yang dikirim otomatis — kamu yang paste dan kirim sendiri di tiap chat.
- **Context card.** Simpan teks / konteks yang sering dipakai, lalu tempel ke akun yang kamu pilih dengan konfirmasi dulu.
- **Tema terang / gelap / sistem.** Mengikuti pengaturan desktop Linux kamu.
- **Proxy per akun.** Setiap akun bisa pakai proxy sendiri, lengkap dengan tombol Test yang berjalan di background.
- **Grup dan hibernasi.** Akun bisa dikelompokkan, di-pin, dan diurutkan. Grup bisa dihibernasi dengan aman — akun yang sedang loading atau download tidak akan ditutup paksa.
- **Backup dan restore.** Ekspor / impor folder backup berisi metadata akun dan profil login WebKit. Folder backup berisi sesi login, jadi simpan di tempat yang aman dan jangan dibagikan.

## Cara pakai singkat

Karena tidak ada header di halaman utama, semua kontrol memakai keyboard, klik kanan, atau sidebar:

| Mau apa | Caranya |
|---|---|
| Tab baru / tutup tab | `Ctrl+T` / `Ctrl+W`, atau daftar Tabs di panel Tools |
| Pindah tab | `Ctrl+Tab` / `Ctrl+Shift+Tab`, atau klik tab di panel Tools |
| Buka / tutup panel Tools | Klik tombol Tools di sidebar, atau tekan `Esc` untuk menutupnya |
| Kembali / maju / muat ulang | `Alt+Left` / `Alt+Right` / `Ctrl+R`, atau klik kanan di halaman |
| Zoom besar / kecil / reset | `Ctrl++` / `Ctrl+-` / `Ctrl+0`, atau klik kanan → Zoom |
| Cari di halaman | `Ctrl+F`, `Esc` untuk menutup |
| Tambah akun AI lain | Sidebar → Add account → pilih preset |
| Split-screen | Panel Tools → Split, pilih akun pane kanan |
| Lihat download | Tools → Downloads… |
| Lihat aktivitas terakhir | Tools → Recent activity… |

Panduan keyboard lengkap ada di `docs/KEYBOARD.md`.

## Syarat sistem

- Linux x86_64, Debian 13 / Ubuntu atau yang setara
- GTK4 dan WebKitGTK 6 (installer akan memasangnya kalau belum ada di Debian / Ubuntu)

## Build dari source

Kalau mau build sendiri, siapkan dulu:

```sh
sudo apt install build-essential rustc cargo pkg-config libgtk-4-dev libwebkitgtk-6.0-dev
```

Butuh Rust 1.85 atau lebih baru. Lalu:

```sh
cargo run
```

Untuk binary yang sudah dioptimasi:

```sh
cargo build --release
```

Hasilnya ada di `target/release/musedesk`.

Perintah untuk memeriksa kode sebelum build:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Di lingkungan pengujian terakhir: 62 unit test lolos, 0 gagal.

## Screenshot

Tampilan tanpa header, light mode:

![MuseDesk tanpa header, light mode](docs/screenshots/phase4-no-header-light.png)

Tampilan dark mode, dropdown grup sudah gelap:

![MuseDesk dark mode](docs/screenshots/phase4-dark-group-dropdown.png)

Dialog tambah akun, Muse sebagai default:

![Tambah akun, preset Muse](docs/screenshots/phase3-add-account.png)

Screenshot lainnya ada di folder `docs/screenshots/`.

## Catatan penting

- Aplikasi ini memakai WebKitGTK sebagai mesin browser sistem. Akun dan login tersimpan di profil WebKit masing-masing akun.
- Backup folder berisi sesi login yang masih aktif. Jangan bagikan folder backup ke orang lain.
- Migrasi dari MuseDesk Electron belum tersedia. Akun dan pengaturan bisa diimpor metadatanya, tapi kamu perlu login ulang, karena cookie Chromium tidak bisa langsung dipakai di WebKitGTK.
- Beberapa fitur masih perlu diuji di desktop asli: login ke situs AI asli, isolasi cookie / localStorage antar akun, klik notifikasi, dan drag separator split dengan mouse.

## Lisensi

MIT. Lihat file `LICENSE` kalau ada di repo ini, atau kode sumber aslinya di `MuseDesk-Linux`.

Dibangun ulang di Rust oleh FullStackDev untuk Cak Wahyu, terinspirasi dari fitur multi-agent account manager, dengan tampilan headerless khusus Muse.
