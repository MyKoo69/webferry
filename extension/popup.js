/* WebFerry Companion — Native Messaging first (zero terminal/token), with HTTP --bridge fallback. */

const api = typeof browser !== "undefined" ? browser : chrome;
const NATIVE_HOST = "com.webferry.host";
const PUSH_CHUNK_SIZE = 500;
const PULL_CHUNK_SIZE = 350;

if (new URLSearchParams(location.search).get("onboarding") === "1") {
  document.body.classList.add("onboarding");
}

const el = {
  dot: document.getElementById("status-dot"),
  statusLabel: document.getElementById("status-label"),
  setupCard: document.getElementById("setup-card"),
  installCmd: document.getElementById("install-cmd"),
  btnCopyCmd: document.getElementById("btn-copy-cmd"),
  btnRetryNative: document.getElementById("btn-retry-native"),
  port: document.getElementById("port"),
  token: document.getElementById("token"),
  btnConnectHttp: document.getElementById("btn-connect-http"),
  actions: document.getElementById("actions-card"),
  btnPush: document.getElementById("btn-push"),
  btnPull: document.getElementById("btn-pull"),
  bufferInfo: document.getElementById("buffer-info"),
  fromSelect: document.getElementById("from-select"),
  toSelect: document.getElementById("to-select"),
  domains: document.getElementById("domains"),
  useBuffer: document.getElementById("use-buffer"),
  btnMigrate: document.getElementById("btn-migrate"),
  log: document.getElementById("log"),
};

let transport = null; // "native" | "http"
let nativePort = null;
let nextReqId = 1;
const pendingNative = new Map();

function setLog(msg) {
  el.log.textContent = msg;
}

function isFirefox() {
  return navigator.userAgent.includes("Firefox");
}

function buildInstallCommand() {
  if (isFirefox()) return "webferry --install-native-host";
  const extId = api.runtime?.id || "<ID_EXTENSION>";
  return `webferry --install-native-host --extension-id ${extId}`;
}

function disconnectNative(reason) {
  nativePort = null;
  for (const [, p] of pendingNative) {
    p.reject(new Error(reason || "Connexion native fermée"));
  }
  pendingNative.clear();
}

function ensureNativePort() {
  if (nativePort) return nativePort;
  const port = api.runtime.connectNative(NATIVE_HOST);
  port.onMessage.addListener((msg) => {
    const entry = pendingNative.get(msg.id);
    if (!entry) return;
    pendingNative.delete(msg.id);
    if (msg.ok === false) entry.reject(new Error(msg.error || "Erreur hôte natif"));
    else entry.resolve(msg);
  });
  port.onDisconnect.addListener(() => {
    const err = api.runtime.lastError?.message || "Hôte Native Messaging introuvable";
    disconnectNative(err);
  });
  nativePort = port;
  return port;
}

function nativeCall(action, payload = {}) {
  return new Promise((resolve, reject) => {
    try {
      const port = ensureNativePort();
      const id = nextReqId++;
      pendingNative.set(id, { resolve, reject });
      port.postMessage({ id, action, ...payload });
    } catch (e) {
      reject(e);
    }
  });
}

async function httpCall(method, path, body = null) {
  const baseUrl = `http://127.0.0.1:${Number(el.port.value) || 17892}`;
  const headers = {
    "Content-Type": "application/json",
    "X-WebFerry-Token": el.token.value.trim(),
  };
  const opts = { method, headers };
  if (body !== null) opts.body = JSON.stringify(body);
  const res = await fetch(`${baseUrl}${path}`, opts);
  const data = await res.json();
  if (!res.ok || data.ok === false) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

async function rpc(action, payload = {}) {
  if (transport === "native") {
    return nativeCall(action, payload);
  }
  switch (action) {
    case "browsers":
      return httpCall("GET", "/api/browsers");
    case "cookies_push":
      return httpCall("POST", "/api/cookies/push", payload);
    case "cookies_pull": {
      const qs = new URLSearchParams({
        source: payload.source || "buffer",
        domains: payload.domains || "",
        offset: String(payload.offset || 0),
        limit: String(payload.limit || PULL_CHUNK_SIZE),
      });
      return httpCall("GET", `/api/cookies/pull?${qs}`);
    }
    case "migrate":
      return httpCall("POST", "/api/migrate", payload);
    default:
      throw new Error(`Action inconnue : ${action}`);
  }
}

function populateProfiles(browsers) {
  el.fromSelect.innerHTML = "";
  el.toSelect.innerHTML = "";
  for (const b of browsers) {
    const label = `${b.browser} (${b.profileName || "Root"}) [${b.engine}]`;
    el.fromSelect.add(new Option(label, b.id));
    el.toSelect.add(new Option(label, b.id));
  }
  if (browsers.length > 1) el.toSelect.selectedIndex = 1;
}

function showConnected(modeLabel, data) {
  el.dot.classList.add("ok");
  el.statusLabel.textContent = modeLabel;
  el.setupCard.hidden = true;
  el.actions.hidden = false;
  el.bufferInfo.textContent = `Buffer local : ${data.bufferedCookies} cookies (${data.bufferedSource || "vide"})`;
  populateProfiles(data.browsers || []);
  setLog(`Connecté (${modeLabel}) — ${data.browsers.length} profils détectés.`);
}

function showSetup(msg) {
  el.dot.classList.remove("ok");
  el.statusLabel.textContent = "Non lié";
  el.setupCard.hidden = false;
  el.actions.hidden = true;
  el.installCmd.textContent = buildInstallCommand();
  setLog(msg);
}

async function connectNative() {
  try {
    setLog("Connexion native à WebFerry…");
    await nativeCall("ping");
    transport = "native";
    const data = await rpc("browsers");
    showConnected("Natif ✓", data);
    return true;
  } catch (err) {
    disconnectNative();
    showSetup(`Hôte natif non enregistré (${err.message}). Exécute la commande ci-dessus une fois.`);
    return false;
  }
}

async function connectHttp() {
  try {
    setLog("Connexion HTTP --bridge…");
    localStorage.setItem("wf_port", el.port.value);
    localStorage.setItem("wf_token", el.token.value.trim());
    transport = "http";
    const data = await rpc("browsers");
    showConnected("HTTP Bridge", data);
  } catch (err) {
    transport = null;
    showSetup(`Erreur --bridge : ${err.message}`);
  }
}

async function exportCookiesToRust() {
  el.btnPush.disabled = true;
  try {
    setLog("Lecture des cookies via l'API navigateur…");
    const raw = await api.cookies.getAll({});
    const cookies = raw.map((c) => ({
      name: c.name,
      value: c.value,
      domain: c.domain,
      path: c.path || "/",
      expiresSec: typeof c.expirationDate === "number" ? c.expirationDate : null,
      secure: !!c.secure,
      httpOnly: !!c.httpOnly,
      sameSite: c.sameSite || "lax",
      hostOnly: !!c.hostOnly,
    }));

    const sourceBrowser = isFirefox() ? "Firefox" : "Chromium";
    let res = { received: 0, domains: 0 };
    if (cookies.length === 0) {
      res = await rpc("cookies_push", { sourceBrowser, append: false, cookies: [] });
    } else {
      for (let i = 0; i < cookies.length; i += PUSH_CHUNK_SIZE) {
        const chunk = cookies.slice(i, i + PUSH_CHUNK_SIZE);
        res = await rpc("cookies_push", { sourceBrowser, append: i > 0, cookies: chunk });
      }
    }
    el.bufferInfo.textContent = `Buffer local : ${res.received} cookies (${res.domains} domaines)`;
    setLog(`✓ ${res.received} cookies transférés vers WebFerry (${res.domains} domaines).`);
  } catch (err) {
    setLog(`Erreur export : ${err.message}`);
  } finally {
    el.btnPush.disabled = false;
  }
}

async function importCookiesFromRust() {
  el.btnPull.disabled = true;
  try {
    const source = el.fromSelect.value || "buffer";
    const domains = el.domains.value.trim();
    setLog("Récupération des cookies depuis WebFerry…");

    let offset = 0;
    let ok = 0;
    let fail = 0;
    while (true) {
      const page = await rpc("cookies_pull", { source, domains, offset, limit: PULL_CHUNK_SIZE });
      for (const c of page.cookies || []) {
        const host = c.domain.replace(/^\./, "");
        const scheme = c.secure ? "https" : "http";
        const details = {
          url: `${scheme}://${host}${c.path || "/"}`,
          name: c.name,
          value: c.value,
          path: c.path || "/",
          secure: !!c.secure,
          httpOnly: !!c.httpOnly,
          sameSite:
            c.sameSite === "no_restriction" && c.secure
              ? "no_restriction"
              : c.sameSite === "strict"
                ? "strict"
                : "lax",
        };
        if (!c.hostOnly && !c.name.startsWith("__Host-")) details.domain = c.domain;
        if (typeof c.expiresSec === "number") details.expirationDate = c.expiresSec;
        try {
          await api.cookies.set(details);
          ok++;
        } catch {
          fail++;
        }
      }
      offset += (page.cookies || []).length;
      if (!page.hasMore || !(page.cookies || []).length) break;
    }
    setLog(`✓ ${ok} cookies importés dans ce navigateur (${fail} ignorés).`);
  } catch (err) {
    setLog(`Erreur import : ${err.message}`);
  } finally {
    el.btnPull.disabled = false;
  }
}

async function triggerMigration() {
  el.btnMigrate.disabled = true;
  try {
    setLog("Migration binaire en cours…");
    const res = await rpc("migrate", {
      fromId: el.fromSelect.value,
      toId: el.toSelect.value,
      domains: el.domains.value.trim(),
      useBufferedCookies: el.useBuffer.checked,
      cookies: true,
      localstorage: true,
      indexeddb: true,
      dryRun: false,
    });
    const r = res.report;
    const idbTxt =
      r.idbDbs === 0 && r.idbOrigins > 0
        ? `${r.idbOrigins} origines IDB copiées`
        : `${r.idbDbs} bases IDB (${r.idbRecords} recs)`;
    setLog(`★ Terminé en ${r.elapsedSec.toFixed(2)}s : ${r.cookiesWritten} cookies, ${r.lsKeys} clés LS, ${idbTxt}.`);
  } catch (err) {
    setLog(`Erreur migration : ${err.message}`);
  } finally {
    el.btnMigrate.disabled = false;
  }
}

el.port.value = localStorage.getItem("wf_port") || "17892";
el.token.value = localStorage.getItem("wf_token") || "";
el.btnCopyCmd.addEventListener("click", async () => {
  await navigator.clipboard.writeText(el.installCmd.textContent);
  el.btnCopyCmd.textContent = "Copié !";
  setTimeout(() => (el.btnCopyCmd.textContent = "Copier"), 1500);
});
el.btnRetryNative.addEventListener("click", connectNative);
el.btnConnectHttp.addEventListener("click", connectHttp);
el.btnPush.addEventListener("click", exportCookiesToRust);
el.btnPull.addEventListener("click", importCookiesFromRust);
el.btnMigrate.addEventListener("click", triggerMigration);

// Auto-connect natively on popup / onboarding tab open
connectNative();
