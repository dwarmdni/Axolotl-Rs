# Axolotl-RS 0.1.0

Port bertahap dari [Axolotl-PM 5.53.1+dev](https://github.com/axolotl-pm/PocketMine-MP/tree/31a62bd1ae75f2a41dc98f2b18da5fe367bf4f21) ke Rust. Selain port upstream, versi ini menyertakan [prototipe tiga hewan](#prototipe-hewan) yang mengadaptasi PowerNukkitX. Source PHP asli tetap tersedia untuk pembanding. Lisensi LGPL-3.0-or-later mengikuti upstream.

Lihat [peta port dan batas pengujian](PORTING.md) untuk cakupan modul upstream, perintah bawaan, dan transport NetherNet.

**Status percobaan.** Uji Bedrock dari HP ke VPS lewat NetherNet sudah mencapai spawn dan chat di world flat. RakNet diuji secara lokal. Pembacaan world lama, interaksi entity lengkap, sebagian inventory dan sebagian besar gameplay masih perlu di-port. Belum ada pengukuran RAM/CPU yang sebanding dengan server lengkap.

## Coba di Linux

Jalankan dari root repo dengan Rust 1.98 atau lebih baru, pkg-config dan header OpenSSL (libssl-dev pada Debian). Binary Linux memakai libssl dan libcrypto versi 3. Kalau memakai paket Linux, ikuti petunjuk di BACA-DULU.txt untuk lokasi binary dan plugin.

~~~sh
cargo build --release --locked --workspace
./target/release/axolotl-rs --config rust/loopback.properties
~~~

Konfigurasi contoh membatasi koneksi ke 127.0.0.1. Ketik `version`, `list`, `say pesan`, atau `stop` di console. Ctrl+C juga menghentikan proses. Tanpa argumen, server membaca server.properties dari direktori kerja. Default upstream membuka semua antarmuka. Gunakan loopback untuk pengujian karena pembatasan trafik RakLib belum di-port.

Properti yang dibaca meliputi motd, gamemode, force-gamemode, max-players, level-name, level-seed, level-type, bds-dir, bds-source, white-list, pvp, spawn-animals, mob-griefing, hardcore, xbox-auth, enable-query, enable-ipv6, server-ip, server-ipv6, server-port, dan server-portv6. Nama world berasal dari level-name. Rust belum membaca direktori world PHP. Nilai view-distance dibatasi 2–32, default 16. Perintah `whitelist on|off` dan `defaultgamemode` menyimpan properti terkait ke file yang dipakai saat startup, termasuk jika memakai `--config`.

## RakNet

RakNet 11 menggunakan [acacia-raknet 0.1.0](https://crates.io/crates/acacia-raknet/0.1.0) untuk datagram, fragmentasi dan retransmisi. UDP untuk sesi pemain memakai socket yang sama dengan discovery dan Query. Kedua transport memakai satu daftar pemain, world, profil, resource pack dan handler gameplay. Untuk menjalankan RakNet saja, atur `transport.name` ke `raknet` di `pocketmine.yml`. Server tetap membuka world dan direktori pemain.

~~~yaml
transport:
  name: raknet
network:
  max-mtu-size: 1492
~~~

Batas MTU yang didukung adalah 576–1492 byte. Sesi RakNet selalu menggunakan handshake terenkripsi Bedrock, termasuk ketika `xbox-auth=off`. Opsi lama `network.enable-encryption: false` belum didukung. Enkripsi tidak membuktikan kepemilikan nama saat autentikasi Xbox dimatikan. Jangan membuka mode offline ke publik.

Tes UDP lokal memeriksa koneksi RakNet, verifikasi tanda tangan handshake, pertukaran batch terenkripsi, spawn, pengiriman chunk dan kick. Klien uji dan server memakai library RakNet yang sama. Tes Python terpisah memeriksa paket awal, versi, GUID dan MTU. Sesi RakNet dengan klien Bedrock asli, Xbox, jaringan eksternal dan beban tinggi belum diuji.

## NetherNet

Acuan implementasi adalah [NetherNet 0.4.0 dari Axolotl Team](https://github.com/axolotl-pm/NetherNet/tree/6ca84f6c1d3f7207d1ecdb03992c41eb21f028d4) sesuai composer.lock, berlisensi LGPL-3.0-or-later. Rust menjalankan signaling dan sesi WebRTC tanpa proses PHP. OpenSSL menangani identitas P-384, TLS dan format discovery LAN.

Default `transport.name` adalah `nethernet,raknet`. Untuk membatasi transport, buat `pocketmine.yml` di direktori kerja. Pengaturan ini terpisah dari `--config` yang menentukan lokasi server.properties.

~~~yaml
transport:
  name: nethernet,raknet
  nethernet:
    key-file: nethernet.key
    sctp-recovery-profile: fast
    builtin-signaling:
      enabled: true
      port: 0
~~~

- `GET` atau `HEAD /v1/join` memakai TCP sesuai server-port (19132 secara default) ketika port signaling bernilai 0. Coba `curl http://127.0.0.1:19132/v1/join`. Status mengikuti QueryRegenerateEvent, termasuk slot yang diubah plugin.
- `POST /v1/join/{networkId}` menerima SDP dengan Content-Type application/sdp dan ID desimal u64. Server membalas dengan SDP bertanda tangan dan kandidat ICE. Konfigurasi TLS memakai pasangan certificate dan key, dengan passphrase opsional. HTTP dialihkan ke HTTPS dengan status 308 saat TLS aktif.
- Discovery LAN memakai UDP 7551, terpisah dari RakNet dan Query di UDP 19132. LAN menggunakan CONNECTREQUEST, CONNECTRESPONSE dan CANDIDATEADD. Bind loopback juga membatasi discovery LAN ke loopback, berbeda dari default PHP yang memakai semua antarmuka IPv4.
- ICE memakai port UDP dinamis atau `port-range`. Konfigurasi mendukung STUN, TURN, alamat yang diiklankan ke klien HTTP, UDP mux tanpa TURN serta daftar proxy tepercaya. Lihat [contoh upstream](../resources/pocketmine.yml). Pengaturan `transport.nethernet.mtu` (bawaan 1200) juga menentukan sasaran ukuran segmen reliable yang dikirim. Target muatan segmen reliable adalah nilai terkecil antara 768 byte, MTU dikurangi 129 byte, dan batas klien setelah header. Batch besar bisa memerlukan segmen lebih panjang agar jumlahnya tidak melebihi 255. Ukuran pesan tetap mengikuti batas yang dinegosiasikan dengan klien. SCTP hanya menggabungkan beberapa potongan DATA jika ukuran paket termasuk header dan padding maksimal 848 byte sebelum DTLS. Satu potongan yang lebih panjang tetap bisa dikirim sendiri. Profil recovery dikirim ke klien lewat NetworkSettings. Untuk pengiriman server, [patch SCTP lokal](third_party/webrtc-sctp/PATCH.md) menyesuaikan waktu pengiriman ulang DATA dengan RTT. Timer dimulai dari 500 ms sebelum RTT diketahui. Jeda pengiriman ulang bertambah sampai 3 detik atau estimasi timeout jalur jika lebih lama. Nilai ini berlaku per percobaan pengiriman ulang, bukan batas total waktu masuk.
- Jika `ice-udp-mux: true`, NetherNet mengumpulkan kandidat ICE sesuai jenis socket UDP yang dibuka. Misalnya, `server-ip=0.0.0.0` memakai IPv4 saja untuk socket tersebut, termasuk pada VPS yang juga memiliki alamat IPv6. Alamat publik di `advertise-addresses` perlu sesuai dengan jenis socket. Pengaturan ini hanya berlaku untuk mux.
- Simpan `nethernet.key` secara privat dan pertahankan saat memindahkan server. File ini dibuat sekali dengan izin 0600 di Unix. Menggantinya mengubah identitas server. Jangan sertakan private key, kredensial TURN atau konfigurasi berisi passphrase dalam commit.
- Saat `xbox-auth=on`, server mewajibkan assertion klien yang mencakup fingerprint DTLS. Pemeriksaan ini mengikat kunci ke koneksi. Token Xbox diperiksa dengan kunci publik dari layanan OpenID Minecraft melalui HTTPS. Login gagal kalau kunci tidak tersedia, issuer atau audience salah, token kedaluwarsa, atau kunci klien berbeda dari kunci transport. Tes RSA memakai kunci lokal. Login Xbox dengan akun sungguhan belum diuji.
- Login self-signed hanya diizinkan saat `xbox-auth=off`. Mode ini tidak membuktikan kepemilikan nama. Gunakan hanya di lingkungan tepercaya. Saat startup, Rust membaca `white-list.txt`, `ops.txt`, `banned-players.txt` dan `banned-ips.txt` dari direktori kerja. Ban dengan tanggal kedaluwarsa format `Y-m-d H:i:s O` mengikuti waktu server. Ban satu kolom atau bertanggal tidak valid tetap aktif sampai dicabut.

**Diagnosis login.** Jika klien menerima `Login failed`, buka console server. Baris `[login]` mencantumkan transport, tahap (`phase`), ID paket Bedrock (`packet`) dan alasan (`reason`). Contoh kegagalan saat login berikut berasal dari klien uji yang mengirim token mandiri ke server dengan autentikasi Xbox aktif.

~~~text
[login] NetherNet phase=Login packet=0x01 reason=unsupported authentication type
~~~

`Login` mencakup pembacaan paket, autentikasi, skin dan profil. `Packs` dan `Stack` menandai proses resource pack setelah autentikasi. `packet=none` berarti belum ada ID paket yang berhasil dibaca untuk batch itu. Hanya alasan statis yang dicatat agar token, isi paket dan data pribadi tidak ikut dicetak. Saat melaporkan masalah, cukup kirim baris tersebut dan versi klien. Jangan kirim JWT atau `nethernet.key`. Tetap gunakan `xbox-auth=on` di VPS.

**Diagnosis saat tertahan di Locating Server.** Jalankan `AXOLOTL_JOIN_TRACE=1 ./axolotl-rs` untuk satu kali pengujian. Dari terminal kedua, coba `curl -fsS http://127.0.0.1:19132/v1/join >/dev/null` jika memakai HTTP di port bawaan. Periksa apakah console mencetak `HTTP status probe received` dan `HTTP response=200`. Lalu coba masuk dari Minecraft. Setiap permintaan HTTP mendapat nomor lokal sendiri. Ikuti nomor `[join #N]` dari POST untuk melihat perkembangan satu sesi.

- Jika hanya muncul `HTTP status probe received`, server baru melihat permintaan informasi. Periksa versi game, sesi Microsoft/Xbox dan koneksi klien.
- Jika `HTTP join POST received` diikuti `HTTP response=200` tetapi WebRTC tidak terhubung, periksa alamat publik yang diiklankan, port UDP ICE di firewall VPS dan aturan jaringan penyedia cloud.
- `ICE local hosts` menghitung kandidat lokal sebelum penggantian alamat publik. Dengan mux IPv4, harapkan `v4` minimal satu dan `v6=0`. Beberapa antarmuka IPv4 dapat menghasilkan lebih dari satu kandidat.
- Saat `dtls_in=0`, baris `ICE checks` merinci permintaan STUN masuk (`requests_in`), berapa di antaranya meminta pemilihan jalur (`use_candidate_in`), balasan sukses untuk pemeriksaan server (`success_in`) dan percobaan balasan sukses oleh server (`success_out`). Penghitung masuk dicatat sebelum validasi oleh ICE. Paket yang ditolak setelah masuk ke library ICE tidak menambah `dropped` di mux.
- Setelah `NetworkSettings sent`, perhatikan pesan `[login]` dan perubahan fase. Sesudah `phase=Ready`, NetherNet mengirim data dalam empat tahap. Tahap `shapes` membawa struktur jigsaw dan bentuk voxel, `StartGame` membawa pengaturan world, `registries` membawa data item, entity dan biome, lalu `player` membawa data awal pemain.
- Jika muncul `WebRTC channel timeout`, periksa status ICE, DTLS dan SCTP serta baris `channel open` untuk kanal reliable dan unreliable. Pengiriman ulang INIT dan COOKIE-ECHO dimulai setelah 500 ms, lalu jedanya naik sampai 3 detik. Batas pembukaan kedua kanal tetap 20 detik.
- Jika login berhenti sebelum ada paket lengkap, `SCTP receive timeout` menampilkan ukuran data yang sudah dirakit, jumlah segmen NetherNet yang masih ditunggu dan ukuran antrean kirim. Nilai `partial bytes=0` bisa berarti SCTP belum menyerahkan satu pesan lengkap. Angka ini tidak mencakup fragmen SCTP internal.
- Keempat batch masuk ke kanal berurutan dengan target muatan maksimal 768 byte per segmen. SCTP mengatur jumlah data yang sedang dikirim dan retransmisi. Server bisa membaca permintaan radius begitu semua batch masuk antrean, sekalipun sebagian byte masih menunggu konfirmasi. Batas waktu dari awal pengiriman sampai konfirmasi spawn tetap 30 detik.
- Pada `initial state queued`, `elapsed_ms` mengukur waktu memasukkan data ke antrean. `pending_bytes` dapat bernilai besar saat itu. Untuk mengukur respons klien, lihat `since_ready_ms` di baris `chunk radius` dan `spawn confirmed by client`. Keduanya dihitung sejak awal pengiriman data world dan tidak mencakup negosiasi WebRTC, autentikasi atau pack.
- Untuk join lewat HTTP, `join_ms` dihitung sejak server melihat POST. Catatan ini muncul ketika kanal terbuka, NetworkSettings dikirim, fase login berubah dan klien mengonfirmasi spawn. Saat fase berubah, `wait_ms` mengukur waktu menunggu batch terakhir dan `process_ms` mengukur waktu server memproses batch tersebut, termasuk penantian layanan autentikasi bila diperlukan. Untuk fase yang melibatkan beberapa batch, gunakan selisih `join_ms` untuk melihat waktu keseluruhan. Pada `PlayerSpawn sent`, `since_radius_ms` mengukur waktu sejak balasan radius pertama masuk antrean. Pada konfirmasi spawn, `since_spawn_ms` mengukur waktu setelah server mengantrekan PlayerSpawn sampai klien mengonfirmasi. Waktu menu dan permintaan status sebelum POST tidak terukur.
- Jika akun Xbox terverifikasi masuk lagi dengan UUID, XUID dan nama yang sama selama sesi lama masih terdaftar, server memeriksa akses dan meminta sesi lama berhenti. Log sesi lama mencatat `session replaced by authenticated login`. Sesi baru menunggu hingga dua detik agar profil lama selesai ditutup. Login tanpa XUID terverifikasi tidak dapat mengambil alih sesi.
- Jika jumlah byte yang dikirim aplikasi dan jumlah byte tertunda tetap selama setidaknya dua detik, `SCTP stalled` mencatat status ICE dan SCTP serta selisih byte ICE sejak awal pengamatan. `ICE received=0` berarti pembaca ICE belum menghitung byte baru selama interval itu. Pemeriksaan konektivitas STUN diproses terpisah, jadi status ICE bisa tetap `Connected`.
- Pada `ice-udp-mux: true`, `UDP totals` mencatat jumlah datagram untuk sesi tersebut sejak awal, saat kedua kanal terbuka, selama macet dan saat sesi berakhir. Bandingkan baris dengan nomor join yang sama. `stun_in` menghitung paket kontrol yang diarahkan ke sesi. `dtls_in` menghitung datagram yang dikenali sebagai DTLS sebelum diproses dan `dtls_out` menghitung percobaan pengiriman. `max_app_out` mencatat ukuran terbesar dalam byte untuk satu payload UDP keluar yang diawali record data aplikasi DTLS. `ICE sent` menjumlahkan byte selama interval pengamatan. `over_1500` menghitung datagram DTLS masuk di atas 1500 byte. `dropped` menghitung datagram yang dibuang oleh mux karena antrean penuh, tertutup atau ukuran melebihi 8192 byte. Kehilangan di jaringan atau kernel tidak masuk hitungan ini.
- Jika `NetworkSettings sent` diikuti timeout pada `phase=Login packet=none`, server belum menerima batch Login lengkap. Jika hanya `stun_in` yang bertambah, pemeriksaan ICE masih masuk tanpa data DTLS baru pada sesi itu. Jika `dtls_in` terus bertambah, periksa juga `dropped`, `partial bytes` dan `remaining segments`. Simpan log dari `HTTP join POST received` sampai sesi berhenti atau spawn dikonfirmasi.
- Setelah `initial state queued`, server menunggu `RequestChunkRadius`. Jika tahap ini kehabisan waktu dengan `SCTP pending bytes=0`, periksa versi klien dan format paket awal. Jika sudah ada `chunk radius`, cari `PlayerSpawn sent` lalu `spawn confirmed by client` untuk memastikan klien membalas.

Jalankan kembali tanpa variabel tersebut setelah pengujian. Log tahap tidak mencetak alamat, isi SDP, identitas atau token. Trafik pada `status` hanya mencakup sampel terbaru.

**Resource pack.** Simpan `.zip` atau `.mcpack` di direktori `resource_packs/` dan tulis `resource_packs/resource_packs.yml` mengikuti [contoh upstream](../resources/resource_packs.yml). Gunakan `resource_stack` untuk urutan file dan `force_resources` untuk opsi wajib. Rust membaca `manifest.json` dengan header UUID dan versi tiga angka. Manifest harus berupa JSON standar. Arsip dengan konfigurasi atau kunci yang tidak valid menghentikan startup. File `nama.mcpack.key` opsional berisi 32 byte yang akan dikirim kepada klien untuk membaca pack terenkripsi. Jangan pakai kunci server untuk keperluan ini.

Server menghitung SHA-256 saat startup dan membaca potongan saat diminta. Untuk NetherNet, server mengumumkan ukuran potongan hingga 160 KiB dengan memperhitungkan batas jumlah segmen. RakNet memakai 256 KiB. Jangan mengubah file saat server berjalan. Tujuh entri chemistry bawaan merujuk data yang sudah ada di klien. Permintaan beberapa potongan dalam satu batch diproses sesuai urutan. Server menunggu buffer kirim SCTP kosong sebelum membaca dan mengompresi potongan berikutnya. Ini mengikuti receipt NetherNet dan tidak menjamin klien sudah memasang pack. Tes LAN meminta dua potongan sekaligus lalu membandingkan seluruh isi dan hash dengan sumber.

**Spawn percobaan.** Rust memakai preset flat bawaan Axolotl-PM dengan lapisan bedrock, dua dirt dan grass di Y 0–3. Saat persiapan spawn NetherNet, server dapat menggabungkan hingga empat kelompok berisi empat chunk dalam satu tick jika antrean kirim paling banyak 2048 byte. Penggabungan berhenti ketika data mentah mencapai 16 KiB atau ambang spawn tercapai. Untuk gameplay, RakNet dan antrean yang lebih besar, server mengirim hingga empat chunk per tick. Server menghitung ulang area saat pemain berpindah chunk dan menunggu konfirmasi pemain sebelum memasukkannya ke daftar online. Console, Query dan NetherNet membaca jumlah pemain yang sudah terhubung. Sebelum permintaan radius chunk, klien menerima entri daftar pemain miliknya beserta skin. Server menonaktifkan prediksi gerakan lokal sampai klien mengonfirmasi spawn. Server mengirim posisi pemain lain di chunk yang sudah dimuat dan menghapus entity ketika keluar dari jangkauan. Pemeriksaan posisi masih terbatas dan belum mencakup collision. Untuk skin Persona, server memakai skin klasik 64×64 satu warna acak sesuai LegacySkinAdapter upstream. Model Persona asli, animasi dan pergantian skin setelah login belum didukung.

Data BedrockData untuk protokol 2259 disertakan di [protocol/2259](protocol/2259), dengan ID dari [BedrockData](https://github.com/axolotl-pm/BedrockData/tree/f02aa5bd4d07417e04e51f51ab0f21a7b6785263) berlisensi CC0. Untuk membuat ulang data dari checkout Git yang memuat revisi tersebut, jalankan `python3 rust/tools/registries.py /path/to/BedrockData`. Build normal dan runtime hanya memakai hasilnya.

**Administrasi saat server aktif.** Console dan operator dapat memakai perintah berikut. Pakai kutip untuk nama yang mengandung spasi.

- `op "Player One"` dan `deop "Player One"` memperbarui izin dan kemampuan pemain online.
- `whitelist add|remove <nama>`, `whitelist list`, `whitelist on|off` dan `whitelist reload` mengelola akses. Saat dinyalakan atau dimuat ulang, pemain di luar daftar akan terputus kecuali operator.
- `ban <nama> [alasan]`, `ban-ip <IP atau pemain online> [alasan]`, `banlist [players|ips]`, `pardon <nama>` dan `pardon-ip <IP>` mengubah daftar ban. Ban IP berlaku ke semua pemain di IP itu pada tahap login. Alias pencabutan adalah `unban` dan `unban-ip`.
- `defaultgamemode <mode>` mengubah mode bawaan untuk login berikutnya dan info server. Mode pemain online tetap sama. Profil lama tetap berlaku kecuali `force-gamemode=on`.

**Pemain dan chat.** Server mengirim atribut awal dan izin untuk survival, adventure, creative dan spectator. Spectator memakai mode creative dengan lapisan izin terbang dan tanpa collision sesuai TypeConverter upstream. Chat memakai nama dari sesi dan dibatasi dua baris per tick. Pemain biasa bisa menggunakan `/help`, `/?`, `/version`, `/me`, `/tell`, `/kill` dan `/clear` untuk diri sendiri. `/list`, `/plugins` (alias `/pl`), `/say`, `/seed`, `/stop` dan perintah penyimpanan memerlukan operator. Server mengirim saran perintah dan alias ke klien saat masuk dan ketika izin operator berubah. Lihat `/help <perintah>` untuk sintaks atau `/help <halaman>` untuk melihat perintah sesuai izin. Operator bisa memakai `/gamemode <mode> [pemain]`. Dari console gunakan `gamemode <mode> <pemain>`. Nama pemain harus lengkap. Perubahan mode mengatur izin dan visibilitas spectator. Dalam mode offline, nama operator bisa dipakai orang lain. Jangan membuka mode tersebut ke publik.

**Status server.** Perintah `status` di console dan `/status` untuk operator menampilkan uptime, TPS, bandwidth NetherNet, world dan jumlah pemain. Server mengambil selisih penghitung byte koneksi WebRTC setiap detik dan saat sesi berakhir. Rata-rata memakai lima periode 20 tick, termasuk sampel nol saat baru aktif. Angka ini tidak termasuk UDP Query dan signaling HTTP.

**Perintah pemain.** Gunakan `/tell <pemain> <pesan>` atau alias `/w` dan `/msg` untuk mengirim pesan pribadi. Operator bisa memakai `/kick <pemain> [alasan]` dan `/title <pemain> <title|subtitle|actionbar|clear|reset|times>`. Untuk `times`, tambahkan tiga durasi dalam tick. Console mendukung perintah yang sama. Nama yang mengandung spasi dapat ditulis dalam tanda kutip. Seperti upstream, jika memakai awalan nama, server memilih nama terpendek yang cocok. Gunakan nama lengkap agar tepat sasaran.

`/transferserver <alamat> [port]` hanya untuk operator di dalam game dan memindahkan pengirim sendiri. Port bawaan 19132. Tes memeriksa format paket transfer. Belum ada tes perpindahan ke server eksternal dengan klien asli.

**Pick Block.** Arahkan ke blok dalam jangkauan lalu gunakan tombol Pick Block. Di Survival dan Adventure, server memilih tumpukan yang sudah ada di hotbar atau menukarnya dengan item di tangan dari inventory utama. Di Creative, blok katalog yang belum dimiliki masuk ke slot kosong pertama. Jika inventory penuh, blok menggantikan item di tangan. Penyalinan data khusus blok seperti isi peti belum didukung.

**Perintah inventory.** Operator dan console bisa menjalankan `/give <pemain> <item> [jumlah]` dan `/clear <pemain> [item] [maksimum]` dengan nama pemain lengkap. Operator dapat memakai `/clear` tanpa argumen untuk inventory sendiri. Contoh `/give Alex minecraft:dirt 70` mengisi stack yang cocok sebelum mencari slot kosong. Jika ruang tidak cukup, balasan menunjukkan jumlah yang masuk. `/clear Alex dirt 0` hanya menghitung item. Gunakan nama item di katalog item, dengan atau tanpa awalan `minecraft:`. Alias lama dan tag NBT kustom belum tersedia.

**Alat dan enchantment.** Katalog mencakup sword, pickaxe, axe, shovel dan hoe untuk tujuh bahan dari kayu hingga netherite. Alat tidak bisa ditumpuk. Durability berkurang saat dipakai menyerang atau menambang di mode dengan sumber daya terbatas. Alat yang habis akan pecah. Untuk mencoba, jalankan `give Alex diamond_pickaxe`, pilih alat itu di hotbar, lalu jalankan `enchant Alex efficiency 5`. Operator juga bisa memakai `/enchant @s silk_touch`. Untuk membuat enchanted book, pegang satu buku biasa. Server menolak konversi setumpuk buku agar jumlahnya tetap utuh.

Perintah `/enchant <pemain> <nama> [level]` mengenali 24 nama termasuk Looting, memeriksa batas level dan menyimpan tag item di profil. Level awal satu. Sharpness, Knockback, Unbreaking, Efficiency, Silk Touch, Protection, Feather Falling, Fire Aspect, Fire Protection, Thorns, Looting, Mending dan Vanishing sudah punya efek pada mekanik yang didukung. Enchantment lain baru disimpan dan dikirim ke klien. Belum ada enchanting table.

**Armor dan totem.** Ada 29 bagian armor. Pindahkan ke slot yang sesuai atau gunakan item di tangan untuk menukar armor. Pemain di sekitar menerima perubahan perlengkapan. Memakai armor dari tangan memicu suara sesuai bahannya. Turtle helmet menggunakan suara generik. Armor mengurangi damage serangan sebesar 4% per poin pertahanan dan kehilangan durability saat pemain selamat dari serangan. Setiap bagian armor yang pecah karena serangan atau Thorns memicu suara di posisi pemain. Protection dan Feather Falling juga diperhitungkan. Efek khusus seperti pernapasan dengan turtle helmet belum tersedia.

Slot offhand saat ini menerima `totem_of_undying`. Saat terkena damage mematikan, server memakai totem di tangan utama terlebih dahulu, lalu memeriksa offhand. Pemain bertahan dengan 1 HP, Regeneration II dan Fire Resistance II selama 40 detik serta Absorption II selama 5 detik. Void dan `/kill` melewati totem. Armor dan offhand disimpan di profil pemain.

**Diagnostik VPS.** Jalankan `timings on` sebelum mencoba masuk, lalu `timings report` dan `timings off`. Operator dan console juga bisa memakai `timings reset` dan `timings merged`. Laporan lokal di `timings/*.json` mencatat jumlah, total dan maksimum durasi dalam nanodetik per kategori (tick entitas, tick sesi, penerimaan batch, perintah, penyimpanan). Durasi mencakup waktu tunggu dan bisa tumpang tindih. Pengukuran awalnya mati. Belum ada unggahan otomatis atau format laporan PHP.

Hanya console yang bisa memakai `dumpmemory [direktori]`. File `memory.json` memuat RSS proses dalam KiB jika tersedia di Linux, statistik server dan jumlah data world yang diedit. Tanpa argumen, setiap laporan punya direktori baru di `memory_dumps/`. File yang sudah ada tetap utuh. Laporan berisi angka agregat tanpa isi objek pemain. Perintah `gc` untuk operator dan console merapikan alokasi edit blok serta tabel pemain. Angka byte menunjukkan kapasitas entri edit yang dilepas. RSS bisa tetap sama. Edit tetap berada di RAM, dan bagian yang sedang dibaca saat penyimpanan atau pengiriman dilewati.

**Partikel.** Operator dan console dapat memakai `particle <nama> <x y z> <dx dy dz> [jumlah] [data]`. Misalnya `/particle heart ~ ~1 ~ 0.5 0.5 0.5 10` di game atau `particle blockdust 0 5 0 0 0 0 1 255_32_64` di console. Hanya pemain yang sudah menerima chunk tujuan yang melihatnya. Batas per perintah adalah 512 partikel. Data untuk `terrain` dan `itembreak` mengikuti katalog blok Rust.

**Teleport.** Operator bisa memakai `/tp [pemain] <tujuan>` atau `/teleport [pemain] <x> <y> <z> [yaw pitch]`. Tanpa nama pemain atau dengan `@s`, targetnya diri sendiri. Console harus menyebutkan pemain. Contoh `tp "Bob Two" ~5 ~ ~-3` menggeser Bob relatif terhadap posisinya. Server memperbarui chunk sekitar tujuan dan mengabaikan gerak lama sampai posisi dari klien berjarak maksimal satu blok dari tujuan. Koordinat dibatasi hingga ±30 juta pada X/Z dan -64 sampai 320 pada Y.

**Titik spawn.** Operator dan console bisa mengatur titik awal world dengan `/setworldspawn <x> <y> <z>` serta titik pribadi dengan `/spawnpoint <pemain> <x> <y> <z>`. Di game, operator bisa menghilangkan koordinat untuk memakai posisi sendiri. `/spawnpoint` tanpa nama menargetkan diri sendiri. Koordinat relatif dari console mengacu ke titik nol untuk world dan ke spawn world untuk spawn pribadi. Server menyimpan titik world di `level.dat` dan titik pribadi di profil. Pemain baru muncul di tengah kolom blok dengan ruang dua blok. Pencarian menganggap semua blok selain udara sebagai kubus penuh. Pemain yang keluar saat masih hidup kembali ke posisi terakhir.

**Gerakan.** Sprint menambah kecepatan 30% dan mencegah serangan kritis. Di Survival dan Adventure, sprint menambah kelelahan sesuai jarak horizontal. Lompat juga menambah kelelahan, terutama saat sprint. Pemain lain bisa melihat sprint, jongkok dan ayunan kosong. Tahan tombol jongkok sambil memegang blok untuk memasangnya di atas meja crafting. Dengan tangan kosong, meja tetap bisa dibuka.

**Ganti skin.** Pemain bisa mengganti skin saat online. Skin klasik 64×32, 64×64 dan 128×128 dikirim ke pemain lain, termasuk yang baru bergabung. Seperti adapter legacy Axolotl-PM, model Persona memakai pengganti satu warna. Permintaan berulang dengan ID skin lengkap yang sama diabaikan. Server mengirim hingga dua pembaruan skin atau entri pemain baru per tick untuk setiap penerima.

**Terbang dan emote.** Pemain Creative dapat mengaktifkan dan mematikan terbang. Spectator selalu terbang. Saat kembali ke Creative dari Spectator, pemain tetap terbang sampai mematikannya. Jongkok, berenang dan meluncur mengubah tinggi badan dan mata untuk jangkauan serangan, interaksi blok, pengambilan item dan XP. Fisika air dan Elytra belum lengkap. Pemain yang terlihat bisa mengirim emote setiap enam tick.

**PvP dan jatuh.** `pvp=off` menonaktifkan serangan antarpemain. Server memeriksa target, jarak, arah, hotbar dan mode permainan untuk serangan dasar. Strength dan weakness memengaruhi damage. Pemain yang terkena bisa terdorong. Jatuh di world flat memakai jarak turun sampai menyentuh blok dan memperhitungkan jump boost. Teleport mereset jarak jatuh. Serangan memakai damage alat, bonus Sharpness dan dorongan Knockback. Pemain di sekitar mendengar suara serangan dan melihat animasi pukulan kritis serta bonus Sharpness. Belum ada bentuk collision lengkap atau verifikasi seluruh gerakan.

**Api dan Thorns.** Fire Aspect membakar target selama empat detik per level. Fire Protection tertinggi pada armor mempersingkat durasi dan setiap bagian armor dengan enchantment itu mengurangi damage api. Fire Resistance mencegah damage saat terbakar. Sisa waktu api disimpan dalam profil dan status terbakar terlihat oleh pemain sekitar. Blok api, lava dan pemadaman oleh air belum tersedia. Tiap bagian armor dengan Thorns punya peluang membalas sebesar 15% per level. Tiap pemicu memberi 1–4 poin damage dasar dan menghabiskan tiga poin durability tambahan. Jika gagal memicu, biaya tambahannya satu poin. Unbreaking berlaku pada biaya ini.

**HP, efek dan rasa lapar.** Operator dan console bisa memakai `effect Alice speed 30 1 true`, `effect Alice night_vision infinite`, `effect Alice speed 0` atau `effect Alice clear`. Durasi angka dalam detik, penguat 0–255. Argumen terakhir menyembunyikan partikel. Server menyimpan HP, absorption, rasa lapar, saturasi, kelelahan dan efek aktif. Server memproses regenerasi, kelaparan menurut difficulty, damage void, racun, wither, resistance, absorption, instant health, instant damage, hunger dan saturation. Efek yang bergantung pada mekanik lain seperti cairan dan gerak belum lengkap. Setelah respawn, efek dihapus dan pemain mendapat perlindungan 60 tick.

**Makanan.** Tersedia 39 makanan, antara lain `bread`, `cooked_beef`, `golden_apple`, `honey_bottle` dan `mushroom_stew`. Server memeriksa item di tangan, rasa lapar, mode dan jeda dari awal sampai akhir makan. Batas minimum di Rust 25 tick, atau 10 tick untuk dried kelp. Ganti slot untuk membatalkan. Golden apple dan madu dapat dikonsumsi saat kenyang. Madu menghapus racun. Stew mengembalikan mangkuk. Jika tidak ada tempat untuk botol kosong dari tumpukan madu, server membatalkan konsumsi. Creative mempertahankan item. Animasi konsumsi dikirim tiap empat tick dan suara sendawa diputar setelah makanan berhasil dikonsumsi. Susu menghapus efek aktif dan menyisakan ember kosong di survival. Chorus fruit dapat dimakan saat kenyang. Server mencoba hingga 16 tujuan dengan lantai padat dan dua blok kosong, lalu menerapkan jeda 20 tick. Suspicious stew dan pengisian ember dari cairan belum tersedia.

**Potion minum.** Gunakan menu Creative atau coba `/give @s strong_swiftness_potion` sebagai operator. Varian ini memberi Speed II selama 90 detik. `potion` dan `water_potion` sama-sama berisi air. Semua 43 varian dari `PotionType.php` dapat diminum saat kenyang. Survival dan Adventure menyisakan botol kaca, sedangkan Creative mempertahankan potion. Varian disimpan di profil dan bisa dipilih dengan `/clear @s strong_swiftness_potion`. Kedua varian Slow Falling belum memberi efek, mengikuti PHP. Brewing, splash potion dan lingering potion belum tersedia.

**Kematian dan respawn.** Chat dan layar kematian memakai bahasa klien untuk menampilkan penyebab kematian. PvP menyertakan nama penyerang. Jatuh dibedakan berdasarkan damage akhir, dengan ambang dua poin. Efek sihir, Thorns, terbakar dan jatuh ke void memakai kunci terjemahan dari Axolotl-PM. Perintah kill dan kelaparan memakai pesan umum. Pemain dapat memakai `/kill` atau `/suicide` untuk diri sendiri. Operator dan console dapat memakai `/kill <pemain>`. Server mengosongkan inventory, armor, offhand dan kursor lalu menjatuhkan item tanpa Vanishing dalam mode survival dan adventure. Saat batas item di tanah penuh, perintah ditolak tanpa menghapus inventory. Pemain yang mati tidak dapat mengambil item. Respawn mengisi kesehatan dan memindahkan pemain ke titik pribadi atau spawn world yang aman. Pemain yang keluar saat mati kembali ke titik spawn saat masuk lagi.

**Lokasi kematian terakhir.** Saat karakter mati, server mencatat blok di posisi kaki dan nama world. Titik respawn tetap terpisah. Jika penyimpanan profil aktif, tag NBT `DeathLevel`, `DeathPositionX`, `DeathPositionY` dan `DeathPositionZ` menyimpan lokasi terakhir meski pemain keluar di layar kematian. Profil Rust lama tanpa tag ini tetap bisa dibuka. Klien Bedrock menerima lokasi saat mati, respawn dan masuk kembali ke world yang sama. Pemain yang melihat karakter tersebut juga menerima metadata lokasi sesuai Axolotl-PM. Di world lain, klien menerima status tanpa lokasi kematian. Kematian berikutnya mengganti lokasi sebelumnya. Saat ini hanya dimensi Overworld yang didukung.

Dalam mode hardcore, permintaan respawn memutus sesi dan menambahkan nama ke daftar ban permanen. Implementasi awal ini belum mencakup seluruh penyebab damage, aturan keep-inventory dari plugin atau respawn anchor.

**Waktu dan tingkat kesulitan.** Operator dan console bisa memakai `/time query`, `/time set <tick>`, `/time add <tick>`, `/time stop`, dan `/time start`. Pilihan waktu bernama meliputi `day`, `noon`, `sunset`, `night`, `midnight` dan `sunrise`. Server mengirim waktu saat masuk, setelah perubahan dan setiap 200 tick. Jam kembali berjalan setelah restart.

World baru menyimpan `level-seed` dari angka atau teks. Nilai kosong menghasilkan seed acak. `seed` menampilkan nilai dari world aktif. Generator flat tetap menghasilkan lapisan blok yang sama untuk setiap seed.

World baru memakai `difficulty` dari `server.properties` (default 2). Gunakan `/difficulty <peaceful|easy|normal|hard>` atau angka 0 sampai 3. Hardcore selalu memakai hard. Waktu dan difficulty tersimpan di `level.dat` pada setiap penyimpanan world. Perintah tidak menulis ulang `server.properties`. Pengaruh difficulty pada mekanik survival belum lengkap.

**Overworld BDS.** [Panduan generator Bedrock resmi](BDS.md) menjelaskan cara memulai server, membuat world otomatis dan menyimpan edit dengan `level-type=bds`.

**Penyimpanan world flat.** Secara bawaan, server membuat world flat di `worlds/<level-name>/`. Pakai nama folder baru. Versi Rust hanya membuka world yang dibuat oleh versi ini dan menolak direktori milik server lain. Jangan hapus penanda `.axolotl-rs-flat-v1` atau mengedit `level.dat`. Untuk uji coba, jalankan dari direktori terpisah. Penyimpanan mengikuti susunan key LevelDB, palet blok NBT little-endian dan subchunk versi 8 dari upstream. Pengujian meliputi buka ulang di Rust. Pembacaan hasil simpan dengan server PHP asli belum diverifikasi.

Gunakan `save-all` untuk menyimpan profil pemain aktif dan chunk yang berubah, `save-off` untuk menjeda autosave, dan `save-on` untuk menyalakannya lagi. Server melakukan autosave tiap 6.000 tick dan menyimpan saat berhenti normal.

**Pengalaman.** Operator dan console dapat menambah poin dengan `xp 7 Alice` atau mengubah level dengan `xp 2L Alice` dan `xp -1L Alice`. Pemain operator bisa menghilangkan target atau memakai `@s`. Level, progres dan total XP disimpan di profil. Saat mati, level dan progres direset. Pemain survival dan adventure menjatuhkan orb senilai 7 poin per level, maksimal 100 poin. Orb mengikuti pemain hidup di dekatnya, menghilang setelah 6.000 tick dan memiliki jeda pungut dua tick per pemain. Saat orb diambil, Mending memilih satu item tahan lama ber-Mending secara acak dari tangan aktif dan armor yang dipakai. Item yang masih utuh ikut dalam pilihan. Setiap poin memperbaiki hingga dua poin durability. Sisa XP masuk ke pemain. Pemain di sekitar mendengar suara pengambilan XP atau suara naik level saat melewati kelipatan lima. Perintah `xp` tidak memicu Mending atau suara. Orb belum disimpan di world.

**Profil pemain.** Saat keluar, autosave, dan `save-all`, server menyimpan file `players/<nama huruf kecil>.dat` dalam NBT big-endian dengan kompresi gzip. Saat masuk lagi, server memulihkan inventory utama, slot hotbar, posisi dan arah pandang. Jika nama world berubah, pemain kembali ke spawn. Mode permainan mengikuti profil kecuali `force-gamemode=true` di `server.properties`. Pemain baru memakai `gamemode` dari konfigurasi. File pemain PHP dan file rusak ditolak saat login untuk menghindari penimpaan. Dukungan impor profil PHP belum tersedia.

Di `pocketmine.yml`, `player.save-player-data` dan `player.verify-xuid` aktif secara bawaan. Saat penyimpanan aktif, server memeriksa kecocokan XUID dengan profil yang dimuat, termasuk saat beralih dari login Xbox ke offline. Menonaktifkan penyimpanan juga menonaktifkan pembacaan profil. Pemain offline sama-sama memakai XUID kosong, jadi pengecekan ini tidak mengamankan nama dalam mode offline.

**Interaksi blok.** Pemain creative dan survival bisa meletakkan blok dari slot aktif. Di survival, server mengurangi satu item hanya jika perubahan blok berhasil. Creative bisa menghancurkan blok dalam jangkauan. Server memeriksa posisi, isi slot dan tabrakan dengan pemain, lalu mengirim pembaruan ke pemain yang memuat chunk itu. Setelah blok berhasil dipasang atau dihancurkan, server langsung mengirim pembaruan kepada pemain yang melakukan aksi. Pemain lain yang memuat chunk menerima pembaruan saat tick. Untuk blok yang hancur, event 2001 membawa ID blok semula dan posisi tengahnya agar klien memainkan suara dan menampilkan serpihan yang sesuai. Pemasangan yang berhasil memicu suara sesuai ID blok di posisi pemasangan. Pemain lain melihat ayunan tangan saat berinteraksi dengan blok, termasuk saat pemasangan ditolak. Blok yang ditolak tidak memicu suara pemasangan atau efek pecah. Server menyimpan perubahan chunk di LevelDB. Perilaku khusus seperti arah tangga, redstone, tile dan fisika blok belum tersedia. Survival mendukung penambangan dengan tangan kosong untuk lapisan dirt dan grass, serta sebagian blok katalog seperti pasir, planks, log dan batu. Pemain dalam jangkauan chunk melihat retakan, serpihan dari sisi yang dipukul dan mendengar pukulan setiap lima tick selama menggali. Pemain lain juga melihat ayunan tangan. Haste dan Mining Fatigue mengubah laju galian termasuk saat efek berubah di tengah penggalian. Dirt butuh 15 tick dan grass 18 tick saat berdiri di tanah. Keduanya menghasilkan dirt yang bisa diambil setelah 10 tick. Batu yang perlu pickaxe tidak menghasilkan drop saat ditambang dengan tangan. Kalau prediksi blok pecah dari klien tiba hingga empat tick lebih awal, server menunggu sisa durasi sebelum mengubah blok dan menjatuhkan item. Prediksi yang lebih awal ditolak. Saat tombol gali ditahan, progres blok berikutnya baru berjalan setelah blok sebelumnya selesai. Pickaxe bisa menghasilkan cobblestone dari stone. Shovel mempercepat penggalian tanah, axe mempercepat pemotongan kayu. Mengganti alat membatalkan progres. Saat alat di tangan habis karena menggali atau menyerang, pemain di sekitar mendengar suara alat patah. Penalti di bawah air dan aturan drop belum lengkap.

**Inventory.** Saat pemain menekan tombol inventory, server memeriksa ID pemain di `InteractPacket` lalu mengirim `ContainerOpenPacket` untuk inventory pribadi. Jika pemain berpindah antara inventory pribadi dan crafting table, server menunggu konfirmasi penutupan sebelum membuka tampilan berikutnya. Rust mengirim isi awal inventory utama, armor, offhand, hotbar dan katalog creative. Katalog Creative memuat semua 2.256 entri dalam 128 grup protokol 2259 termasuk varian metadata dan NBT bawaan. Registry berisi 2.109 ID. Perintah mengecualikan placeholder `air` dan `unknown`. Gunakan `/give @s bow`, `/give @s ender_pearl 16` atau `/give @s purple_shulker_box`. Lihat [aturan stack PowerNukkitX](POWERNUKKITX.md). Tersedianya item di inventory belum mencakup semua perilaku khusus seperti proyektil, penggunaan spawn egg dan efek enam varian potion tambahan. Hanya state blok yang dipetakan yang bisa dipasang. NBT bawaan Creative dipertahankan dan tidak bisa diedit dengan /enchant. Transaksi `ItemStackRequest` mandiri maupun di dalam `PlayerAuthInput` mendukung ambil, taruh, tukar, pecah dan gabung stack di inventory utama dan kursor. Pembuatan dan penghapusan stack melalui menu creative hanya untuk pemain creative. Transaksi yang gagal dibatalkan. Perubahan item di tangan terlihat oleh pemain lain. Saat disimpan, item di kursor digabung ke inventory jika ada tempat. Jika penuh, item tersisa di kursor dan grid disimpan di slot khusus profil Rust.

**Chest, ender chest dan shulker box.** Coba `/give @s chest 1`, `/give @s ender_chest 1` atau `/give @s red_shulker_box 1`. Pasang di tanah, kosongkan ruang di atasnya, lalu ketuk blok. Saat jongkok sambil memegang blok, pemain dapat memasang blok di sebelahnya. Setiap jendela berisi 27 slot. Jendela ditutup jika pemain menjauh atau tutupnya terhalang. Penonton tidak bisa membuka container.

Chest biasa, trapped chest, varian copper chest dan shulker box berbagi isi per posisi. Ender chest memakai isi pribadi yang sama di setiap lokasi dan mengikuti pengaturan penyimpanan profil pemain. Item di dalamnya tetap ada saat pemain mati. Shulker tidak bisa dimasukkan ke shulker lain. Kosongkan chest dan shulker sebelum menghancurkannya. Double chest, redstone, oksidasi, arah bukaan shulker selain ke atas dan membawa shulker beserta isinya belum tersedia.

Isi bersama memakai record LevelDB khusus Rust `AxolotlContainers1` dalam batch chunk yang sama. Isi ender chest menggunakan `EnderChestInventory` di profil Rust. Cadangkan world dan profil sebelum mencoba atau mengganti versi. Versi lama bisa menolak record baru. Penyimpanan chunk dan profil belum menjadi satu transaksi.

**Crafting 2×2 dan 3×3.** Tersedia 760 resep dari BedrockData. Sebanyak 474 resep dapat dibuat langsung di inventory pribadi. Untuk resep lain, letakkan dan gunakan crafting table. Untuk mencoba, beri pemain `give Alex oak_log 1`. Satu log menghasilkan empat planks. Dua planks yang disusun vertikal menghasilkan empat stick. Empat planks menghasilkan crafting table. Server memvalidasi posisi bahan saat crafting manual, bahan yang dikonsumsi melalui buku resep, dan jumlah hasil berdasarkan resep server. Jika pemeriksaan gagal, transaksi dibatalkan. Saat inventory ditutup, server mengembalikan isi grid dan kursor ke inventory utama selama ada tempat. Saat meja dihancurkan atau pemain menjauh, server menutup grid 3×3. Jika inventory penuh, sisa bahan bisa diambil saat membuka meja lagi. Furnace dan brewing belum tersedia.

**Item di tanah.** Pemain bisa membuang item dari inventory utama dan kursor. Server menghitung arah lemparan, gravitasi, hambatan dan tabrakan terhadap blok penuh. Item yang dilempar pemain bisa diambil setelah 40 tick dan hilang setelah 6.000 tick. Viewer mendapat paket spawn, gerakan, pengambilan dan penghapusan. Server membatasi jumlah item di tanah hingga 512 stack dan menolak transaksi drop saat penuh. Setiap dua tick, item yang bergerak mencari tumpukan terdekat dengan jenis dan tag yang sama. Item hanya bergabung jika semuanya muat dalam batas stack. Tumpukan terbesar mempertahankan posisinya dan memakai sisa waktu hilang serta jeda pungut terpanjang. Item di tanah masih disimpan di RAM. Tabrakan memakai satu titik, jadi posisi item dekat tepi blok bisa berbeda dari PHP.

**Batas port saat ini.** Kanal reliable dan unreliable dibuka lewat webrtc-rs. Kanal reliable memeriksa versi, memproses batch DEFLATE atau tanpa kompresi, Login, ClientCacheStatus, NetworkStackLatency dan negosiasi dan pengiriman resource pack. Setelah itu server mengirim StartGame dan data registri. Tes LAN mencakup sampai konfirmasi spawn dan balasan latency setelah spawn. Paket unreliable tidak diteruskan ke gameplay. Receipt dipakai untuk transfer resource pack dan pengiriman pesan penolakan login. API signaling kustom, pengukuran ping per pemain dan integrasi handler game lengkap belum tersedia. Tes loopback memakai peer WebRTC Rust, belum memakai klien Minecraft fisik, jaringan NAT eksternal atau relay TURN sungguhan.

## Prototipe hewan

Operator bisa menjalankan perintah berikut di chat. Gunakan area datar dan kosong. Console menerima perintah yang sama tanpa `/`, dengan titik spawn world sebagai acuan `~`. Tanpa koordinat, hewan muncul di posisi pemain atau titik spawn dari console.

~~~text
/summon cow ~2 ~ ~3
/summon sheep ~ ~ ~3
/summon pig ~-2 ~ ~3
~~~

| Hewan dewasa | HP | Makanan | Interaksi dan drop dasar |
|---|---:|---|---|
| Cow | 10 | `wheat` | Perah dengan `bucket`. Drop 1–3 beef dan 0–2 leather. |
| Sheep | 8 | `wheat` | Warnai dengan salah satu dari 16 dye. Gunakan `shears` untuk mendapat 1–3 wol sesuai warna. Drop 1–2 mutton dan satu wol jika belum dicukur. |
| Pig | 10 | `carrot`, `potato`, `beetroot` | Pasang `saddle` untuk naik. Gunakan `shears` untuk mengambil pelana saat babi tidak ditunggangi. Drop 1–3 porkchop dan pelana jika terpasang. |

**Mencoba perkembangbiakan.** Panggil dua hewan sejenis di tanah terbuka. Beri masing-masing satu makanan, misalnya dengan `/give @s wheat 3` untuk dua sapi. Hati muncul selama maksimal 30 detik. Pasangan dalam jarak 16 blok saling mendekat. Setelah sekitar 10 detik bersama, jika jaraknya maksimal dua blok dan jalurnya bebas, lahir satu anak dan muncul 1–7 XP. Induk perlu menunggu satu menit sebelum bisa diberi makan lagi.

Anak berukuran setengah, mengikuti hewan dewasa sejenis dan tumbuh dalam 20 menit simulasi aktif pada 20 TPS. Satu makanan memangkas 10% sisa waktu. Anak tidak menjatuhkan daging, wol atau XP dan belum bisa diperah, dicukur atau dipasangi pelana. Warna anak domba mengikuti kombinasi warna induk jika ada, misalnya merah dan biru menghasilkan ungu. Jika tidak ada kombinasi, salah satu warna induk dipilih acak.

**Interaksi.** Pegang makanan dalam jarak delapan blok untuk memancing hewan. Pakai `lead` untuk menuntun dan tangan kosong untuk melepas. Tali putus jika jarak lebih dari sepuluh blok. Domba yang makan rumput menumbuhkan wolnya kembali, dan anak domba mendapat percepatan pertumbuhan. Untuk menunggang babi, pasang pelana lalu interaksi lagi. Pegang `carrot_on_a_stick` untuk mengarahkan babi dan gunakan item di udara untuk memacu. Turun dengan tombol turun atau jongkok.

**Dunia dan penyimpanan.** Di `server.properties`, `spawn-animals=true` mengaktifkan percobaan spawn kawanan di rumput terbuka pada siang hari setiap 20 detik simulasi dengan pemain. Jarak minimal dari pemain aktif non-spectator adalah 24 blok. Target populasi sekitar pemain adalah 12. Spawn alami berhenti saat jumlah hewan mencapai 40. Batas keseluruhan 64 termasuk anak dan hasil perintah. `mob-griefing=false` mempertahankan blok rumput saat domba makan. Kedua properti bernilai true secara bawaan.

Gerakan dan pertumbuhan aktif dalam 64 blok pada sumbu X dan Z dari pemain. Hewan mengikuti autosave, `save-all` dan `stop`. Cadangkan seluruh direktori world, termasuk `worlds/<level-name>/axolotl-animals.json`. File tersebut menyimpan posisi, arah, HP, api, waktu tumbuh, waktu kawin, pelana, warna dan status wol. ID jaringan, penunggang, tali dan rute berjalan hanya berlaku selama sesi. Data rusak atau versi yang tidak dikenali menghentikan pemuatan agar data lama tidak tertimpa.

**Pertarungan.** `pvp=off` tetap mengizinkan serangan terhadap hewan. Hewan dewasa yang baru dipukul pemain bisa menjatuhkan 1–3 XP saat mati. Fire Aspect membakar hewan dan menghasilkan daging matang bila hewan mati saat terbakar. Looting dapat menambah daging dan kulit.

Implementasi ini masih punya [perbedaan dengan PowerNukkitX dan vanilla](POWERNUKKITX.md), termasuk simulasi medan, varian iklim dan interaksi tali.

## Plugin yang dipilih secara eksplisit

Jalankan hanya kode yang dipercaya. Plugin native berjalan di proses server. Setiap PHAR menjalankan satu proses PHP CLI yang persisten dengan hak akses pengguna server. Proses tersebut tidak terisolasi dari sistem berkas. Tanpa PHAR, server tidak membutuhkan PHP.

Contoh plugin Rust di rust/examples/slots memakai axolotl-sdk untuk mengekspor axolotl_query_v1 dengan C ABI. Hook ini menerima dan mengembalikan dua nilai i64 untuk jumlah pemain dan kapasitas tampilan. Plugin contoh mengurangi satu slot yang ditampilkan. Nama library memakai ekstensi platform setempat.

~~~sh
./target/release/axolotl-rs --config rust/loopback.properties \
  --plugin target/release/libslots.so
~~~

### Event pemain dan form dari Rust

[Contoh forms](examples/forms/src/lib.rs) memakai `axolotl_sdk::player_plugin!` untuk mengekspor `axolotl_player_v1`. Jalankan dari hasil build workspace.

~~~sh
./target/release/axolotl-rs --config rust/loopback.properties --plugin target/release/libforms.so
~~~

Sesudah spawn, ketik `!menu` di chat. Plugin membatalkan pesan chat, lalu membuka dialog. Jawaban hanya dikirim ke plugin pembuat form pada sesi tersebut. Contoh ini aktif hanya saat library dimuat.

- [SDK](sdk/src/player.rs) menerima `PlayerEvent` berisi nama, UUID, actor dan event `Join`, `Quit`, `Chat` atau `FormResponse`. Nama dan UUID berasal dari sesi. Server mengabaikan aksi yang dikembalikan saat keluar.
- Listener chat dapat mengubah pesan dengan `SetChat` dan membatalkan siaran dengan `CancelChat`. Listener berikutnya menerima pesan terbaru beserta status pembatalan. Pesan hasil perubahan selalu diperlakukan sebagai chat. Perintah diproses terpisah.
- `Message` mengirim pesan pribadi ke pemain. `SendForm` membawa tag dan objek JSON Bedrock. `CloseForms` meminta klien menutup semua form. Respons bertanda batal atau sibuk menghasilkan `null`. Batas respons 10 KiB dengan maksimal satu lapisan array atau objek. Plugin memvalidasi isi respons sesuai form miliknya.
- Host membatasi sesi hingga 64 form tertunda dan keluaran tiap callback hingga 64 KiB JSON. SDK mengabaikan hasil jika handler panic atau hasilnya terlalu besar. Callback berjalan sinkron dan bisa dipanggil serentak dari beberapa sesi. Hindari operasi lambat dan lindungi data bersama.

### Prioritas dan pembatalan event

`player_plugin!(handle, Priority::High, false)` mendaftarkan satu prioritas untuk listener pemain dalam library. Parameter terakhir mengatur apakah callback menerima event yang sudah dibatalkan. Bentuk pendek memakai `Normal` dan `false`. Urutannya `Lowest`, `Low`, `Normal`, `High`, `Highest`, lalu `Monitor`. Jika prioritas sama, urutan mengikuti argumen `--plugin`. Server mengabaikan perubahan pesan dan status pembatalan dari `Monitor`.

`Event::BlockBreak` dan `Event::BlockPlace` membawa koordinat, ID runtime blok, nama jika tersedia, dan status pembatalan. Gunakan `Action::SetCancelled(true)` untuk membatalkan atau `false` untuk memulihkan aksi yang sudah dibatalkan listener sebelumnya. Pembatalan mencegah perubahan blok, drop, pemakaian item serta keausan alat. Server mengoreksi prediksi klien. Callback blok berjalan saat server mengunci data pemain. Selesaikan segera agar pemain lain tidak ikut menunggu. Pesan dan form dari callback blok dikirim pada tick sesi berikutnya.

[Contoh protect](examples/protect/src/lib.rs) melindungi area X dan Z dari −4 hingga 4. Hanya aktif bila plugin dimuat. Untuk mencobanya di server lokal, jalankan

~~~sh
./target/release/axolotl-rs --config rust/loopback.properties --plugin target/release/libprotect.so
~~~

### Bridge PHAR

Contoh PHAR memakai PHP CLI 8.2+ dengan ekstensi Phar dan yaml. Perintah pertama hanya untuk membuat contoh PHAR dari source jika belum ada. Gunakan QuerySlots.phar bawaan jika tersedia dalam paket.

~~~sh
php -d phar.readonly=0 rust/examples/build-phar.php QuerySlots.phar
./target/release/axolotl-rs --config rust/loopback.properties \
  --plugin target/release/libslots.so --plugin QuerySlots.phar
~~~

Hook Query dipanggil sesuai urutan argumen saat startup dan setiap 20 tick. Dengan kapasitas awal 20, contoh Rust menghasilkan 19 lalu contoh PHAR menambah dua sehingga tampil 21. Perubahan tampilan tidak mengubah konfigurasi atau batas login.

Bridge PHP menerima plugin mandiri dengan plugin.yml, API 5 hingga 5.53.1, dan kelas utama turunan PluginBase. Dukungan mencakup onLoad, onEnable, onDisable, registerEvents untuk Listener dengan metode publik bertipe QueryRegenerateEvent, dan sebagian metode QueryInfo. Lihat rust/php/bridge.php untuk daftar persisnya. setServerName hanya memengaruhi Query, sesuai upstream. Belum ada Player, perintah plugin, dependensi antarplugin, prioritas event, atau scheduler di API PHP. PHAR yang gagal dimuat menghentikan startup dengan pesan error. Jika callback Query gagal, proses plugin dinonaktifkan dan nilai sebelumnya dipertahankan.

## Verifikasi

~~~sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --workspace --locked
cargo test --locked signed_webrtc_exchange -- --ignored
cargo test --locked http_full_login_with_test_issuer_and_persona -- --ignored
cargo test --locked encrypted_raknet_spawn -- --ignored
python3 rust/tools/check_port_map.py
python3 rust/tests/nethernet.py -v
python3 rust/tests/udp.py -v
~~~

Pengujian UDP memerlukan PHP CLI dengan Phar dan yaml, Python 3, serta socket loopback. Skrip menjalankan binary release di port dinamis. Tes membandingkan payload Pong, Query pendek, dan Query panjang untuk empat gamemode dengan serializer PHP asli di src/network melalui rust/tests/reference.php. Harness menyediakan objek Server minimal dan konstanta dari BedrockProtocol b524414 yang dikunci di composer.lock. Ini menguji format paket tanpa menjalankan seluruh server PHP. Versi network 1.26.70 dan protokol 2259 mengikuti commit itu.

Tes lain mencakup token Query salah, IPv6, kedua plugin sekaligus, dan listener PHP yang gagal. Unit test Rust mencakup konfigurasi, paket terpotong, Query nonaktif, dan penjadwalan tugas. Seluruh tes dijalankan secara lokal tanpa klien Minecraft.

Tes NetherNet membuka dua peer WebRTC lokal melalui HTTP dan LAN. Keduanya mengirim permintaan Bedrock dalam dua fragmen. Tes HTTP dengan issuer lokal memakai relay UDP yang membuang datagram server berukuran lebih dari 896 byte mulai dari akhir tahap resource pack. Relay juga membuang datagram data besar kedua belas satu kali. Tes memeriksa pengiriman data berikutnya sebelum retransmisi di batas batch, urutan data yang diterima, permintaan radius 6, penerimaan 113 chunk dan konfirmasi spawn. Tes Python NetherNet untuk Linux membutuhkan OpenSSL CLI dan port loopback UDP 7551 yang kosong. Tes ini memeriksa status GET/HEAD, TLS, redirect, penolakan rute yang tidak valid, persistensi identitas dan integrasi plugin native.

Tes tambahan memakai klien Python independen dengan aiortc pada loopback. Gunakan Python 3.11 atau lebih baru dengan binary release yang sudah dibangun. Jalankan terpisah dari tes lain yang memakai UDP 7551.

~~~sh
python3 -m venv /tmp/axolotl-rtc
/tmp/axolotl-rtc/bin/python -m pip install aiortc==1.14.0
/tmp/axolotl-rtc/bin/python rust/tests/webrtc_interop.py -v
~~~

Klien uji membuat identitas sementara dan mengirim login dalam beberapa segmen. Relay memberi jeda 35 ms per arah dengan variasi waktu pengiriman dan membuang satu datagram besar dari klien. Pada skenario tanpa pack, relay membuang datagram data kedua hingga keempat dari tahap `shapes`. Tes memeriksa urutan batch setelah pemulihan. Tes masuk ulang menggunakan satu identitas lokal dan satu proses server selama enam koneksi berturut-turut, tiga dengan RTT dasar 70 ms dan tiga dengan RTT dasar 220 ms. Pada skenario dengan pack, relay membuang satu datagram besar dari server. Tes memeriksa radius 6, 113 chunk dan konfirmasi spawn. Setelah spawn, klien membuka dan menutup inventory dua kali, menghancurkan grass, memeriksa paket efek dan mencoba menghancurkan kembali blok kosong. Setelah NetworkSettings, relay membuang datagram kiriman server di atas 944 byte dalam skenario tanpa pack dan di atas 896 byte dalam skenario dengan pack. Skenario kedua juga membandingkan isi resource pack dari dua potongan, lalu memeriksa pengiriman 512 partikel setelah spawn. Server sementara hanya mendengarkan di loopback dengan autentikasi lokal. Tes ini tidak memerlukan akun Xbox dan tidak mengubah konfigurasi VPS.

Tes `Interop.test_storage_windows` memasang chest, ender chest dan shulker merah, memasukkan satu diamond ke masing-masing, lalu mengecek isinya setelah dibuka ulang. Tes survival menggali grass dengan tangan lewat PlayerAuthInput dan memeriksa empat pukulan, sisi blok, suara, hasil blok udara, efek pecah dan satu drop. Tes susu memeriksa animasi minum, penghapusan efek Speed dan kembalinya ember kosong. Tes potion memeriksa metadata Strong Swiftness di tangan dan animasi, efek Speed II, suara botol dan botol kaca yang tersisa.

Tiga skenario login tambahan menguji hilangnya balasan pertama NetworkSettings, dua record DTLS dalam satu datagram login di atas 1500 byte, dan permintaan join kedua yang mengiklankan alamat UDP sama tanpa menyelesaikan koneksi. Tes memeriksa konfirmasi spawn pada sesi asli. Skenario `test_repeated_spawn_loss` juga membuang empat gelombang pertama datagram besar di awal spawn sambil meneruskan STUN. Tes mengukur jarak antargelombang dan memeriksa urutan batch, 113 chunk dan konfirmasi klien.

Untuk membandingkan JSON, datagram LAN dan tanda tangan dua arah dengan PHP upstream, gunakan PHP dengan openssl dan ctype. Sesuaikan lokasi source NetherNet 0.4.0 jika tidak memakai vendor Composer.

~~~sh
NETHERNET_PHP_SRC="$PWD/vendor/axolotl-pm/nethernet/src" cargo test --locked php_net_compatibility -- --ignored
~~~
