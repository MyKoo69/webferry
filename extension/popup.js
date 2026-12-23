/* The extension menu. The work happens in background.js, which sends its `state` here to be drawn. */

const api = typeof browser !== "undefined" ? browser : chrome;
const $ = (id) => document.getElementById(id);

const PARTS = [
  { id: "cookies", unit: "cookieCount" },
  { id: "prefs", unit: "siteCount" },
  { id: "offline", unit: "siteCount" },
];
const LOGOS = [
  ["opera gx", "opera-gx"], ["opera", "opera"], ["zen", "zen"], ["helium", "helium"], ["brave", "brave"],
  ["edge", "edge"], ["vivaldi", "vivaldi"], ["librewolf", "librewolf"], ["floorp", "floorp"], ["arc", "arc"],
  ["chromium", "chromium"], ["chrome", "chrome"], ["firefox", "firefox"],
];
const MARK_PATHS = {
  done: "m3 8.500 3.500 3.500L13 4.500",
  failed: "m4 4 8 8m0-8-8 8",
  waiting: "M8 7v2",
  working: "",
};

function makeMarkIcon(state) {
  const d = MARK_PATHS[state];
  if (!d) return null;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", d);
  svg.appendChild(path);
  return svg;
}

let state = { link: "connecting", browsers: [], job: null };
let refused = false; // access to the sites was denied: their cookies are out of reach
let hereName = null; // name of the browser showing this menu, when it can be told

/* What the user picked, kept while the menu is closed. */
const choice = { way: "send", here: "", other: "", sites: "", wanted: { cookies: true, prefs: true, offline: true } };
try { Object.assign(choice, JSON.parse(localStorage.getItem("choice"))); } catch { /* first time */ }

function remember() {
  localStorage.setItem("choice", JSON.stringify(choice));
}

/* ---------- Which browser is this? ---------- */

async function findOwnName() {
  if (api.runtime.getBrowserInfo) return (await api.runtime.getBrowserInfo()).name; // Firefox family
  if (navigator.brave) return "Brave";
  const agent = navigator.userAgent;
  if (agent.includes("Edg/")) return "Edge";
  if (agent.includes("OPR/")) return "Opera";
  const brands = navigator.userAgentData?.brands.map((b) => b.brand) ?? [];
  return brands.includes("Google Chrome") ? "Chrome" : null; // Helium, Vivaldi and Arc look like plain Chromium
}

/** Profiles that may be this browser: narrowed down as long as something is left. */
function herePossible() {
  const engine = api.runtime.getBrowserInfo ? "gecko" : "chromium";
  const clues = [
    (b) => b.engine === engine && !b.isSandbox,
    (b) => hereName && b.browser.toLowerCase().includes(hereName.toLowerCase()),
    (b) => hereName || !["Chrome", "Brave", "Edge", "Opera", "Opera GX"].includes(b.browser),
    (b) => b.open,
    (b) => b.hasExtension,
  ];
  return clues.reduce((left, clue) => {
    const kept = left.filter(clue);
    return kept.length ? kept : left;
  }, state.browsers);
}

const pick = (list, id) => list.find((b) => b.id === id) ?? list[0];

function ends() {
  const possible = herePossible();
  const here = pick(possible, choice.here);
  const others = state.browsers.filter((b) => !b.isSandbox && b.id !== here?.id);
  const other = others.find((b) => b.id === choice.other)
    ?? others.find((b) => b.engine !== here?.engine) ?? others[0];
  return { possible, here, others, other };
}

/* ---------- Drawing ---------- */

function logoOf(name) {
  const match = LOGOS.find(([word]) => name?.toLowerCase().includes(word));
  return `logos/${match ? match[1] : "other"}.svg`;
}

function labelOf(b) {
  const twins = state.browsers.filter((other) => other.browser === b.browser);
  if (twins.length < 2) return b.browser;
  const profile = b.engine === "gecko" ? b.profileName.replace(/^[^.]*\./, "") : b.profileName;
  const main = ["Default", "default-release", "Default (release)", ""].includes(profile);
  return `${b.browser} (${main ? t("mainProfile") : profile})`;
}

/** "https://www.ChatGPT.com/c/12, claude.ai" becomes "chatgpt.com,claude.ai". */
function cleanSites(text) {
  return text.toLowerCase().split(/[\s,;]+/)
    .map((s) => s.replace(/^\w+:\/\//, "").replace(/^www\./, "").split("/")[0])
    .filter(Boolean).join(",");
}

function fillSelect(select, list, chosen) {
  select.replaceChildren(...list.map((b) => new Option(labelOf(b), b.id, false, b.id === chosen?.id)));
  select.disabled = list.length < 2;
}

function draw() {
  const { link, job } = state;
  $("setup").hidden = link !== "missing";
  $("http-failed").hidden = !state.httpFailed;
  $("transfer").hidden = $("bottom").hidden = link !== "linked";
  $("ways").hidden = link !== "linked" || job !== null;
  if (link !== "linked") return;
  if (job) drawJob(job);
  else drawChoice();
}

function drawChoice() {
  const { possible, here, others, other } = ends();
  const sending = choice.way === "send";
  document.querySelectorAll("[data-way]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.way === choice.way)));
  $("ends").hidden = $("only").hidden = false;
  $("outcome").hidden = true;
  $("crossing").className = "crossing";
  $("crossing").querySelector(".way").style.setProperty("--done", "0");

  const [from, to] = sending ? [here, other] : [other, here];
  fillSelect($("from"), sending ? possible : others, from);
  fillSelect($("to"), sending ? others : possible, to);
  $("from-logo").src = logoOf(from?.browser);
  $("to-logo").src = logoOf(to?.browser);

  const onlyCookies = here?.engine === "gecko" && other?.engine === "gecko";
  $("parts").hidden = !sending;
  $("parts").replaceChildren(...PARTS.map(({ id }) => {
    const blocked = id !== "cookies" && onlyCookies;
    const box = Object.assign(document.createElement("input"), {
      type: "checkbox", className: "box mark", checked: choice.wanted[id] && !blocked, disabled: blocked,
    });
    box.dataset.part = id;
    return partRow("label", box, id, "", blocked ? t("unsupported") : t(`${id}Hint`), !box.checked);
  }));

  const parts = sending ? PARTS.map((p) => p.id).filter((id) => choice.wanted[id] && !(id !== "cookies" && onlyCookies)) : ["cookies"];
  let status = sending ? t("replace", { browser: to?.browser }) : t("receiveHint");
  let warn = false;
  let ready = true;
  if (!other) [status, ready] = [t("noOther"), false];
  else if (!parts.length) [status, ready] = [t("pickSomething"), false];
  else if (sending && to.open) [status, warn, ready] = [t("closeTarget", { browser: to.browser }), true, false];
  else if (refused) [status, warn] = [t("needAccess"), true];
  say(status, warn);
  button(other && sending ? t("transfer", { browser: to.browser }) : t("bringHere"), ready, async () => {
    // Check before requesting so Chrome/Edge never reject on already-granted required host_permissions.
    if (parts.includes("cookies")) {
      let granted = false;
      try {
        granted = await api.permissions.contains({ origins: ["<all_urls>"] });
        if (!granted) granted = await api.permissions.request({ origins: ["<all_urls>"] });
      } catch {
        granted = true;
      }
      refused = !granted;
    } else {
      refused = false;
    }
    if (refused) draw();
    else ask(choice.way, { from: from.id, to: to.id, parts, domains: cleanSites(choice.sites) });
  });
}

function partRow(tag, mark, id, count, hint, off = false) {
  const row = Object.assign(document.createElement(tag), { className: `part ${off ? "off" : ""}` });
  const span = (className, textContent) => Object.assign(document.createElement("span"), { className, textContent });
  row.append(mark, span("name", t(id)), span("count", count), span("hint", hint));
  return row;
}

function drawJob(job) {
  const parts = Object.values(job.parts);
  const failed = parts.filter((p) => p.state === "failed");
  let result = "running";
  if (job.finished) {
    if (failed.length === parts.length) result = "failed";
    else if (failed.length) result = "partial";
    else result = parts.some((p) => p.count) ? "done" : "empty";
  }
  $("ends").hidden = $("only").hidden = true;
  $("outcome").hidden = $("parts").hidden = false;
  $("from-logo").src = logoOf(job.from);
  $("to-logo").src = logoOf(job.to);
  $("crossing").className = `crossing ${{ running: "moving", done: "arrived", failed: "broken" }[result] ?? ""}`;
  const share = parts.reduce((sum, p) => {
    if (p.state === "working") return sum + (p.total ? p.done / p.total : 0);
    return sum + (p.state === "waiting" ? 0 : 1);
  }, 0) / parts.length;
  $("crossing").querySelector(".way").style.setProperty("--done", String(result === "empty" ? 0 : share));

  $("outcome-title").textContent = t(result, { browser: job.to });
  $("outcome-text").textContent = failed.length && job.finished
    ? explain(failed[0], job)
    : { running: t("runningText"), done: t(job.kind === "send" ? "doneText" : "receivedText"), empty: t("emptyText") }[result] ?? "";

  $("parts").replaceChildren(...PARTS.filter(({ id }) => job.parts[id]).flatMap(({ id, unit }) => {
    const part = job.parts[id];
    const mark = Object.assign(document.createElement("span"), { className: `mark ${part.state}` });
    const icon = makeMarkIcon(part.state);
    if (icon) mark.appendChild(icon);
    const count = part.state === "done" ? t(unit, { n: part.count }) : part.total ? t("progress", part) : "";
    const rows = [partRow("div", mark, id, count, t(`${id}Hint`))];
    if (part.failed) rows.push(Object.assign(document.createElement("p"), { className: "note warn part-note", textContent: t("itemsFailed", { n: part.failed }) }));
    return rows;
  }));
  say("");
  button(t("back"), job.finished, () => ask("forget"));
}

function explain(part, job) {
  const source = state.browsers.find((b) => b.browser === job.from);
  // Reading a browser that is running usually fails because it keeps its files to itself.
  const problem = part.problem === "unexpected" && job.kind === "receive" && source?.open ? "sourceOpen" : part.problem;
  return t(problem in TEXT[language] ? problem : "unexpected", { from: job.from, to: job.to, detail: part.detail });
}

function say(text, warn = false) {
  $("status").textContent = text;
  $("status").classList.toggle("warn", warn);
}

function button(label, enabled, action) {
  Object.assign($("primary"), { textContent: label, disabled: !enabled, onclick: action });
}

/* ---------- Link with background.js ---------- */

let port = null;

function connect() {
  port = api.runtime.connect({ name: "menu" });
  port.onMessage.addListener((next) => {
    state = next;
    draw();
  });
  // Browsers may put the background to sleep: come back to it.
  port.onDisconnect.addListener(() => { port = null; });
}

function ask(request, details = {}) {
  if (!port) connect();
  port.postMessage({ request, ...details });
}

/* ---------- Start ---------- */

document.querySelectorAll("[data-t]").forEach((el) => { el.textContent = t(el.dataset.t); });
document.querySelectorAll("[data-label]").forEach((el) => { el.placeholder = t(el.dataset.label); el.setAttribute("aria-label", t(el.dataset.label)); });
document.body.classList.toggle("onboarding", new URLSearchParams(location.search).get("onboarding") === "1");
$("sites").placeholder = t("onlyExample");
$("sites").value = choice.sites;
$("extension-id").value = api.runtime.id;
$("command").value = api.runtime.getBrowserInfo
  ? "webferry --install-native-host"
  : `webferry --install-native-host --extension-id ${api.runtime.id}`;
$("port").value = localStorage.getItem("wf_port") ?? "17892";
$("token").value = localStorage.getItem("wf_token") ?? "";

document.querySelectorAll("[data-way]").forEach((el) => el.addEventListener("click", () => {
  choice.way = el.dataset.way;
  remember();
  draw();
}));
for (const side of ["from", "to"]) {
  $(side).addEventListener("change", (e) => {
    const isHere = (side === "from") === (choice.way === "send");
    choice[isHere ? "here" : "other"] = e.target.value;
    remember();
    draw();
  });
}
$("parts").addEventListener("change", (e) => {
  const { part } = e.target.dataset;
  choice.wanted[part] = e.target.checked;
  remember();
  draw();
  document.querySelector(`[data-part="${part}"]`)?.focus();
});
$("sites").addEventListener("input", (e) => { choice.sites = e.target.value; remember(); });
for (const id of ["extension-id", "command", "token"]) $(id).addEventListener("focus", (e) => e.target.select());
$("http").addEventListener("submit", (e) => {
  e.preventDefault();
  const [bridgePort, token] = [Number($("port").value) || 17892, $("token").value.trim()];
  localStorage.setItem("wf_port", String(bridgePort));
  localStorage.setItem("wf_token", token);
  ask("useHttp", { port: bridgePort, token });
});

findOwnName().then((name) => {
  hereName = name;
  connect();
  // Follows browsers being opened or closed, and the app being linked.
  setInterval(() => { if (!state.job) ask("refresh"); }, 2000);
});
