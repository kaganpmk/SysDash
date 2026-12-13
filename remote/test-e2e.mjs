// SysDash Remote — yerel uçtan uca test (wrangler dev üzerinde)
const BASE = 'http://127.0.0.1:8787';
const WS = 'ws://127.0.0.1:8787';
const CODE = '123456';

const log = (...a) => console.log(...a);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function open(role, code) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${WS}/ws?role=${role}&code=${code}`);
    const msgs = [];
    ws.onmessage = (e) => msgs.push(e.data);
    ws.onopen = () => resolve({ ws, msgs });
    ws.onerror = (e) => reject(new Error('ws error ' + role));
    ws.onclose = (e) => { ws.closeInfo = { code: e.code, reason: e.reason }; };
  });
}

(async () => {
  let pass = 0, fail = 0;
  const check = (name, ok, extra = '') => {
    if (ok) { pass++; log(`  ✓ ${name}`); }
    else { fail++; log(`  ✗ ${name} ${extra}`); }
  };

  // 1) health
  const h = await (await fetch(`${BASE}/health`)).json();
  check('GET /health → ok:true, protocol:1', h.ok === true && h.protocol === 1, JSON.stringify(h));

  // 2) viewer sayfası
  const html = await (await fetch(`${BASE}/`)).text();
  check('GET / → HTML döndü', html.includes('<html') || html.includes('<!DOCTYPE'));
  check('viewer kod girişi var', /inputmode="numeric"|id="code"/.test(html));
  check('viewer harici script yüklemiyor', !/<script[^>]+src=/.test(html));

  // 3) geçersiz kod
  const bad = await fetch(`${BASE}/ws?role=viewer&code=12`);
  check('kısa kod → 400', bad.status === 400, String(bad.status));

  // 4) host + viewer eşleşmesi
  const host = await open('host', CODE);
  await sleep(200);
  const viewer = await open('viewer', CODE);
  await sleep(300);
  check('viewer "paired" aldı', viewer.msgs.some((m) => m.includes('paired')), JSON.stringify(viewer.msgs));
  check('host "viewer_joined" aldı', host.msgs.some((m) => m.includes('viewer_joined')), JSON.stringify(host.msgs));

  // 5) veri aktarımı
  const frame = JSON.stringify({ v: 1, ts: Date.now(), cpu: { pct: 42.5 }, ram: { pct: 61 } });
  host.ws.send(frame);
  await sleep(300);
  check('kare viewer\'a aynen ulaştı', viewer.msgs.includes(frame), JSON.stringify(viewer.msgs.slice(-2)));

  // 6) ikinci host → eski host 4409
  const host2 = await open('host', CODE);
  await sleep(400);
  check('eski host 4409 ile kapandı', host.ws.closeInfo && host.ws.closeInfo.code === 4409, JSON.stringify(host.ws.closeInfo));

  // 7) host gidince viewer 4401
  host2.ws.close();
  await sleep(500);
  check('viewer 4401 (host gone) aldı', viewer.ws.closeInfo && viewer.ws.closeInfo.code === 4401, JSON.stringify(viewer.ws.closeInfo));

  log(`\nSONUC: ${pass} geçti, ${fail} kaldı`);
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error('TEST HATASI:', e.message); process.exit(2); });
