/* Keeps the link with the WebFerry app and runs transfers, so that closing the menu never interrupts one.
   The menu (popup.js) connects to it, sends requests and draws whatever `state` contains. */

const api = typeof browser !== "undefined" ? browser : chrome;
const NATIVE_HOST = "com.webferry.host";
const PUSH_SIZE = 500; // cookies per message to the app
const PULL_SIZE = 350; // keeps answers under the 1 MB limit of browsers

const state = {
  link: "connecting", // "connecting" | "linked" | "missing"
  browsers: [],
  httpFailed: false, // the port or the code given by hand did not work
  job: null, // { kind, from, to, parts: { cookies: { state, … } }, finished }
};
const menus = new Set();

function publish() {
  menus.forEach((menu) => menu.postMessage(state));
}

/* ---------- Talking to the app ---------- */

let native = null; // port to the app started by the browser
let http = null; // { port, token } when the user runs `webferry --bridge` instead
let lastId = 0;
const waiting = new Map();

function dropNative(reason) {
  native = null;
  waiting.forEach(({ reject }) => reject(new Error(reason)));
  waiting.clear();
}

function callNative(action, payload) {
  if (!native) {
    const port = api.runtime.connectNative(NATIVE_HOST);
    port.onMessage.addListener((answer) => {
      waiting.get(answer.id)?.resolve(answer);
      waiting.delete(answer.id);
    });
    port.onDisconnect.addListener(() => {
      const reason = api.runtime.lastError?.message ?? port.error?.message ?? "disconnected";
      if (native === port) dropNative(reason);
    });
    native = port;
  }
  return new Promise((resolve, reject) => {
    const id = ++lastId;
    waiting.set(id, { resolve, reject });
    native.postMessage({ id, action, ...payload });
  });
}

const ROUTES = {
  browsers: ["GET", "/api/browsers"],
  cookies_push: ["POST", "/api/cookies/push"],
  cookies_pull: ["GET", "/api/cookies/pull"],
  migrate: ["POST", "/api/migrate"],
};

async function callHttp(action, payload) {
  const [method, path] = ROUTES[action];
  const query = method === "GET" ? `?${new URLSearchParams(payload)}` : "";
  const response = await fetch(`http://127.0.0.1:${http.port}${path}${query}`, {
    method,
    headers: { "Content-Type": "application/json", "X-WebFerry-Token": http.token },
    body: method === "POST" ? JSON.stringify(payload) : undefined,
  });
  return response.json();
}

async function call(action, payload = {}) {
  const answer = await (http ? callHttp : callNative)(action, payload);
  if (answer.ok === false) throw Object.assign(new Error(answer.error), { code: answer.code });
  return answer;
}

let refreshing = false;

/** Asks the app which browsers exist and which ones are running. Also tells whether the app answers at all. */
async function refresh() {
  if (refreshing || (state.job && !state.job.finished)) return;
  refreshing = true;
  try {
    state.browsers = (await call("browsers")).browsers;
    state.link = "linked";
  } catch {
    state.link = "missing";
  } finally {
    refreshing = false;
  }
  publish();
}

/* ---------- Transfers ---------- */

function begin(kind, request, parts) {
  const name = (id) => state.browsers.find((b) => b.id === id)?.browser ?? "";
  state.job = {
    kind,
    from: name(request.from),
    to: name(request.to),
    parts: Object.fromEntries(parts.map((part) => [part, { state: "waiting" }])),
    finished: false,
  };
  publish();
}

/** Runs one part and records how it went, so that a failing part never hides the others. */
async function runPart(part, work) {
  const show = (progress) => {
    state.job.parts[part] = { state: "working", ...progress };
    publish();
  };
  show({});
  try {
    state.job.parts[part] = { state: "done", failed: 0, ...(await work(show)) };
  } catch (error) {
    state.job.parts[part] = { state: "failed", problem: error.code ?? "unexpected", detail: error.message };
  }
  publish();
}

const portable = (c) => ({
  name: c.name,
  value: c.value,
  domain: c.domain,
  path: c.path || "/",
  expiresSec: c.expirationDate ?? null,
  secure: !!c.secure,
  httpOnly: !!c.httpOnly,
  sameSite: c.sameSite || "lax",
  hostOnly: !!c.hostOnly,
});

/** From this browser to another one. This browser reads its own cookies, which nothing else can do. */
async function send({ from, to, parts, domains }) {
  begin("send", { from, to }, parts);
  const migrate = async (wanted) => {
    const request = { fromId: from, toId: to, domains, cookies: false, localstorage: false, indexeddb: false, ...wanted };
    return (await call("migrate", request)).report;
  };
  const work = {
    async cookies() {
      const cookies = (await api.cookies.getAll({})).map(portable);
      for (let i = 0; i === 0 || i < cookies.length; i += PUSH_SIZE) {
        await call("cookies_push", { append: i > 0, cookies: cookies.slice(i, i + PUSH_SIZE) });
      }
      if (!cookies.length) return { count: 0 };
      return { count: (await migrate({ cookies: true, useBufferedCookies: true })).cookiesWritten };
    },
    async prefs() {
      const report = await migrate({ localstorage: true });
      return { count: report.lsOrigins, failed: report.lsFailed };
    },
    async offline() {
      const report = await migrate({ indexeddb: true });
      return { count: report.idbOrigins, failed: report.idbFailed };
    },
  };
  for (const part of parts) await runPart(part, work[part]);
  state.job.finished = true;
  publish();
}

/** Same rules as the browser applies: a cookie it would refuse is counted as failed. */
function cookieToSet(c) {
  const host = c.domain.replace(/^\./, "");
  const details = {
    url: `${c.secure ? "https" : "http"}://${host}${c.path || "/"}`,
    name: c.name,
    value: c.value,
    path: c.path || "/",
    secure: !!c.secure,
    httpOnly: !!c.httpOnly,
    sameSite: c.sameSite === "strict" || (c.sameSite === "no_restriction" && c.secure) ? c.sameSite : "lax",
  };
  if (!c.hostOnly && !c.name.startsWith("__Host-")) details.domain = c.domain;
  if (typeof c.expiresSec === "number") details.expirationDate = c.expiresSec;
  return details;
}

/** From another browser to this one, cookies only: they can be added while this browser is running. */
async function receive({ from, to, domains }) {
  begin("receive", { from, to }, ["cookies"]);
  await runPart("cookies", async (show) => {
    let count = 0;
    let failed = 0;
    let page;
    do {
      page = await call("cookies_pull", { source: from, domains, offset: count + failed, limit: PULL_SIZE });
      for (const cookie of page.cookies) {
        await api.cookies.set(cookieToSet(cookie)).then(() => { count += 1; }, () => { failed += 1; });
      }
      show({ done: count + failed, total: page.total });
    } while (page.hasMore && page.cookies.length);
    return { count, failed };
  });
  state.job.finished = true;
  publish();
}

/* ---------- Requests from the menu ---------- */

const REQUESTS = {
  refresh,
  send,
  receive,
  forget() {
    state.job = null;
    publish();
    return refresh();
  },
  async useHttp({ port, token }) {
    http = { port, token };
    try {
      await call("browsers");
      state.httpFailed = false;
    } catch {
      http = null; // back to the app, which may still get linked
      state.httpFailed = true;
    }
    return refresh();
  },
};

api.runtime.onConnect.addListener((menu) => {
  menus.add(menu);
  menu.onDisconnect.addListener(() => menus.delete(menu));
  menu.onMessage.addListener(({ request, ...details }) => {
    if ((request === "send" || request === "receive") && state.job && !state.job.finished) return;
    REQUESTS[request](details);
  });
  menu.postMessage(state);
  refresh();
});

api.runtime.onInstalled.addListener(({ reason }) => {
  if (reason === "install") api.tabs.create({ url: api.runtime.getURL("popup.html?onboarding=1") });
});
