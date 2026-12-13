# SysDash Remote — protokol sözleşmesi (v1)

PC'deki SysDash, iPad'deki tarayıcıya **1 Hz** canlı veri gönderir. Arada bir **röle** var:
PC ve iPad aynı ağda olmak zorunda değil, ikisi de dışarı bağlanır (NAT delme yok, port açma yok).

```
SysDash.exe (WPF)  --wss-->  sysdash.alperpamuk.me (Cloudflare Worker + Durable Object)  --wss-->  iPad (Safari)
        host                                   röle                                                  viewer
```

## 1. Uç nokta

```
wss://sysdash.alperpamuk.me/ws?role=host&code=NNNNNN
wss://sysdash.alperpamuk.me/ws?role=viewer&code=NNNNNN
```

- `code`: 6 haneli rakam, **PC üretir** (`RandomNumberGenerator`, 100000–999999).
- Kod yalnız host bağlıyken geçerlidir; host kopunca oda bellekten düşer (veritabanı yok).
- Aynı kodla ikinci bir host bağlanırsa eski host `4409` ile kapatılır (kod çakışması).

## 2. Röle davranışı

| Durum | Röle ne yapar |
|---|---|
| Host bağlandı | Oda açılır (kod anahtarı). Viewer yoksa bekler. |
| Viewer bağlandı, host var | Viewer'a `{"type":"paired"}` gönderir, host'a `{"type":"viewer_joined"}` |
| Viewer bağlandı, host yok | Viewer'a `{"type":"waiting"}` gönderir; 30 sn içinde host gelmezse `4404` ile kapatır |
| Host'tan gelen veri | **Aynen** tüm viewer'lara iletilir (röle içeriği ayrıştırmaz) |
| Viewer ayrıldı | Host'a `{"type":"viewer_left"}` |
| Host ayrıldı | Tüm viewer'lara `{"type":"host_gone"}`, sonra `4401` ile kapatılır |

Kapatma kodları: `4401` host gitti · `4404` kod bulunamadı/geçersiz · `4409` kod çakışması · `4429` çok fazla deneme.

Röle **veri saklamaz**: son kare bile tutulmaz, yeni viewer bir sonraki kareyi bekler.

## 3. Veri karesi (host → viewer)

UTF-8 JSON, tek WebSocket text frame, saniyede bir. Bilinmeyen alan yok sayılır; eksik/`null` alan
viewer'da `--` olarak çizilir.

```json
{
  "v": 1,
  "ts": 1734100000,
  "host": "KAGAN-PC",
  "cpu":  { "pct": 23.4, "temp": 66.0, "name": "13th Gen Intel Core i7-13700HX" },
  "gpu":  { "pct": 12.0, "temp": 55.0, "vramUsed": 2.1, "vramTotal": 8.0, "name": "NVIDIA GeForce RTX 5060" },
  "ram":  { "used": 12.4, "total": 32.0, "pct": 38.8 },
  "net":  { "downMbps": 12.3, "upMbps": 1.2, "pingMs": 24, "iface": "Wi-Fi" },
  "disks": [ { "name": "C:", "usedGb": 382, "totalGb": 465, "pct": 82 } ],
  "uptimeSec": 123456
}
```

Kurallar:
- `pct` alanları **0–100** (0–1 değil). `temp` °C. Hızlar **Mbit/s** (byte değil).
- `vramUsed`/`vramTotal` GB. Bilinmiyorsa `null` → viewer VRAM satırını gizler.
- `disks` en fazla 4 eleman; `pct` bilinmiyorsa `-1` (bar çizilmez, yalnız boyut yazılır).
- Kare boyutu 2 KB'ı geçmemeli.

## 4. PC tarafı (WPF)

- Tepsi menüsü → **"iPad'e bağla"**: küçük bir pencere açar, 6 haneli kodu ve durumu gösterir
  (`Bağlanıyor…` / `iPad bağlı` / `Bağlantı koptu, yeniden deneniyor`).
- Bağlantı kurulunca **ana panel gizlenir** (tray ikonu kalır); "Bağlantıyı kes" veya iPad
  ayrılınca panel geri gelir.
- `ClientWebSocket` + `System.Text.Json` — **yeni NuGet paketi yok**.
- Kopmada üstel geri çekilme: 1, 2, 4, 8, 15, 15… sn; kod değişmez (host yeniden bağlanır).
- Röle adresi `config.json` → `RemoteUrl` (varsayılan `wss://sysdash.alperpamuk.me/ws`).

## 5. Viewer (iPad)

- `https://sysdash.alperpamuk.me/` → kod giriş ekranı → bağlan → 2x2 kart paneli.
- Aynı görsel dil: `#0D0F14` zemin, `#161A21` kart, `#A9F1FE` aksan, mono rakamlar.
- Bağlantı koptuğunda son kareyi soluk gösterip "yeniden bağlanıyor" yazar; 3 sn'de bir dener.
- "Ana ekrana ekle" ile tam ekran (PWA manifest + `display: standalone`).
