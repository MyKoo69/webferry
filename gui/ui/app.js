/* The single screen of the desktop app. `state` holds everything; `render()` draws it. */

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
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
const MARKS = {
  done: '<svg viewBox="0 0 16 16"><path d="m3 8.500 3.500 3.500L13 4.500"/></svg>',
  failed: '<svg viewBox="0 0 16 16"><path d="m4 4 8 8m0-8-8 8"/></svg>',
  stopped: '<svg viewBox="0 0 16 16"><path d="M4 8h8"/></svg>',
  waiting: '<svg viewBox="0 0 16 16"><path d="M8 7v2"/></svg>',
  working: "",
};
/** Stands for the cookie file in the list of browsers. */
const FILE = "file";

const state = {
  browsers: [],
  extension: { linked: false, waiting: 0 },
  from: null,
  to: null,
  file: null, // { name, inventory }
  inventory: null, // null while reading
  wanted: { cookies: true, prefs: true, offline: true },
  excluded: new Set(), // sites unticked by the user
  query: "",
  message: "", // problem to show in the bottom bar until the next choice
  run: null, // { dryRun, parts: { cookies: { state, … } }, phase: "running" | "stopping" | "finished", cancelled }
};

/* ---------- Reading the state ---------- */

const browser = (id) => state.browsers.find((b) => b.id === id);
const source = () => (state.from === FILE ? { id: FILE, name: t("cookieFile"), engine: null } : browser(state.from));
const target = () => browser(state.to);

function logoOf(b) {
  const name = b?.name.toLowerCase() ?? "";
  const match = LOGOS.find(([word]) => name.includes(word));
  return `logos/${match && b.id !== FILE ? match[1] : "other"}.svg`;
}

/** Why a part cannot be transferred between the two chosen browsers, or null. */
function blockedReason(part) {
  if (part === "cookies") return null;
  if (state.from === FILE) return t("fileOnlyCookies");
  if (source()?.engine === "gecko" && target()?.engine === "gecko") return t("unsupported");
  return null;
}

const chosenParts = () => PARTS.map((p) => p.id).filter((id) => state.wanted[id] && !blockedReason(id));
const sites = () => state.inventory?.sites ?? [];
const chosenSites = () => sites().filter((s) => !state.excluded.has(s.name));
const isBusy = () => state.run !== null && state.run.phase !== "finished";

/** What prevents the transfer from starting, or null. `dryRun` ignores an open target: nothing is written. */
function obstacle() {
  if (!state.browsers.length) return { text: t("noBrowser") };
  if (state.browsers.length === 1 && state.from !== FILE) return { text: t("onlyOneBrowser") };
  if (!target() || !source()) return { text: t("pickTarget") };
  if (!state.inventory) return { text: t("reading", { browser: source().name }) };
  if (!chosenParts().length) return { text: t("pickSomething") };
  if (sites().length && !chosenSites().length) return { text: t("pickSite") };
  if (target().open) return { text: t("closeTarget", { browser: target().name }), warn: true, tryAnyway: true };
  return null;
}

/* ---------- Drawing ---------- */

function render() {
  document.querySelectorAll("[data-t]").forEach((el) => { el.textContent = t(el.dataset.t); });
  document.querySelectorAll("[data-language]").forEach((el) => {
    el.setAttribute("aria-pressed", String(el.dataset.language === language));
  });
  const { linked, waiting } = state.extension;
  $("extension-dot").className = `dot ${waiting ? "waiting" : linked ? "on" : ""}`;

  $("swap").title = t("swap");
  $("swap").setAttribute("aria-label", t("swap"));
  $("swap").disabled = state.from === FILE;
  $("choice").hidden = state.run !== null;
  $("outcome").hidden = state.run === null;
  $("stage").classList.toggle("sailing", state.run !== null);
  $("from-logo").src = logoOf(source());
  $("to-logo").src = logoOf(target());

  renderBrowsers("from");
  renderBrowsers("to");
  renderParts();
  renderSites();
  renderCrossing();
  renderBottom();
}

function profileLabel(b) {
  const twins = state.browsers.filter((other) => other.name === b.name);
  if (twins.length < 2) return "";
  // Firefox: "ab12cd34.default-release". Chromium: "Default", "Profile 2".
  const name = b.engine === "gecko" ? b.profile.replace(/^[^.]*\./, "") : b.profile;
  if (["Default", "default-release", "Default (release)", ""].includes(name)) return t("mainProfile");
  return t("profile", { name: name.replace(/^Profile /, "") });
}

function renderBrowsers(side) {
  const list = $(`${side}-list`);
  const entries = side === "from" && state.file
    ? [...state.browsers, { id: FILE, name: t("cookieFile"), detail: state.file.name }]
    : state.browsers;
  list.replaceChildren(...entries.map((b) => {
    const row = document.createElement("label");
    row.className = "browser";
    const input = Object.assign(document.createElement("input"), {
      type: "radio", name: side, value: b.id, checked: state[side] === b.id,
      disabled: side === "to" && b.id === state.from,
    });
    const logo = Object.assign(document.createElement("img"), { src: logoOf(b), alt: "" });
    const name = Object.assign(document.createElement("span"), { className: "name", textContent: b.name });
    const detail = b.detail ?? profileLabel(b);
    if (detail) name.append(Object.assign(document.createElement("span"), { className: "profile", textContent: detail }));
    row.append(input, logo, name);
    if (b.open) row.append(Object.assign(document.createElement("span"), { className: "open", textContent: t("open") }));
    return row;
  }));
}

function countOf(part) {
  if (!state.inventory) return "…";
  if (part === "cookies" && state.inventory.cookiesUnreadable) return "";
  const n = chosenSites().reduce((sum, site) => sum + site[part], 0);
  return t(PARTS.find((p) => p.id === part).unit, { n });
}

function renderParts() {
  const rows = [];
  for (const { id, unit } of PARTS) {
    const done = state.run?.parts[id];
    const blocked = blockedReason(id);
    const wanted = state.wanted[id] && !blocked;
    const row = document.createElement(state.run ? "div" : "label");
    row.className = `part ${wanted ? "" : "off"}`;

    const mark = document.createElement(state.run ? "span" : "input");
    if (state.run) {
      mark.className = `mark ${done?.state ?? ""}`;
      mark.innerHTML = MARKS[done?.state] ?? "";
    } else {
      Object.assign(mark, { type: "checkbox", className: "box mark", checked: wanted, disabled: !!blocked });
      mark.dataset.part = id;
    }

    let count = blocked ? "" : countOf(id);
    if (done?.state === "done") count = t(unit, { n: done.count });
    if (done?.state === "working") count = done.total ? t("progress", done) : "";
    if (state.run && !["done", "working"].includes(done?.state)) count = "";

    const span = (className, textContent) => Object.assign(document.createElement("span"), { className, textContent });
    row.append(mark, span("name", t(id)), span("count", count), span("hint", blocked ?? t(`${id}Hint`)));
    rows.push(row, ...notesFor(id, done));
  }
  $("parts").replaceChildren(...rows);
}

/** Lines under a part: what is locked, unreadable or went wrong. */
function notesFor(part, done) {
  const note = (text, kind) => Object.assign(document.createElement("p"), { className: `note part-note ${kind}`, textContent: text });
  if (state.run) {
    if (!done) return [];
    if (done.state === "failed") return [note(explain(done), "bad")];
    if (done.state === "stopped") return [note(t("partStopped"), "")];
    const notes = [];
    if (done.locked) notes.push(note(t("lockedLeft", { n: done.locked }), "warn"));
    if (done.failed) notes.push(note(t("itemsFailed", { n: done.failed }), "warn"));
    return notes;
  }
  if (part !== "cookies" || !state.inventory || !state.wanted.cookies) return [];
  const name = source()?.name;
  if (state.inventory.cookiesUnreadable) {
    return [note(t(source()?.open ? "unreadable" : "readFailed", { browser: name }), "warn")];
  }
  if (state.inventory.locked) {
    const locked = note(`${t("locked", { n: state.inventory.locked, browser: name })} `, "warn");
    const help = Object.assign(document.createElement("button"), { className: "link", textContent: t("lockedHelp") });
    help.addEventListener("click", showExtension);
    locked.append(help);
    return [locked];
  }
  return [];
}

function renderSites() {
  const chosen = chosenSites().length;
  const all = $("all-sites");
  $("sites").hidden = state.run !== null;
  all.checked = chosen > 0 && chosen === sites().length;
  all.indeterminate = chosen > 0 && chosen < sites().length;
  all.disabled = !sites().length;
  $("all-sites-label").textContent = all.indeterminate ? t("someSites", { n: chosen }) : t("allSites");
  $("search").placeholder = t("search");
  $("search").setAttribute("aria-label", t("search"));

  const query = state.query.trim().toLowerCase();
  const shown = sites().filter((s) => s.name.includes(query));
  const rows = shown.map((site) => {
    const row = document.createElement("label");
    row.className = "site";
    const box = Object.assign(document.createElement("input"), {
      type: "checkbox", className: "box", value: site.name, checked: !state.excluded.has(site.name),
    });
    row.append(box, Object.assign(document.createElement("span"), { textContent: site.name, title: site.name }));
    return row;
  });
  if (!rows.length && state.inventory) {
    const text = query ? t("noMatch", { query: state.query.trim() }) : t("noSites");
    rows.push(Object.assign(document.createElement("p"), { className: "note", textContent: text }));
  }
  $("site-list").replaceChildren(...rows);
}

/** Share of the work done, from 0 to 1. Offline data takes most of the time. */
function progress() {
  const weight = { cookies: 1, prefs: 1, offline: 5 };
  let done = 0;
  let all = 0;
  for (const [id, part] of Object.entries(state.run.parts)) {
    all += weight[id];
    if (part.state === "working") done += weight[id] * (part.total ? part.done / part.total : 0);
    else if (part.state !== "waiting") done += weight[id];
  }
  return all ? done / all : 0;
}

function outcome() {
  const parts = Object.values(state.run.parts);
  const failed = parts.filter((p) => p.state === "failed");
  if (failed.length === parts.length) return "failed";
  if (failed.length) return "partial";
  if (state.run.cancelled) return "stopped";
  if (parts.every((p) => !p.count)) return parts.some((p) => p.failed || p.locked) ? "partial" : "empty";
  return "done";
}

function explain(part) {
  const key = part.problem === "sourceOpen" ? "problemSourceOpen" : part.problem;
  return t(key, { from: source()?.name, to: target()?.name, detail: part.detail || "?" });
}

function renderCrossing() {
  const crossing = $("crossing");
  crossing.className = "crossing";
  const way = crossing.querySelector(".way");
  way.style.setProperty("--done", "0");
  if (!state.run) return;

  const { dryRun, phase } = state.run;
  const to = target().name;
  let title;
  let text;
  if (phase !== "finished") {
    crossing.classList.add("moving");
    way.style.setProperty("--done", String(progress()));
    title = t(dryRun ? "trying" : "running");
    text = t(dryRun ? "tryingText" : "runningText", { browser: to });
  } else {
    const result = outcome();
    way.style.setProperty("--done", result === "stopped" || result === "empty" ? "0" : "1");
    if (result === "done") crossing.classList.add("arrived");
    if (result === "failed") crossing.classList.add("broken");
    const key = dryRun && result !== "empty" ? `try${result[0].toUpperCase()}${result.slice(1)}` : result;
    title = t(key, { browser: to });
    const problem = Object.values(state.run.parts).find((p) => p.state === "failed");
    if (problem) text = explain(problem);
    else if (result === "partial") text = "";
    else if (result === "stopped") text = dryRun ? t("tryingText", { browser: to }) : t("stoppedText", { browser: to });
    else text = t(`${key}Text`, { browser: to });
  }
  $("outcome-title").textContent = title;
  $("outcome-text").textContent = text;
}

function renderBottom() {
  const [primary, secondary] = [$("primary"), $("secondary")];
  const set = (button, label, action, enabled = true, hint = "") => {
    button.hidden = !label;
    button.textContent = label ?? "";
    button.disabled = !enabled;
    button.title = hint;
    button.onclick = action;
  };
  const say = (text, warn = false) => {
    $("status").textContent = text;
    $("status").classList.toggle("warn", warn);
  };
  const leave = () => { state.run = null; render(); };

  if (!state.run) {
    const wall = obstacle();
    set(secondary, t("tryFirst"), () => start(true), !wall || wall.tryAnyway, t("tryHint"));
    set(primary, t("transfer"), confirmTransfer, !wall);
    if (state.message) return say(state.message, true);
    if (wall) return say(wall.text, wall.warn);
    const names = { from: source().name, to: target().name };
    if (source().open && !state.inventory.cookiesUnreadable) return say(t("sourceOpen", { browser: names.from }), true);
    const move = state.excluded.size ? t("summary", { n: chosenSites().length, ...names }) : t("allSummary", names);
    return say(`${move} ${t("localOnly")}`);
  }
  if (state.run.phase !== "finished") {
    set(secondary, null);
    const stopping = state.run.phase === "stopping";
    set(primary, t(stopping ? "stopping" : "stop"), stop, !stopping);
    primary.classList.remove("primary");
    return say(t("localOnly"));
  }
  primary.classList.add("primary");
  const result = outcome();
  const wall = obstacle();
  if (state.run.dryRun) {
    set(secondary, t("back"), leave);
    set(primary, t("transfer"), confirmTransfer, !wall && ["done", "partial"].includes(result));
    return say(wall?.text ?? "", wall?.warn);
  }
  if (result === "done") {
    set(secondary, t("again"), leave);
    set(primary, t("openBrowser", { browser: target().name }), openTarget);
  } else {
    set(secondary, t("back"), leave);
    set(primary, t("retry"), () => start(false), !wall && result !== "empty");
  }
  return say(result !== "done" && wall ? wall.text : "", wall?.warn);
}

/* ---------- Actions ---------- */

/** Names a browser the same way from one launch to the next, unlike its position in the list. */
const memoKey = (b) => (b ? [b.name, b.profile].join("|") : "");

function remember() {
  localStorage.setItem("choice", JSON.stringify({
    from: memoKey(browser(state.from)), to: memoKey(target()), wanted: state.wanted,
  }));
}

function recall() {
  let saved = {};
  try { saved = JSON.parse(localStorage.getItem("choice")) ?? {}; } catch { /* first launch */ }
  const find = (key) => state.browsers.find((b) => key && memoKey(b) === key)?.id;
  const firefox = state.browsers.find((b) => b.engine === "gecko");
  state.from = find(saved.from) ?? firefox?.id ?? state.browsers[0]?.id ?? null;
  const others = state.browsers.filter((b) => b.id !== state.from);
  state.to = others.find((b) => memoKey(b) === saved.to)?.id
    ?? others.find((b) => b.engine !== browser(state.from)?.engine)?.id ?? others[0]?.id ?? null;
  Object.assign(state.wanted, saved.wanted);
}

/** Reads what the source holds. Answers that arrive after another choice are dropped. */
async function readSource() {
  state.excluded.clear();
  state.query = $("search").value = "";
  if (state.from === FILE) {
    state.inventory = state.file.inventory;
    return render();
  }
  const id = state.from;
  state.inventory = null;
  render();
  if (!id) return;
  const inventory = await invoke("read_browser", { id });
  if (state.from !== id) return;
  state.inventory = inventory;
  render();
}

function choose(side, id) {
  const other = side === "from" ? "to" : "from";
  if (state[other] === id) state[other] = state[side] === FILE ? null : state[side];
  state[side] = id;
  state.message = "";
  remember();
  if (side === "from") readSource();
  else render();
  $(`${side}-list`).querySelector("input:checked")?.focus();
}

async function pickFile() {
  state.message = "";
  try {
    const file = await invoke("pick_cookie_file");
    if (!file) return;
    if (!file.inventory.sites.length) {
      state.message = t("fileEmpty");
      return render();
    }
    state.file = file;
    choose("from", FILE);
  } catch {
    state.message = t("fileFailed");
    render();
  }
}

async function start(dryRun) {
  closeDialog();
  const parts = chosenParts();
  state.message = "";
  state.run = {
    dryRun, phase: "running", cancelled: false,
    parts: Object.fromEntries(parts.map((id) => [id, { state: "waiting" }])),
  };
  render();
  try {
    await invoke("start", {
      request: {
        from: state.from === FILE ? null : state.from,
        to: state.to,
        parts,
        sites: state.excluded.size ? chosenSites().map((s) => s.name) : [],
        dryRun,
      },
    });
  } catch (error) {
    state.run = null;
    state.message = t("startFailed", { detail: String(error) });
    render();
  }
}

function stop() {
  state.run.phase = "stopping";
  invoke("cancel");
  render();
}

async function openTarget() {
  const opened = await invoke("launch_browser", { id: state.to });
  if (opened) return;
  $("primary").hidden = true;
}

function confirmTransfer() {
  const name = target().name;
  showDialog(t("confirmTitle", { browser: name }), [paragraph(t("confirmText", { browser: name }))], [
    { label: t("cancel"), action: closeDialog },
    { label: t("transfer"), primary: true, action: () => start(false) },
  ]);
}

/* ---------- Dialogs ---------- */

const paragraph = (text, className = "") => Object.assign(document.createElement("p"), { textContent: text, className });

function showDialog(title, body, buttons) {
  delete $("dialog").dataset.watching;
  $("dialog-title").textContent = title;
  $("dialog-body").replaceChildren(...body);
  $("dialog-buttons").replaceChildren(...buttons.map(({ label, primary, action }) => {
    const button = Object.assign(document.createElement("button"), { className: `btn ${primary ? "primary" : "quiet"}`, textContent: label });
    button.addEventListener("click", action);
    return button;
  }));
  if (!$("dialog").open) $("dialog").showModal();
  $("dialog-buttons").lastElementChild.focus();
}

function closeDialog() {
  if ($("dialog").open) $("dialog").close();
}

function showExtension() {
  const { linked, waiting } = state.extension;
  const manual = document.createElement("details");
  const line = Object.assign(document.createElement("div"), { className: "manual" });
  const input = Object.assign(document.createElement("input"), { className: "field", spellcheck: false, placeholder: t("extManualId") });
  input.setAttribute("aria-label", t("extManualId"));
  const link = Object.assign(document.createElement("button"), { className: "btn", textContent: t("extLink") });
  link.addEventListener("click", () => {
    if (/^[a-p]{32}$/.test(input.value.trim())) linkExtension(input.value.trim());
    else help.textContent = t("extBadId");
  });
  const help = Object.assign(document.createElement("span"), { className: "note", textContent: t("extManualText") });
  line.append(input, link);
  manual.append(Object.assign(document.createElement("summary"), { textContent: t("extManual") }), line, help);

  const close = { label: t("close"), action: closeDialog };
  if (waiting) {
    showDialog(t("extTitle"), [paragraph(t("extWhy")), paragraph(t("extWaiting"))], [
      close, { label: t("extLink"), primary: true, action: () => linkExtension(null) },
    ]);
  } else if (linked) {
    showDialog(t("extTitle"), [paragraph(t("extWhy")), paragraph(t("extLinked"), "good"), manual], [close]);
  } else {
    showDialog(t("extTitle"), [paragraph(t("extWhy")), paragraph(t("extMissing")), manual], [
      close,
      { label: t("extGet"), primary: true, action: () => invoke("get_extension") },
    ]);
    $("dialog").dataset.watching = "true"; // the dialog moves on by itself once the extension is installed
  }
}

async function linkExtension(id) {
  try {
    adopt(await invoke("link_extension", { id }));
    render();
    showExtension();
  } catch (error) {
    showDialog(t("extTitle"), [paragraph(t("extFailed", { detail: String(error) }))], [{ label: t("close"), action: closeDialog }]);
  }
}

/* ---------- Start and upkeep ---------- */

function adopt(overview) {
  state.browsers = overview.browsers;
  state.extension = overview.extension;
}

async function reload() {
  const kept = { from: browser(state.from), to: target() };
  adopt(await invoke("load"));
  const find = (old) => state.browsers.find((b) => old && memoKey(b) === memoKey(old))?.id ?? null;
  if (state.from !== FILE) state.from = find(kept.from);
  state.to = find(kept.to);
  render();
}

/** Follows browsers being opened and closed, so that nobody has to click "refresh". */
async function watchBrowsers() {
  if ($("dialog").open && $("dialog").dataset.watching === "true") {
    await reload();
    if (state.extension.waiting || state.extension.linked) showExtension();
  }
  const open = new Set(await invoke("open_browsers"));
  const changed = state.browsers.filter((b) => b.open !== open.has(b.id));
  if (!changed.length) return;
  changed.forEach((b) => { b.open = open.has(b.id); });
  const sourceChanged = changed.some((b) => b.id === state.from);
  if (sourceChanged && !state.run && state.inventory) await refreshInventory();
  else render();
}

/** Reads the same source again and keeps the sites the user already unticked. */
async function refreshInventory() {
  const id = state.from;
  const inventory = await invoke("read_browser", { id });
  if (state.from === id) state.inventory = inventory;
  render();
}

$("from-list").addEventListener("change", (e) => choose("from", e.target.value));
$("to-list").addEventListener("change", (e) => choose("to", e.target.value));
$("swap").addEventListener("click", () => choose("from", state.to));
$("pick-file").addEventListener("click", pickFile);
$("extension-button").addEventListener("click", showExtension);
$("parts").addEventListener("change", (e) => {
  state.wanted[e.target.dataset.part] = e.target.checked;
  const { part } = e.target.dataset;
  remember();
  render();
  document.querySelector(`[data-part="${part}"]`)?.focus();
});
$("all-sites").addEventListener("change", (e) => {
  if (e.target.checked) state.excluded.clear();
  else sites().forEach((s) => state.excluded.add(s.name));
  render();
});
$("site-list").addEventListener("change", (e) => {
  if (e.target.checked) state.excluded.delete(e.target.value);
  else state.excluded.add(e.target.value);
  const { scrollTop } = $("site-list");
  render();
  $("site-list").scrollTop = scrollTop;
  document.querySelector(`.site input[value="${CSS.escape(e.target.value)}"]`)?.focus({ preventScroll: true });
});
$("search").addEventListener("input", (e) => { state.query = e.target.value; renderSites(); });
document.querySelectorAll("[data-language]").forEach((el) => el.addEventListener("click", () => {
  setLanguage(el.dataset.language);
  localStorage.setItem("language", language);
  render();
}));

listen("progress", ({ payload: { part, ...done } }) => {
  if (!state.run) return;
  state.run.parts[part] = done;
  renderParts();
  renderCrossing();
});
listen("finished", ({ payload }) => {
  if (!state.run) return;
  Object.assign(state.run, { phase: "finished", cancelled: payload.cancelled });
  if (state.quitting) return invoke("quit");
  closeDialog();
  render();
});
listen("close-requested", () => {
  showDialog(t("quitTitle"), [paragraph(t("quitText"))], [
    { label: t("keepGoing"), action: closeDialog },
    { label: t("quitConfirm"), primary: true, action: () => { state.quitting = true; stop(); closeDialog(); } },
  ]);
});

(async () => {
  setLanguage(localStorage.getItem("language") ?? navigator.language.slice(0, 2));
  render();
  try {
    adopt(await invoke("load"));
    recall();
    render();
  } finally {
    await invoke("ready");
  }
  readSource();
  setInterval(() => { if (!isBusy()) watchBrowsers(); }, 1500);
})();
