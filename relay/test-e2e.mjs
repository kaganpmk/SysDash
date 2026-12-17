// SysDash Remote — yerel uçtan uca test (wrangler dev üzerinde), PROTOCOL v2.
// Sahte host (bu dosya) challenge üretir, proof'u kendisi doğrular.
// Çalıştırma: npx wrangler dev --port 8787 --local  (ayrı terminalde)
//             node test-e2e.mjs
import { pbkdf2Sync, createHmac, randomBytes } from 'node:crypto';

const PORT = process.env.PORT || '8787';
const BASE = `http://127.0.0.1:${PORT}`;
const WS = `ws://127.0.0.1:${PORT}`;
// Oda durumu wrangler dev süreci boyunca bellekte kalır (4429 sayacı dâhil);
// test tekrar çalıştırılabilir olsun diye her koşuda taze kod üretilir.
const freshCode = () => String(100000 + Math.floor(Math.random() * 900000));
const CODE = freshCode();
const PASSWORD = 'doğru-şifre-42';

const log = (...a) => console.log(...a);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// PROTOCOL §2: key = PBKDF2-SHA256(şifre, salt = kod, 100_000 tur, 32 bayt)
//              proof = HMAC-SHA256(key, nonce) → 64 hex
// nonce, HMAC'e ASCII hex metni olarak verilir (PROTOCOL §2 notu).
function expectedProof(password, code, nonce) {
  const key = pbkdf2Sync(password, code, 100_000, 32, 'sha256');
  return createHmac('sha256', key).update(nonce).digest('hex');
}

const newNonce = () => randomBytes(16).toString('hex'); // 32 hex

function connect(role, code) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${WS}/ws?role=${role}&code=${code}`);
    const msgs = [];
    const waiters = [];
    const sock = {
      ws,
      msgs,
      closeInfo: null,
      waitFor(pred, timeout = 4000) {
        const hit = msgs.find(pred);
        if (hit !== undefined) return Promise.resolve(hit);
        return new Promise((res, rej) => {
          const w = { pred, resolve: res };
          waiters.push(w);
          setTimeout(() => {
            const i = waiters.indexOf(w);
            if (i >= 0) {
              waiters.splice(i, 1);
              rej(new Error('timeout: beklenen mesaj gelmedi'));
            }
          }, timeout);
        });
      },
      send(obj) {
        ws.send(typeof obj === 'string' ? obj : JSON.stringify(obj));
      },
      close() {
        try {
          ws.close();
        } catch {
          /* zaten kapalı */
        }
      },
    };
    ws.onmessage = (e) => {
      msgs.push(e.data);
      for (const w of [...waiters]) {
        if (w.pred(e.data)) {
          waiters.splice(waiters.indexOf(w), 1);
          w.resolve(e.data);
        }
      }
    };
    ws.onopen = () => resolve(sock);
    ws.onerror = () => reject(new Error('ws error ' + role));
    ws.onclose = (e) => {
      sock.closeInfo = { code: e.code, reason: e.reason };
    };
  });
}

async function waitClose(sock, timeout = 4000) {
  const t0 = Date.now();
  while (!sock.closeInfo) {
    if (Date.now() - t0 > timeout) return null;
    await sleep(50);
  }
  return sock.closeInfo;
}

const isType = (t) => (raw) => {
  try {
    return JSON.parse(raw).type === t;
  } catch {
    return false;
  }
};

(async () => {
  let pass = 0;
  let fail = 0;
  const check = (name, ok, extra = '') => {
    if (ok) {
      pass++;
      log(`  ✓ ${name}`);
    } else {
      fail++;
      log(`  ✗ ${name} ${extra}`);
    }
  };

  // ---------------------------------------------------------------- 1) health
  const h = await (await fetch(`${BASE}/health`)).json();
  check('GET /health → ok:true, protocol:2', h.ok === true && h.protocol === 2, JSON.stringify(h));

  // ------------------------------------------------------- 2) viewer sayfası
  const html = await (await fetch(`${BASE}/`)).text();
  check('GET / → HTML döndü', html.includes('<html') || html.includes('<!DOCTYPE'));
  check('kod girişi var (inputmode="numeric")', /inputmode="numeric"/.test(html));
  check(
    'şifre girişi var (type="password")',
    /id="pass-input"[^>]*type="password"|type="password"[^>]*id="pass-input"/.test(html),
  );
  check('WebCrypto PBKDF2 kullanılıyor', /PBKDF2/.test(html) && /deriveBits/.test(html));
  check('harici script yüklemiyor', !/<script[^>]+src=/.test(html));
  // NOT: "Saved devices" özelliği şifreyi bilinçli olarak localStorage'a yazar
  // (cihaz kullanıcının kendi cihazı, tek dokunuşla giriş). Eski "şifre storage'a
  // yazılmıyor" kontrolü bu yüzden "kayıtlı cihaz localStorage kullanıyor" oldu.
  check(
    'kayıtlı cihazlar localStorage’da (Saved devices)',
    /localStorage\s*\.\s*setItem/.test(html) && /Saved devices/.test(html),
  );

  // ------------------------------------------------------- 3) geçersiz kod
  const bad = await fetch(`${BASE}/ws?role=viewer&code=12`);
  check('kısa kod → 400', bad.status === 400, String(bad.status));

  // ------------------------------------- 4) yanlış proof → auth_failed + 4403
  const host = await connect('host', CODE);
  const viewer = await connect('viewer', CODE);

  const need1 = await host.waitFor(isType('auth_need'));
  check('host "auth_need" aldı', !!need1);
  check(
    'viewer doğrulanmadan "paired" almadı',
    !viewer.msgs.some(isType('paired')),
    JSON.stringify(viewer.msgs),
  );

  const nonce1 = newNonce();
  const challenge1 = JSON.stringify({ type: 'auth_challenge', nonce: nonce1 });
  host.send(challenge1);
  const gotChallenge = await viewer.waitFor(isType('auth_challenge'));
  check('challenge viewer’a AYNEN iletildi', gotChallenge === challenge1, gotChallenge);

  const wrongProof = JSON.stringify({ type: 'auth_proof', proof: '00'.repeat(32) });
  viewer.send(wrongProof);
  const gotProof = await host.waitFor(isType('auth_proof'));
  check('proof host’a AYNEN iletildi', gotProof === wrongProof, gotProof);

  host.send({ type: 'auth_result', ok: false });
  const failedMsg = await viewer.waitFor(isType('auth_failed'));
  check('viewer "auth_failed" aldı', !!failedMsg);
  const vClose = await waitClose(viewer);
  check('yanlış proof → viewer 4403', vClose && vClose.code === 4403, JSON.stringify(vClose));
  check('host "auth_failed" aldı', !!(await host.waitFor(isType('auth_failed'))));

  // ------------------------------- 5) doğru proof → paired + veri aktarımı
  const viewer2 = await connect('viewer', CODE);
  await host.waitFor(isType('auth_need'));
  const nonce2 = newNonce();
  host.send({ type: 'auth_challenge', nonce: nonce2 });
  const ch2 = await viewer2.waitFor(isType('auth_challenge'));
  check('ikinci viewer challenge aldı', !!ch2);

  const proof2 = expectedProof(PASSWORD, CODE, nonce2);
  viewer2.send({ type: 'auth_proof', proof: proof2 });
  // Kuyrukta önceki (yanlış) proof de var: tam olarak beklenen değeri bekle.
  const proofMsg = await host.waitFor((raw) => {
    try {
      const m = JSON.parse(raw);
      return m.type === 'auth_proof' && m.proof === proof2;
    } catch {
      return false;
    }
  });
  const hostSeesOk = JSON.parse(proofMsg).proof === expectedProof(PASSWORD, CODE, nonce2);
  check('host proof’u doğruladı (PBKDF2+HMAC eşleşti)', hostSeesOk);

  host.send({ type: 'auth_result', ok: true });
  check('doğru proof → viewer "paired"', !!(await viewer2.waitFor(isType('paired'))));
  check('host "viewer_joined" aldı', !!(await host.waitFor(isType('viewer_joined'))));

  const frame = JSON.stringify({
    v: 2,
    ts: Date.now(),
    host: 'TEST-PC',
    cpu: { pct: 42.5, temp: 61.0, name: 'Test CPU' },
    gpu: { pct: 12.0, temp: 55.0, vramUsed: 2.1, vramTotal: 8.0, name: 'Test GPU', vendor: 'nvidia' },
    ram: { used: 12.4, total: 32.0, pct: 38.8 },
    net: { downMbps: 12.3, upMbps: 1.2, pingMs: 24, iface: 'Wi-Fi' },
    disks: [{ name: 'C:', usedGb: 382, totalGb: 465, pct: 82 }],
    uptimeSec: 123456,
  });
  host.send(frame);
  const gotFrame = await viewer2.waitFor((raw) => raw === frame);
  check('kare doğrulanmış viewer’a AYNEN ulaştı', gotFrame === frame);

  // ------------------------- 6) doğrulanmamış viewer veri karesi ALMAMALI
  const viewer3 = await connect('viewer', CODE);
  await host.waitFor(isType('auth_need'));
  host.send(frame);
  await sleep(600);
  check(
    'doğrulanmamış viewer kare almadı',
    !viewer3.msgs.some((m) => m === frame),
    JSON.stringify(viewer3.msgs),
  );
  viewer3.close();
  await sleep(200);

  // 6b) aynı anda iki bekleyen viewer: biri doğrulanınca diğeri doğrulanmamalı
  const vA = await connect('viewer', CODE);
  const vB = await connect('viewer', CODE);
  await sleep(300);
  const nonceAB = newNonce();
  host.send({ type: 'auth_challenge', nonce: nonceAB });
  await vA.waitFor(isType('auth_challenge'));
  await vB.waitFor(isType('auth_challenge'));
  const proofAB = expectedProof(PASSWORD, CODE, nonceAB);
  vA.send({ type: 'auth_proof', proof: proofAB });
  await host.waitFor((raw) => {
    try {
      const m = JSON.parse(raw);
      return m.type === 'auth_proof' && m.proof === proofAB;
    } catch {
      return false;
    }
  });
  host.send({ type: 'auth_result', ok: true });
  check('A doğrulandı (paired)', !!(await vA.waitFor(isType('paired'))));
  await sleep(700);
  check('B doğrulanmadı (A’nın proof’u B’ye yaramadı)', !vB.msgs.some(isType('paired')), JSON.stringify(vB.msgs));
  vB.close();
  await sleep(200);

  // ------------------------------------------- 7) ikinci host → eski host 4409
  const host2 = await connect('host', CODE);
  const hClose = await waitClose(host);
  check('eski host 4409 ile kapandı', hClose && hClose.code === 4409, JSON.stringify(hClose));

  // ------------------------------------------- 8) host gidince viewer 4401
  host2.close();
  const v2Close = await waitClose(viewer2);
  check('viewer 4401 (host gone) aldı', v2Close && v2Close.code === 4401, JSON.stringify(v2Close));

  // ------------------------------- 9) 10 sn içinde auth_result yoksa → 4403
  const CODE_T = freshCode();
  const hostT = await connect('host', CODE_T);
  const viewerT = await connect('viewer', CODE_T);
  await hostT.waitFor(isType('auth_need'));
  const tClose = await waitClose(viewerT, 13_000);
  check('auth_result gelmezse viewer 4403 (10 sn)', tClose && tClose.code === 4403, JSON.stringify(tClose));
  hostT.close();
  await sleep(200);

  // --------------------- 10) aynı koda 5’ten fazla başarısız proof → 4429
  const CODE_R = freshCode();
  const hostR = await connect('host', CODE_R);
  const codes = [];
  for (let i = 1; i <= 6; i++) {
    hostR.msgs.length = 0; // önceki turun mesajları yeni turu kirletmesin
    const v = await connect('viewer', CODE_R);
    await hostR.waitFor(isType('auth_need'));
    hostR.send({ type: 'auth_challenge', nonce: newNonce() });
    await v.waitFor(isType('auth_challenge'));
    v.send({ type: 'auth_proof', proof: 'ff'.repeat(32) });
    await hostR.waitFor(isType('auth_proof'));
    hostR.send({ type: 'auth_result', ok: false });
    const info = await waitClose(v);
    codes.push(info ? info.code : null);
  }
  check('ilk 5 başarısız deneme → 4403', codes.slice(0, 5).every((c) => c === 4403), JSON.stringify(codes));
  check('6. başarısız deneme → 4429', codes[5] === 4429, JSON.stringify(codes));
  hostR.close();

  log(`\nSONUC: ${pass} geçti, ${fail} kaldı`);
  process.exit(fail ? 1 : 0);
})().catch((e) => {
  console.error('TEST HATASI:', e.message);
  process.exit(2);
});
