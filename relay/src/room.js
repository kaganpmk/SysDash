// SysDash Remote — Durable Object: oda başına host + viewer eşleştirmesi.
// Sözleşme: ../PROTOCOL.md §2 (challenge–response), §4 (kapatma kodları).
// Durum yalnız bellekte; KV/D1/storage yok.
//
// Röle şifreyi GÖRMEZ: yalnız `auth_challenge` / `auth_proof` / `auth_result`
// mesajlarını aynen iletir. Proof hiçbir yerde saklanmaz, loglanmaz.
//
// Not: hibernation API'si (ctx.acceptWebSocket) bilinçli olarak KULLANILMIYOR.
// Oda durumu bellekte tutulduğu için DO'nun uyutulması eşleştirmeyi bozar;
// standart accept() soket açıkken DO'yu ayakta tutar.

const CLOSE = {
  HOST_GONE: 4401, // host gitti
  AUTH_FAILED: 4403, // şifre yanlış / doğrulama başarısız
  NOT_FOUND: 4404, // kod bulunamadı / geçersiz
  CONFLICT: 4409, // kod çakışması (ikinci host)
  RATE_LIMIT: 4429, // çok fazla deneme
};

const WAITING_TIMEOUT_MS = 30_000; // viewer host'suz 30 sn bekler
// auth_need → auth_result için üst sınır. Host yeniden bağlanırken (backoff
// en fazla 5 sn + TLS el sıkışması) 10 sn yetmiyordu; viewer "Wrong password"
// ekranına düşüyordu. 20 sn güvenli.
const AUTH_TIMEOUT_MS = 20_000;
const NONCE_TTL_MS = 60_000; // challenge → proof için üst sınır
const RATE_WINDOW_MS = 10 * 60_000; // 10 dakikalık pencere
const RATE_MAX_FAILURES = 5; // 5'ten fazla başarısız proof → 4429

const CODE_RE = /^\d{6}$/;

/** Mesajın yalnız `type` alanını okur; içeriği saklamaz. */
function messageType(raw) {
  try {
    const msg = JSON.parse(raw);
    return msg && typeof msg === 'object' ? msg.type : null;
  } catch {
    return null;
  }
}

export class Room {
  constructor(state, env) {
    this.state = state;
    this.env = env;
    /** @type {WebSocket|null} */
    this.host = null;
    /**
     * viewer soketi → durum. `verified` false iken veri karesi ALMAZ.
     * @type {Map<WebSocket, {verified: boolean, waitingTimer: any, authTimer: any, challengeAt: number}>}
     */
    this.viewers = new Map();
    /** @type {number[]} başarısız proof zaman damgaları (oda bazında) */
    this.failures = [];
    /**
     * En son proof gönderen viewer. `auth_result` YALNIZ buna uygulanır; aksi hâlde
     * aynı anda bekleyen ikinci viewer, birincinin proof'uyla doğrulanmış sayılırdı.
     * @type {WebSocket|null}
     */
    this.authCandidate = null;
  }

  async fetch(request) {
    const url = new URL(request.url);
    const role = request.headers.get('x-sysdash-role') || url.searchParams.get('role');
    const code = request.headers.get('x-sysdash-code') || url.searchParams.get('code');

    if ((request.headers.get('Upgrade') || '').toLowerCase() !== 'websocket') {
      return new Response('websocket upgrade required', { status: 426 });
    }
    if (role !== 'host' && role !== 'viewer') {
      return new Response('invalid role', { status: 400 });
    }
    if (!code || !CODE_RE.test(code)) {
      return new Response('invalid code', { status: 400 });
    }

    const pair = new WebSocketPair();
    const client = pair[0];
    const server = pair[1];
    server.accept();

    if (role === 'host') {
      this.attachHost(server);
    } else {
      this.attachViewer(server);
    }

    return new Response(null, { status: 101, webSocket: client });
  }

  // ---------------------------------------------------------------- host

  attachHost(ws) {
    // Aynı kodla ikinci host: eski host 4409 ile kapatılır.
    if (this.host && this.host !== ws) {
      const old = this.host;
      this.host = null;
      this.safeClose(old, CLOSE.CONFLICT, 'code conflict');
    }
    this.host = ws;

    ws.addEventListener('message', (ev) => this.onHostMessage(ws, ev));
    ws.addEventListener('close', () => this.onHostClose(ws));
    ws.addEventListener('error', () => this.onHostClose(ws));

    // Host yeniden bağlandı: önceki doğrulamalar GEÇERSİZ. Yeni host oturumu
    // `authed=false` ile başlar; viewer'lar yeniden kanıt göndermezse kare
    // akmaz ve ekranda "Waiting for device…" / donmuş değer kalır.
    for (const [viewer, st] of this.viewers) {
      st.verified = false;
      this.beginAuth(viewer, st);
    }
  }

  onHostMessage(ws, ev) {
    // 4409 ile düşürülmüş eski host'un kuyrukta kalan mesajları yeni odaya sızmasın.
    if (this.host !== ws) return;

    // İkili kare (1 bayt başlık + deflate JSON): doğrulanmış viewer'lara AYNEN gider.
    // Röle içeriği açmaz, sıkıştırmayı bilmez — yalnız iletir.
    if (typeof ev.data !== 'string') {
      for (const [viewer, st] of this.viewers) {
        if (!st.verified) continue;
        try {
          viewer.send(ev.data);
        } catch {
          this.closeViewer(viewer, st, CLOSE.HOST_GONE, 'host gone');
        }
      }
      return;
    }

    const type = messageType(ev.data);

    // Host'un ürettiği challenge, bekleyen viewer'lara AYNEN gider.
    if (type === 'auth_challenge') {
      const now = Date.now();
      for (const [viewer, st] of this.viewers) {
        if (st.verified) continue;
        st.challengeAt = now;
        this.sendRaw(viewer, ev.data);
      }
      return;
    }

    // Host'un kararı: viewer'ı doğrula ya da düşür.
    if (type === 'auth_result') {
      this.onAuthResult(ev.data);
      return;
    }

    // Veri karesi: YALNIZ doğrulanmış viewer'lara. Doğrulanmamışa kare gitmez.
    for (const [viewer, st] of this.viewers) {
      if (!st.verified) continue;
      try {
        viewer.send(ev.data);
      } catch {
        this.closeViewer(viewer, st, CLOSE.HOST_GONE, 'host gone');
      }
    }
    // Doğrulanmış viewer yoksa kare düşer (buffer yok).
  }

  onAuthResult(raw) {
    let ok = false;
    try {
      ok = JSON.parse(raw).ok === true;
    } catch {
      ok = false;
    }

    // Hedef: proof'u gönderen viewer. Yoksa (beklenmez) tüm bekleyenler.
    const candidate = this.authCandidate;
    const pending =
      candidate && this.viewers.has(candidate) && !this.viewers.get(candidate).verified
        ? [[candidate, this.viewers.get(candidate)]]
        : [...this.viewers].filter(([, st]) => !st.verified);
    if (pending.length === 0) return;
    this.authCandidate = null;

    if (ok) {
      for (const [viewer, st] of pending) {
        this.clearAuth(st);
        st.verified = true;
        st.challengeAt = 0;
        this.send(viewer, { type: 'paired' });
        this.send(this.host, { type: 'viewer_joined' });
      }
      return;
    }

    // Başarısız proof: oda sayacı 5'i geçtiyse 4429, aksi hâlde 4403.
    this.recordFailure();
    const limited = this.failureCount() > RATE_MAX_FAILURES;
    for (const [viewer, st] of pending) {
      this.send(viewer, { type: 'auth_failed' });
      this.closeViewer(
        viewer,
        st,
        limited ? CLOSE.RATE_LIMIT : CLOSE.AUTH_FAILED,
        limited ? 'too many attempts' : 'auth failed',
      );
    }
    this.send(this.host, { type: 'auth_failed' });
  }

  onHostClose(ws) {
    if (this.host !== ws) return; // çakışmada kapatılan eski host
    this.host = null;
    for (const [viewer, st] of [...this.viewers]) {
      this.send(viewer, { type: 'host_gone' });
      this.closeViewer(viewer, st, CLOSE.HOST_GONE, 'host gone');
    }
    this.viewers.clear();
  }

  // -------------------------------------------------------------- viewer

  attachViewer(ws) {
    // Oda bazında çok fazla başarısız deneme: yeni viewer'ı hiç kabul etme.
    if (this.failureCount() > RATE_MAX_FAILURES) {
      this.safeClose(ws, CLOSE.RATE_LIMIT, 'too many attempts');
      return;
    }

    /** @type {{verified: boolean, waitingTimer: any, authTimer: any, challengeAt: number}} */
    const st = { verified: false, waitingTimer: null, authTimer: null, challengeAt: 0 };
    this.viewers.set(ws, st);

    ws.addEventListener('message', (ev) => this.onViewerMessage(ws, ev));
    ws.addEventListener('close', () => this.onViewerClose(ws));
    ws.addEventListener('error', () => this.onViewerClose(ws));

    if (this.host) {
      this.beginAuth(ws, st);
      return;
    }

    // Host yok: viewer bekler; 30 sn içinde host gelmezse 4404.
    this.send(ws, { type: 'waiting' });
    st.waitingTimer = setTimeout(() => {
      st.waitingTimer = null;
      this.closeViewer(ws, st, CLOSE.NOT_FOUND, 'code not found');
    }, WAITING_TIMEOUT_MS);
  }

  onViewerMessage(ws, ev) {
    if (typeof ev.data !== 'string') return;
    const st = this.viewers.get(ws);
    if (!st || st.verified) return; // doğrulanmış viewer'dan veri akışı yok
    if (messageType(ev.data) !== 'auth_proof') return;
    if (!this.host) return;

    // Nonce TTL: challenge 60 sn'den eskiyse proof geçersiz sayılır.
    if (st.challengeAt && Date.now() - st.challengeAt > NONCE_TTL_MS) {
      this.recordFailure();
      this.send(ws, { type: 'auth_failed' });
      this.closeViewer(ws, st, CLOSE.AUTH_FAILED, 'nonce expired');
      this.send(this.host, { type: 'auth_failed' });
      return;
    }

    // Proof AYNEN host'a; röle içeriği saklamaz, loglamaz.
    this.authCandidate = ws;
    this.sendRaw(this.host, ev.data);
  }

  onViewerClose(ws) {
    const st = this.viewers.get(ws);
    if (!st) return;
    this.clearWaiting(st);
    this.clearAuth(st);
    this.viewers.delete(ws);
    if (this.authCandidate === ws) this.authCandidate = null;
    if (st.verified && this.host) this.send(this.host, { type: 'viewer_left' });
  }

  // ------------------------------------------------------------- yardımcı

  /** Host'a auth_need gönder, 10 sn'lik auth_result sayacını kur. */
  beginAuth(viewer, st) {
    this.clearWaiting(st);
    this.clearAuth(st);
    st.challengeAt = 0;
    this.send(this.host, { type: 'auth_need' });
    st.authTimer = setTimeout(() => {
      st.authTimer = null;
      // 10 sn içinde auth_result gelmedi: viewer 4403 ile kapatılır.
      this.closeViewer(viewer, st, CLOSE.AUTH_FAILED, 'auth timeout');
    }, AUTH_TIMEOUT_MS);
  }

  failureCount() {
    const now = Date.now();
    this.failures = this.failures.filter((t) => now - t < RATE_WINDOW_MS);
    return this.failures.length;
  }

  recordFailure() {
    this.failureCount(); // pencereyi temizle
    this.failures.push(Date.now());
  }

  clearWaiting(st) {
    if (st.waitingTimer !== null) {
      clearTimeout(st.waitingTimer);
      st.waitingTimer = null;
    }
  }

  clearAuth(st) {
    if (st.authTimer !== null) {
      clearTimeout(st.authTimer);
      st.authTimer = null;
    }
  }

  closeViewer(ws, st, code, reason) {
    this.clearWaiting(st);
    this.clearAuth(st);
    this.viewers.delete(ws);
    if (this.authCandidate === ws) this.authCandidate = null;
    this.safeClose(ws, code, reason);
  }

  send(ws, payload) {
    if (!ws) return;
    try {
      ws.send(JSON.stringify(payload));
    } catch {
      // soket kapanmış; kapanış olayı temizliği yapar
    }
  }

  /** Aynen iletim: gelen metin olduğu gibi gönderilir. */
  sendRaw(ws, raw) {
    if (!ws) return;
    try {
      ws.send(raw);
    } catch {
      // soket kapanmış
    }
  }

  safeClose(ws, code, reason) {
    try {
      ws.close(code, reason);
    } catch {
      try {
        ws.close();
      } catch {
        // zaten kapalı
      }
    }
  }
}

export { CLOSE };
