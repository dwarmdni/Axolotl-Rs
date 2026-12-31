# Cakupan port Axolotl-RS

Acuan adalah [Axolotl-PM 5.53.1+dev](https://github.com/axolotl-pm/PocketMine-MP/tree/31a62bd1ae75f2a41dc98f2b18da5fe367bf4f21). Targetnya perilaku server tersebut. Binary Rust menjalankan server tanpa proses PHP kecuali jika operator memilih plugin PHAR. Fitur dalam tabel masih perlu uji klien Bedrock asli. Jumlah file di bawah membantu menemukan bagian upstream yang perlu diperiksa dan tidak mengukur persentase kesiapan.

[Prototipe Cow, Sheep dan Pig](POWERNUKKITX.md) merupakan tambahan terpisah di `bedrock/mobs.rs` dan `bedrock/mobs/`. Perintah `summon` khusus prototipe ini tidak dihitung dalam daftar command bawaan PHP. Lihat [contoh uji](README.md#prototipe-hewan).

## Peta source

Kolom pertama merujuk ke direktori dalam `src/` upstream. Baris `root` mencakup file langsung di dalamnya. Path modul Rust relatif terhadap `rust/src/`. Jalankan `python3 rust/tools/check_port_map.py` di root repo untuk memeriksa bahwa peta mencakup semua kelompok file PHP, command bawaan dan kelas transport NetherNet.

| Bagian | File PHP | Modul Rust dan perilaku yang tersedia | Pekerjaan tersisa |
|---|---:|---|---|
| root | 11 | `main.rs`, `config.rs` menjalankan loop 20 TPS, startup, shutdown dan sebagian konfigurasi | reload, pengelolaan memori, opsi server lainnya |
| block | 402 | `bedrock/terrain.rs`, `bedrock/mining.rs` menangani blok flat, sebagian katalog, ayunan tangan, suara pemasangan, efek pukulan dan pecah blok, Haste dan Mining Fatigue | state berarah, bentuk collision, update tetangga, tile, cairan, mekanik blok khusus |
| command | 53 | `bedrock/catalog.rs`, `bedrock/chat.rs`, `bedrock/commands.rs` menangani console, chat, bantuan dan saran klien | command map yang dapat diperluas, izin dan perintah di bawah |
| console | 5 | `main.rs` menerima stdin dan menghentikan server | penyuntingan input dan saran perintah |
| crafting | 25 | `bedrock/inventory/crafting.rs` menangani grid 2×2, meja 3×3 dan 760 resep manual atau otomatis | sisa resep, furnace dan brewing |
| crash | 5 | Belum tersedia | pelaporan dan penyimpanan crash dump |
| data | 99 | `bedrock/inventory/storage.rs`, `bedrock/terrain/storage.rs` dan generator registry | konversi data lama, entity, biome, item dan tag lengkap |
| entity | 77 | `bedrock/peers.rs` dan `bedrock/drops.rs` mengirim pemain, item dan orb XP. `bedrock/drops/merge.rs` menggabungkan tumpukan item di tanah. `bedrock/effects.rs` dan `bedrock/vitals.rs` memproses efek, HP dan rasa lapar | collision lengkap, interaksi efek lainnya, projectile, entity lain dan penyimpanan entity |
| event | 152 | `plugins.rs` menyediakan QueryRegenerateEvent terbatas dan listener Rust untuk join, quit serta perubahan dan pembatalan chat. `bedrock/events.rs` menangani BlockBreak dan BlockPlace. Prioritas dan penanganan pembatalan berlaku per listener Rust | registrasi per event, event pemain lain dan world |
| form | 2 | `bedrock/forms.rs` mengirim form, meminta penutupan dan memeriksa ID, ukuran serta kedalaman JSON sebelum callback plugin Rust | validasi isi spesifik oleh plugin, API PHAR |
| inventory | 35 | `bedrock/inventory.rs` menangani transaksi stack, hotbar, Pick Block (`bedrock/inventory/pick.rs`), kursor, inventory utama, buka-tutup inventory pribadi dan crafting table, armor, totem di offhand, chest, ender chest dan shulker 27 slot (`bedrock/inventory/containers.rs`) | double chest, shulker portabel, item offhand lain dan container lainnya |
| item | 154 | `bedrock/inventory/` memuat 2.109 ID dan 2.256 entri Creative, termasuk item blok, buku, alat, armor, totem, durability, suara alat patah, pemakaian dan pecahnya armor serta tag enchantment. `bedrock/food.rs` menangani 39 makanan, susu dan 43 varian potion minum (`bedrock/inventory/potion.rs`) | splash dan lingering potion, makanan lainnya, efek enchantment lengkap, NBT khusus |
| lang | 3 | Klien menerjemahkan pesan kematian dari kunci upstream | kamus di server, terjemahan lain dan pemilihan bahasa |
| network | 110 | `nethernet/`, `raknet.rs`, `network.rs`, `bedrock/` menangani NetherNet, RakNet 11, login terenkripsi dan Query | uji lintas klien, UPnP, packet handler lengkap |
| permission | 14 | `bedrock/access.rs` memuat dan memperbarui ops, whitelist serta ban nama dan IP | attachment, inheritance, wildcard, izin per plugin |
| player | 16 | `bedrock/player.rs`, `bedrock/profiles.rs`, `bedrock/interaction.rs` dan `bedrock/death.rs` menangani login, mode, profil, sprint, jongkok, kelelahan gerak dan lompat, ayunan kosong, terbang Creative, pose berenang dan meluncur, ukuran tubuh dan jangkauan sesuai pose (`bedrock/movement.rs`), emote (`bedrock/emote.rs`), pembaruan skin (`bedrock/skin.rs`), interaksi dasar, PvP, Fire Aspect, Fire Protection, Thorns, jatuh, penyimpanan dan sinkronisasi lokasi kematian terakhir, terjemahan pesan sesuai penyebab (`bedrock/death.rs`), XP, Mending dan respawn | damage lingkungan, makanan, validasi gerak penuh |
| plugin | 22 | `plugins.rs`, SDK C ABI dan bridge PHAR untuk plugin terpilih | dependensi, API Rust tambahan dan adapter PHAR yang dipilih sesuai kebutuhan |
| promise | 3 | Tokio dan future Rust untuk operasi async | integrasi dengan lifecycle plugin |
| resourcepacks | 9 | `bedrock/packs.rs` membaca arsip lokal dan menyajikan chunk dengan receipt | provider lain dan perubahan stack oleh plugin |
| scheduler | 15 | `scheduler.rs` menjadwalkan, mengulang dan membatalkan task | API penjadwalan plugin, pengelolaan tugas per plugin |
| stats | 1 | Belum tersedia | statistik penggunaan upstream |
| thread | 13 | Tokio, worker UDP dan thread stdin | penyetaraan lifecycle worker dan pengukuran beban |
| timings | 3 | `bedrock/diagnostics.rs` mengukur waktu proses per kategori dan menyimpan laporan JSON | handler plugin, unggahan dan format laporan PHP |
| updater | 3 | Belum tersedia | pemeriksaan versi upstream |
| utils | 33 | utilitas Rust tersebar di modul pemakai | audit perilaku parser, filesystem dan utilitas yang diperlukan |
| wizard | 1 | Belum tersedia | panduan instalasi awal |
| world | 278 | `bedrock/world.rs`, `bedrock/environment.rs`, `bedrock/terrain/` serta `bedrock/particles.rs` menyediakan waktu, difficulty, partikel, world flat, [Overworld BDS](BDS.md), streaming chunk dan penyimpanan LevelDB | generator upstream lainnya, lighting, provider lama, multiworld, simpan dan bongkar entity |
| generated | 15 | `../tools/registries.py` dan data protocol 2259 | mekanik khusus item, registry blok, efek, enchantment, biome, bahasa dan konfigurasi |

## Perintah bawaan

Nama berikut mengacu pada file di `src/command/defaults` dengan akhiran `Command.php`. Kelas dasar abstrak `VanillaCommand` tidak dihitung sebagai perintah. Dukungan parsial mencakup perintah yang masih terbatas pada console, operator, katalog item atau parameter tertentu. Lihat [cara pakai](README.md).

| Dukungan | Kelas perintah |
|---|---|
| Parsial | Ban, BanIp, BanList, Clear, DefaultGamemode, Deop, Difficulty, DumpMemory, Effect, Enchant, Gamemode, GarbageCollector, Give, Help, Kick, Kill, List, Me, Op, Pardon, PardonIp, Particle, Plugins, Save, SaveOff, SaveOn, Say, Seed, SetWorldSpawn, Spawnpoint, Status, Stop, Tell, Teleport, Time, Timings, Title, TransferServer, Version, Whitelist, Xp |

## NetherNet

Nama kelas di bawah memakai awalan `NetherNet` dalam `src/network/mcpe/nethernet`. Library transport merujuk versi 0.4.0 di composer.lock.

| Kelas | Implementasi dan batas |
|---|---|
| BuiltinSignalingFactory, SignalingContext | `nethernet/http.rs`, `lan.rs`, `info.rs` menangani HTTP(S), discovery LAN dan metadata sesi |
| IceConfiguration, IceServer, IdentityKey | `nethernet/config.rs`, `identity.rs`, `sdp.rs` memproses ICE dan tanda tangan identitas. Relay TURN dan jaringan NAT eksternal belum diuji |
| Channel, Negotiation, PacketSender, SessionListener | `nethernet/channel.rs`, `peer.rs` menangani data channel, segmentasi, receipt untuk pack dan penghitung byte. Belum ada API callback unreliable dan ping per pemain |
| Interface, ServerConfigurator, Thread, Transport | `nethernet/mod.rs` dan `main.rs` menjalankan service Tokio dan menghubungkan sesi ke game |
| Ipc, IpcSignaling, SignalingFactory | Kanal internal Rust dan future menggantikan komunikasi thread PHP untuk signaling bawaan. Integrasi signaling kustom belum tersedia |

## Bukti dan celah pengujian

- `rust/src/nethernet/tests.rs` menguji WebRTC loopback, transfer pack, penolakan versi lama, login dan spawn. Tes HTTP dengan issuer lokal memeriksa token RS256, tanda tangan klien ES384, pencocokan identitas WebRTC dan konversi skin Persona sampai spawn. Tes gameplay tambahan memakai sesi Bedrock di memori, termasuk dua pemain dan pemulihan profil.
- `rust/src/raknet/tests.rs` menguji login dan spawn lewat sesi UDP terenkripsi dengan klien Rust, serta receipt saat retransmisi.
- `rust/tests/nethernet.py` dan `rust/tests/udp.py` menjalankan binary release, membandingkan sebagian serializer dengan PHP dan memuat plugin contoh.
- Klien aiortc di `rust/tests/webrtc_interop.py` juga memeriksa menu plugin Rust, jawaban, duplikat dan pembatalan form, proteksi blok, lokasi kematian akibat efek saat mati, respawn dan login ulang, buka-tutup inventory, perubahan blok, event suara dan serpihan, serta tag Sharpness V pada pedang, membaca ID resep dan stack dari paket server, lalu menukar satu oak log menjadi empat planks melalui transaksi buku resep.
- Pemeriksaan peta hanya memvalidasi inventaris source. Uji perilaku tetap diperlukan per fitur. Uji Bedrock pada HP yang terhubung ke VPS menggunakan NetherNet (`f7be059d9`) sudah mencapai spawn, chat dan penghancuran blok. Log putus setelah chat sesuai dengan pemain keluar. Pengujian lokal memeriksa paket inventory dan efek blok. Tampilan, suara dan respons aksi pada HP setelah perubahan ini masih perlu diverifikasi. Pembukaan world PHP serta perbandingan resource di beban pemain yang setara belum diuji.

## Waktu masuk NetherNet

- [gophertunnel](https://github.com/Sandertv/gophertunnel/blob/dd47b582c155fb454ce8a747242a71c88b8502a7/minecraft/conn.go#L1172-L1194) menyiapkan penerimaan permintaan radius dan konfirmasi pemain sebelum menulis data awal secara berurutan. [go-nethernet](https://github.com/df-mc/go-nethernet/blob/140327f78d50/conn.go#L190-L236) membagi pesan sesuai ukuran yang dinegosiasikan dan mengirim fragmen berurutan dengan satu byte penghitung.
- [Axolotl-PM](https://github.com/axolotl-pm/PocketMine-MP/blob/31a62bd1ae75f2a41dc98f2b18da5fe367bf4f21/src/network/mcpe/handler/PreSpawnPacketHandler.php#L66-L174) memakai pengiriman biasa selama persiapan spawn. [NetherNet PHP](https://github.com/axolotl-pm/NetherNet/blob/6ca84f6c1d3f7207d1ecdb03992c41eb21f028d4/src/session/Session.php#L101-L159) hanya melacak konfirmasi ketika diminta. Rust sekarang mengantrekan empat batch berurutan tanpa menunggu antrean SCTP kosong di tiap batas batch. Target muatan 768 byte tetap khusus implementasi Rust untuk jalur UDP terbatas yang diuji.
- [NetworkSession PHP](https://github.com/axolotl-pm/PocketMine-MP/blob/31a62bd1ae75f2a41dc98f2b18da5fe367bf4f21/src/network/mcpe/NetworkSession.php#L977-L1015) menangani login ganda sebelum memuat profil. Rust membatasi penggantian sesi pada login terverifikasi dengan XUID, UUID dan nama yang cocok. Tes dengan issuer lokal mencakup sesi lama yang macet saat server hanya punya satu slot.

Median dari awal POST sampai klien uji menerima balasan setelah inisialisasi pemain, tiga percobaan per RTT per binary release, menggunakan skenario masuk ulang di `rust/tests/webrtc_interop.py`.

| RTT dasar | `36e7d6b06` | Pengiriman berurutan tanpa jeda 25 ms |
| --- | ---: | ---: |
| 70 ms | 4,86 dtk | 3,15 dtk |
| 220 ms | 11,27 dtk | 7,75 dtk |

Kedua build berhasil 6/6 kali. Relay lokal menambahkan variasi latensi dan sengaja membuang satu datagram login serta tiga datagram data awal. Tes memakai autentikasi lokal tanpa resource pack, dengan radius 6. Sampel ini mengukur waktu di kondisi tersebut. Frekuensi kegagalan di HP dan VPS belum terukur.

## Pemisahan sesi di port UDP bersama

Pada `ice-udp-mux: true`, [mux Rust](src/nethernet/mux.rs) mengarahkan permintaan STUN berdasarkan ICE username fragment lokal dan balasannya berdasarkan alamat serta ID transaksi. Pemeriksaan kandidat dari koneksi baru tidak mengubah tujuan DTLS sesi aktif. Agen ICE webrtc-rs tetap memverifikasi permintaan. Mux mempelajari alamat saat agen mengirim balasan sukses atau mengirim DTLS pada pasangan ICE terpilih. Setelah alamat dipakai ulang, respons sesi lama tidak boleh merebutnya kembali. Mux membatasi setiap sesi pada 128 transaksi terbaru dan antrean 512 datagram.

Buffer penerimaan WebRTC sekarang sebesar 8192 byte mengikuti batas baca ICE dan DTLS di library. Target muatan segmen keluar tetap 768 byte. Pengujian lokal dengan klien aiortc memeriksa pemulihan setelah kehilangan NetworkSettings, penggunaan ulang alamat oleh tawaran koneksi yang belum selesai, dan penerimaan beberapa record DTLS dalam satu datagram. Log dari HP yang terhenti sesudah NetworkSettings belum menunjukkan apakah terjadi benturan alamat atau datagram besar.

## Pengiriman ulang DATA dan pengiriman chunk pertama

Pada `67377470e`, simulasi empat gelombang data awal yang hilang menunjukkan percobaan kirim pada waktu 0, 1, 3 dan 7 detik. Klien menerima data world lengkap setelah sekitar 15 detik. [Patch SCTP](third_party/webrtc-sctp/PATCH.md) membatasi kenaikan jeda saat pengiriman ulang DATA dan meminta SACK segera ketika jendela pengiriman kecil. Estimasi RTT tetap digunakan. Batas waktu spawn tetap 30 detik.

Untuk radius 6, ambang PlayerSpawn tetap 52 chunk dan total area tetap 113 chunk. Dalam uji world datar dengan antrean ringan, 52 chunk pertama siap dalam empat tick, sebelumnya 13 tick. Uji unit membandingkan urutan dan isi setiap paket untuk radius 2, 3, 4, 6 dan 12.

Perbandingan lokal dua binary release dengan aiortc, satu proses server per build, identitas lokal yang sama selama sembilan koneksi, tanpa resource pack. Angka di bawah dihitung dari awal POST sampai klien menerima balasan setelah mengirim konfirmasi spawn. Tabel menampilkan median bila ada lebih dari satu percobaan.

| RTT dasar | Kondisi relay | Percobaan per build | `67377470e` | Setelah patch |
| --- | --- | ---: | ---: | ---: |
| 70 ms | Empat gelombang data awal hilang | 1 | 16,86 dtk | 7,92 dtk |
| 70 ms | Tanpa kehilangan tambahan | 2 | 2,46 dtk | 2,03 dtk |
| 70 ms | Satu datagram login dan tiga datagram awal hilang | 2 | 3,12 dtk | 2,76 dtk |
| 220 ms | Tanpa kehilangan tambahan | 1 | 6,33 dtk | 5,80 dtk |
| 220 ms | Satu datagram login dan tiga datagram awal hilang | 3 | 7,60 dtk | 7,55 dtk |

Kedua build berhasil 9/9 kali. Sampel kecil dan variasi waktu dapat menjelaskan selisih kecil, terutama pada RTT 220 ms. Tes dengan empat gelombang hilang memodelkan jeda yang panjang saat STUN tetap berjalan. Log HP belum mengidentifikasi jenis kehilangan paket yang sebenarnya. Skrip `rust/tests/webrtc_interop.py` memeriksa perilaku pemulihan dan urutan spawn. Pengukuran waktu lokal ini tidak mencakup autentikasi Xbox atau koneksi HP ke VPS.

## Pembukaan kanal SCTP dan ukuran paket

Status WebRTC `Connected` masih bisa diikuti `WebRTC channel timeout` ketika kanal data belum siap. Untuk menguji salah satu penyebabnya, `Interop.test_lost_sctp_init` membuat klien aiortc menunggu INIT dari server dan membuang tiga datagram pertama berisi data aplikasi DTLS dari server. Relay menambahkan 35 ms per arah. Pengujian ini memakai akun lokal tanpa Xbox.

| Pengamatan pada satu percobaan per build | `c8a190f38` | Dengan perubahan T1 |
| --- | --- | --- |
| Pengiriman INIT sejak percobaan pertama | 0, 3001, 9003 ms | 0, 513, 1500, 3516 ms |
| Kedua kanal siap sejak POST | Timeout 20 detik | 3967 ms |
| Konfirmasi spawn sejak POST | Tidak tercapai | 6365 ms |

Pada build lama percobaan keempat dijadwalkan setelah 21 detik. Perubahan jadwal T1-INIT dan T1-COOKIE mempertahankan batas pembukaan kanal 20 detik. Jika kedua sisi mengirim INIT bersamaan, server kini juga membaca ukuran jendela penerimaan dari INIT klien saat INIT ACK belum diterima.

Untuk pengiriman DATA, batas penggabungan potongan dihitung dengan header dan padding SCTP, termasuk saat transmisi ulang. Ini memungkinkan penghapusan jeda buatan satu milidetik di antara pengiriman segmen pendek. Relay uji memeriksa ukuran datagram keluar hingga seluruh 113 chunk diterima. `max_app_out` di log server membantu membandingkannya dengan kondisi VPS. Hasil simulasi belum memastikan penyebab timeout atau kecepatan masuk pada perangkat pemain.

Pada `Interop.test_short_data_bundles`, klien mengiklankan batas pesan 540 byte dan relay membuang datagram server di atas 896 byte setelah NetworkSettings. Dalam satu perbandingan lokal, relay mendeteksi datagram 1161 byte dari `c8a190f38` dan klien belum meminta radius saat pengamatan dihentikan setelah 12 detik. Dengan batas penggabungan baru, klien mengonfirmasi spawn pada 2537 ms sejak POST. Angka 540 byte dipilih untuk menguji penggabungan dua pesan, tanpa mengasumsikan ukuran yang diiklankan HP.

## Kandidat ICE saat memakai satu socket UDP

Pada webrtc-ice 0.14.0, `gather_candidates_local_udp_mux` mengambil satu koneksi per ufrag dan memakainya untuk setiap kandidat lokal. `start_candidate` menjalankan satu pembaca untuk tiap kandidat. Jika pembaca IPv6 mengambil datagram IPv4, pencarian kandidat jarak jauh memakai keluarga alamat yang keliru. Ini bisa mengganggu pemilihan jalur ICE atau menyebabkan `validate_non_stun_traffic` membuang data sebelum sampai ke DTLS. Penggantian kandidat di SDP untuk alamat publik terjadi sesudah pembaca dibuat.

`Mux::configure_ice` memilih Udp4 atau Udp6 berdasarkan alamat socket sebelum pengumpulan kandidat dimulai. Tes `mux_gathers_only_the_bound_socket_family` mengizinkan kedua keluarga loopback dan memeriksa SDP lokal sebelum penggantian alamat. Tes `test_retry_while_first_offer_is_pending` memakai kembali socket klien selama tawaran sebelumnya belum selesai.

Uji lokal memakai dua build debug, masing-masing dengan filter khusus tes yang mengizinkan kedua alamat loopback pada socket IPv4. Klien aiortc lewat relay dengan penundaan 35 ms per arah, tanpa pembuangan paket buatan dan tanpa autentikasi Xbox. Hanya IPv4 yang diiklankan ke klien pada kedua build.

| Kandidat lokal yang terkumpul | Hasil tiga percobaan |
| --- | --- |
| IPv4 dan IPv6 pada satu socket IPv4, berdasarkan `ff6e9b059` | Tiga timeout 20 detik. Dua saat SCTP masih Connecting, satu saat ICE masih Checking dengan 27 STUN masuk dan nol DTLS masuk. |
| Hanya IPv4 pada socket IPv4 | Tiga konfirmasi spawn pada 1669, 1769 dan 1575 ms sejak POST. |

Hasil ini menunjukkan satu penyebab kegagalan yang dapat diulang di mesin dual-stack. Pengujian di jaringan pemain masih diperlukan untuk menilai waktu masuk di VPS.
