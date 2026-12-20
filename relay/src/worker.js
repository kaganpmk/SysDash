// SysDash Remote — Cloudflare Worker giriş noktası.
// "/" viewer sayfası · "/ws" WebSocket yükseltmesi · "/health" sağlık kontrolü
// Sözleşme: ../PROTOCOL.md §1–§2.

import { Room } from './room.js';

export { Room };

const CODE_RE = /^\d{6}$/;

function json(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      'content-type': 'application/json; charset=utf-8',
      'cache-control': 'no-store',
    },
  });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (url.pathname === '/health') return handleHealth(request);
    if (url.pathname === '/ws') return handleWs(request, env, url);
    if (url.pathname === '/' || url.pathname === '/index.html') {
      return serveViewer(request, env, url);
    }
    return env.ASSETS.fetch(request);
  },
};

function handleHealth(request) {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return json({ error: 'method_not_allowed' }, 405);
  }
  return json({
    ok: true,
    service: 'sysdash-remote',
    protocol: 2,
    auth: 'challenge-response',
    ts: Date.now(),
  });
}

async function serveViewer(request, env, url) {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return json({ error: 'method_not_allowed' }, 405);
  }
  // Dikkat: ASSETS'e "/index.html" sorulursa Cloudflare assets katmanı "/" adresine 307
  // yönlendirir (html_handling) ve "/" → worker → "/index.html" döngüsü oluşur. Bu yüzden
  // her iki yol için de "/" istenir; assets katmanı index.html'i doğrudan döner.
  const assetUrl = new URL('/', url);
  const res = await env.ASSETS.fetch(new Request(assetUrl.toString(), request));
  const headers = new Headers(res.headers);
  // `no-store`: sayfa hic onbellege alinmasin. `no-cache` tarayiciya "once
  // dogrula" der ama telefonda kayitli sayfa eski surumde kalabiliyordu
  // (animasyon 1 sn'de takili kaliyordu). Kucuk bir HTML, onbellege gerek yok.
  headers.set('cache-control', 'no-store, must-revalidate');
  return new Response(res.body, { status: res.status, headers });
}

async function handleWs(request, env, url) {
  if (request.method !== 'GET') {
    return json({ error: 'method_not_allowed' }, 405);
  }

  const role = url.searchParams.get('role');
  const code = url.searchParams.get('code');

  if (role !== 'host' && role !== 'viewer') {
    return json({ error: 'invalid_role', expected: 'host|viewer' }, 400);
  }
  if (!code || !CODE_RE.test(code)) {
    return json({ error: 'invalid_code', expected: '6 haneli rakam' }, 400);
  }
  if ((request.headers.get('Upgrade') || '').toLowerCase() !== 'websocket') {
    return json({ error: 'upgrade_required' }, 426);
  }

  const ip = request.headers.get('CF-Connecting-IP') || 'unknown';
  const stub = env.ROOMS.get(env.ROOMS.idFromName(code));

  const forwarded = new Request(request);
  forwarded.headers.set('x-sysdash-role', role);
  forwarded.headers.set('x-sysdash-code', code);
  forwarded.headers.set('x-sysdash-ip', ip);

  return stub.fetch(forwarded);
}
