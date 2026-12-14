# SysDash Remote — protokol sözleşmesi (v2, kimlik doğrulamalı)

PC'deki **ajan** (Rust, pencere yok) ile tarayıcı arasında 1 Hz canlı veri. Arada röle var; iki taraf da
dışarı bağlanır (port açma / NAT delme / ekran yansıtma yok).

```
sysdash-agent.exe --wss--> sysdash.alperpamuk.me (Worker + Durable Object) --wss--> tarayıcı
        host                                   röle                                  viewer
```

**v1'den farkı:** şifre doğrulaması eklendi ve **host yetkilidir** — röle şifreyi/proof'u görmez,
saklamaz, loglamaz. Şifre yalnız PC'de (DPAPI ile şifreli) durur.

## 1. Uç noktalar

```
wss://sysdash.alperpamuk.me/ws?role=host&code=NNNNNN
wss://sysdash.alperpamuk.me/ws?role=viewer&code=NNNNNN
```

- `code`: **6 hane**, ajan tarafından donanım parmak izinden türetilir (bkz. §6). Röle kodu
  doğrulamaz; yalnız oda anahtarı olarak kullanır.
- Aynı kodla ikinci host → eski host `4409`.

## 2. Kimlik doğrulama akışı (challenge–response)

```
viewer bağlanır
   │
   ├─ host yok  → röle: {"type":"waiting"}   (30 sn içinde host gelmezse 4404)
   │
   └─ host var  → röle host'a: {"type":"auth_need"}
                  host → röle: {"type":"auth_challenge","nonce":"<32 hex>"}
                  röle → viewer: aynı mesaj
                  viewer hesaplar:
                      key   = PBKDF2-SHA256(password, salt = code, 100_000 tur, 32 bayt)
                      proof = HMAC-SHA256(key, nonce)          → 64 hex
                  viewer → röle: {"type":"auth_proof","proof":"<64 hex>"}
                  röle → host: aynı mesaj
                  host → röle: {"type":"auth_result","ok":true|false}
                     ok  → röle viewer'a {"type":"paired"}, host'a {"type":"viewer_joined"}
                     değil→ röle viewer'a {"type":"auth_failed"} + close 4403
```

Kurallar:
- **Röle şifreyi hiç görmez** (yalnız HMAC proof'u geçirir) ve hiçbir şeyi saklamaz/loglamaz.
- Host, `auth_result` gelene kadar viewer'a **tek bir veri karesi bile** göndermez; röle de
  doğrulanmamış viewer'a kare iletmez.
- Nonce her viewer için tek kullanımlık; 60 sn sonra geçersiz.
- `nonce` HMAC'e **ASCII hex metni** olarak verilir (hex bayta çözülmez): `HMAC(key, nonce.as_bytes())`.
  `salt` da koddur, UTF-8 metin olarak kullanılır.
- Aynı koda 10 dakikada 5'ten fazla başarısız proof → `4429` (oda bazında sayaç, bellekte).

## 3. Veri karesi (host → viewer)

UTF-8 JSON, tek text frame, saniyede bir. `v` alanı **2**.

```json
{
  "v": 2,
  "ts": 1734100000,
  "host": "ALPER",
  "cpu":  { "pct": 23.4, "temp": 66.0, "name": "13th Gen Intel Core i7-13700HX" },
  "gpu":  { "pct": 12.0, "temp": 55.0, "vramUsed": 2.1, "vramTotal": 8.0,
            "name": "NVIDIA GeForce RTX 5060 Laptop GPU", "vendor": "nvidia" },
  "ram":  { "used": 12.4, "total": 32.0, "pct": 38.8 },
  "net":  { "downMbps": 12.3, "upMbps": 1.2, "pingMs": 24, "iface": "Wi-Fi" },
  "disks": [ { "name": "C:", "usedGb": 382, "totalGb": 465, "pct": 82 } ],
  "uptimeSec": 123456
}
```

- `pct` alanları **0–100**. `temp` °C. Hızlar **Mbit/s**. VRAM GB.
- Bilinmeyen alan `null` → viewer `--` yazar. `disks[].pct = -1` → bar çizilmez.
- `gpu.vendor`: `nvidia` | `amd` | `intel` | `other`. Birden çok GPU varsa **en çok yük bindiren**
  gönderilir; `gpu.all` dizisi (opsiyonel) her adaptörün `{name, vendor, pct, temp, vramUsed, vramTotal}`
  özetini taşır.
- Kare ≤ 4 KB.

## 4. Kapatma kodları

| Kod | Anlam |
|---|---|
| 4401 | host gitti |
| 4403 | şifre yanlış (`auth_failed`) |
| 4404 | kod bulunamadı (host yok) |
| 4409 | kod çakışması (ikinci host) |
| 4429 | çok fazla deneme |

## 5. Ajan (PC) tarafı

- Pencere yok, tepsi yok. Yalnız arka plan süreci.
- CLI: `--code` (6 haneli kodu yazar) · `--set-password` (konsoldan şifre alır, DPAPI ile şifreleyip
  `%APPDATA%\SysDash\agent.json`'a yazar) · `--once` (tek kare JSON basar, test için) ·
  `--install` / `--uninstall` (oturum açılışında başlat) · bayraksız = çalış.
- Şifre hiçbir zaman düz metin olarak diske yazılmaz; türetilmiş anahtar DPAPI ile korunur.

## 6. 6 haneli kod türetimi

```
fingerprint = MachineGuid + "|" + CPU ProcessorId + "|" + sistem diski seri no + "|" + BIOS UUID
h           = SHA-256(fingerprint)
code        = 100000 + (u64::from_be_bytes(h[0..8]) % 900000)     → 6 hane, başında 0 yok
```

- Aynı donanım → hep aynı kod. Farklı donanım → farklı kod (900.000 olasılık).
- Donanım bileşeni okunamazsa o alan boş string olarak katılır (kod yine üretilir).
- Kod gizli değildir; güvenliği şifre sağlar.

## 7. Viewer (tarayıcı)

- `https://sysdash.alperpamuk.me/` → **kod + şifre** ekranı → doğrulanınca 2x2 panel.
- PBKDF2 + HMAC **WebCrypto** ile hesaplanır (harici kütüphane yok).
- Şifre `sessionStorage`'da tutulmaz; yalnız bellekte, sekme kapanınca gider.
- Bağlantı kopunca son kare %40 opaklıkta kalır, 3 sn'de bir yeniden dener (şifre tekrar sorulmaz,
  aynı sekmede bellekte).
