// SysDash Remote — Durable Object: oda başına host + viewer eşleştirmesi.
// Sözleşme: ../PROTOCOL.md §2. Durum yalnız bellekte; KV/D1/storage yok.
//
// Not: hibernation API'si (ctx.acceptWebSocket) bilinçli olarak KULLANILMIYOR.
// Oda durumu bellekte tutulduğu için DO'nun uyutulması eşleştirmeyi bozar;
// standart accept() soket açıkken DO'yu ayakta tutar.

const CLOSE = {
  HOST_GONE: 4401, // host gitti
  NOT_FOUND: 4404, // kod bulunamadı / geçersiz
  CONFLICT: 4409, // kod çakışması (ikinci host)
  RATE_LIMIT: 4429, // çok fazla deneme
};

const WAITING_TIMEOUT_MS = 30_000; // viewer host'suz 30 sn bekler
const RATE_WINDOW_MS = 60_000; // 1 dakikalık pencere
const RATE_MAX_FAILURES = 20; // 20'den fazla başarısız deneme → 4429

const CODE_RE = /^\d{6}$/;

export class Room {
  constructor(state, env) {
    this.state = state;
    this.env = env;
    /** @type {WebSocket|null} */
    this.host = null;
    /** @type {Set<WebSocket>} */
    this.viewers = new Set();
    /** @type {Map<WebSocket, ReturnType<typeof setTimeout>>} */
    this.waitTimers = new Map();
    /** @type {Map<string, number[]>} ip -> başarısız deneme zaman damgaları */
    this.failures = new Map();
  }

  async fetch(request) {
    const url = new URL(request.url);
    const role = request.headers.get('x-sysdash-role') || url.searchParams.get('role');
    const code = request.headers.get('x-sysdash-code') || url.searchParams.get('code');
    const ip = request.headers.get('x-sysdash-ip') || 'unknown';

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
      this.attachViewer(server, ip);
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

    // Bekleyen viewer'lar varsa hemen eşleştir.
    for (const viewer of this.viewers) {
      this.clearWait(viewer);
      this.send(viewer, { type: 'paired' });
      this.send(ws, { type: 'viewer_joined' });
    }
  }

  onHostMessage(ws, ev) {
    // Yalnız text frame'ler aynen iletilir; röle içeriği ayrıştırmaz, saklamaz.
    if (typeof ev.data !== 'string') return;
    // 4409 ile düşürülmüş eski host'un kuyrukta kalan kareleri yeni odaya sızmasın.
    if (this.host !== ws) return;
    for (const viewer of this.viewers) {
      try {
        viewer.send(ev.data);
      } catch {
        this.dropViewer(viewer);
      }
    }
    // Viewer yoksa kare düşer (buffer yok).
  }

  onHostClose(ws) {
    if (this.host !== ws) return; // çakışmada kapatılan eski host
    this.host = null;
    for (const viewer of [...this.viewers]) {
      this.clearWait(viewer);
      this.send(viewer, { type: 'host_gone' });
      this.safeClose(viewer, CLOSE.HOST_GONE, 'host gone');
    }
    this.viewers.clear();
  }

  // -------------------------------------------------------------- viewer

  attachViewer(ws, ip) {
    if (this.isRateLimited(ip)) {
      this.safeClose(ws, CLOSE.RATE_LIMIT, 'too many attempts');
      return;
    }

    ws.addEventListener('message', () => {
      // Viewer → host veri akışı protokolde tanımlı değil; yok sayılır.
    });
    ws.addEventListener('close', () => this.onViewerClose(ws));
    ws.addEventListener('error', () => this.onViewerClose(ws));

    if (this.host) {
      this.viewers.add(ws);
      this.send(ws, { type: 'paired' });
      this.send(this.host, { type: 'viewer_joined' });
      return;
    }

    // Host yok: bu bir başarısız kod denemesidir.
    this.recordFailure(ip);
    this.viewers.add(ws);
    this.send(ws, { type: 'waiting' });

    const timer = setTimeout(() => {
      this.waitTimers.delete(ws);
      this.viewers.delete(ws);
      this.safeClose(ws, CLOSE.NOT_FOUND, 'code not found');
    }, WAITING_TIMEOUT_MS);
    this.waitTimers.set(ws, timer);
  }

  onViewerClose(ws) {
    if (!this.viewers.has(ws)) return;
    this.viewers.delete(ws);
    this.clearWait(ws);
    if (this.host) this.send(this.host, { type: 'viewer_left' });
  }

  dropViewer(ws) {
    this.viewers.delete(ws);
    this.clearWait(ws);
    this.safeClose(ws, CLOSE.HOST_GONE, 'host gone');
  }

  // ------------------------------------------------------------- yardımcı

  isRateLimited(ip) {
    const now = Date.now();
    const recent = (this.failures.get(ip) || []).filter((t) => now - t < RATE_WINDOW_MS);
    this.failures.set(ip, recent);
    return recent.length >= RATE_MAX_FAILURES;
  }

  recordFailure(ip) {
    const now = Date.now();
    const recent = (this.failures.get(ip) || []).filter((t) => now - t < RATE_WINDOW_MS);
    recent.push(now);
    this.failures.set(ip, recent);
  }

  clearWait(ws) {
    const timer = this.waitTimers.get(ws);
    if (timer !== undefined) {
      clearTimeout(timer);
      this.waitTimers.delete(ws);
    }
  }

  send(ws, payload) {
    try {
      ws.send(JSON.stringify(payload));
    } catch {
      // soket kapanmış; kapanış olayı temizliği yapar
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
