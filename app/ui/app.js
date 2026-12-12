// Penny Pots screens. Every amount is demo money. All logic is in the Rust
// core; this file draws the state it returns and sends actions back.
// Layout rule: one thing per screen, big numbers, everything else one tap away.
"use strict";

// ---- talking to the core -------------------------------------------------
// In the phone/desktop app this goes through Tauri; in `pennypots serve` it
// goes over HTTP to the same code.
async function call(cmd, args = {}) {
  if (window.__TAURI__) return window.__TAURI__.core.invoke("call", { cmd, args });
  const res = await fetch("/api/" + cmd, { method: "POST", body: JSON.stringify(args) });
  const out = await res.json();
  if (!out.ok) throw out.error;
  return out.data;
}

let S = null; // latest state from the core
let openPot = null; // id of the open pot page

const $ = (sel) => document.querySelector(sel);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function money(minor, opts = {}) {
  const sym = S ? S.currency : "₦";
  const abs = Math.abs(minor);
  const frac = abs % 100;
  let text = Math.floor(abs / 100).toLocaleString("en-US");
  if (frac && !opts.whole) text += "." + String(frac).padStart(2, "0");
  return (minor < 0 ? "-" : opts.plus && minor > 0 ? "+" : "") + sym + text;
}
// Big number with the kobo shown smaller.
function bigMoney(minor) {
  const frac = Math.abs(minor) % 100;
  return esc(money(minor, { whole: true })) + (frac ? `<small>.${String(frac).padStart(2, "0")}</small>` : "");
}
const major = (minor) => (minor / 100).toString();
const pot = (id) => S.pots.find((p) => p.id === id);

function niceDate(iso) {
  if (!iso) return "";
  return new Date(iso.slice(0, 10) + "T12:00:00").toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });
}
function dayLabel(day) {
  if (day === S.today) return "Today";
  if (day === addDays(S.today, -1)) return "Yesterday";
  return new Date(day + "T12:00:00").toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" });
}
function addDays(iso, n) {
  const d = new Date(iso + "T12:00:00");
  d.setDate(d.getDate() + n);
  return d.toISOString().slice(0, 10);
}

let toastTimer;
function toast(msg, error = false) {
  const t = $("#toast");
  t.textContent = msg;
  t.className = "toast" + (error ? " error" : "");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.add("hidden"), 2400);
}

// Run an action; true if it worked. Errors show in `errEl` if given.
async function act(cmd, args, errEl) {
  try {
    S = await call(cmd, args);
    render();
    if (S.message) toast(S.message);
    return true;
  } catch (e) {
    if (errEl) errEl.textContent = String(e);
    else toast(String(e), true);
    return false;
  }
}

// ---- screens ---------------------------------------------------------------
function render() {
  renderHome();
  renderActivity();
  if (openPot !== null) renderPot();
}

function potRow(p) {
  const sub = p.locked
    ? `Locked until ${niceDate(p.locked_until)}`
    : p.target > 0
      ? `${Math.floor(p.plan.progress)}% of ${money(p.target, { whole: true })}`
      : p.autosave ? `${money(p.autosave.amount, { whole: true })} ${p.autosave.every}` : "No target";
  return `<button class="row" data-act="open-pot" data-id="${p.id}">
    <div class="dot bg-${p.color}">${esc(p.emoji)}</div>
    <div class="mid"><div class="t">${esc(p.name)}</div><div class="s">${esc(sub)}</div>
      ${p.target > 0 ? `<div class="thin"><i class="fg-${p.color}" style="width:${p.plan.progress}%"></i></div>` : ""}</div>
    <div class="r">${money(p.balance, { whole: true })}</div>
  </button>`;
}

function renderHome() {
  const has = S.pots.length > 0;
  $("#view-home").innerHTML = `
    <div class="balance-block">
      <div class="label">Total saved</div>
      <div class="balance">${bigMoney(S.total_saved)}</div>
      <button class="wallet-link" data-act="add-money">Wallet <b>${money(S.wallet, { whole: true })}</b> · Add</button>
    </div>
    <div class="cta-row">
      <button class="btn primary" data-act="save" ${has ? "" : "disabled"}>Save</button>
      <button class="btn light" data-act="new-pot">New pot</button>
    </div>
    ${has ? `<div class="section-title">Pots</div>${S.pots.map(potRow).join("")}` : `
      <div class="empty">
        <p>A pot is money set aside for one thing,<br>like a laptop or a rainy day.</p>
        <button class="link" data-act="sample">Or try three sample pots</button>
      </div>`}
    <div class="footnote">Demo money only. No real bank or card is involved.</div>`;
}

const KIND = {
  top_up: ["＋", "Demo money added"],
  deposit: ["↓", "Saved"],
  withdraw: ["↑", "Taken out"],
  auto_save: ["↻", "Auto-save"],
  auto_save_missed: ["!", "Auto-save skipped"],
  interest: ["%", "Interest"],
  spend: ["🛒", "Spent"],
  round_up: ["◔", "Round-up"],
  pot_closed: ["✕", "Pot closed"],
};

function txRow(t, inPot) {
  const [icon, label] = KIND[t.kind] || ["•", t.kind];
  const amount = t.pot_delta !== 0 ? t.pot_delta : t.wallet_delta;
  const missed = t.kind === "auto_save_missed";
  const title = t.kind === "spend" ? esc(t.note) : esc(label);
  const sub = [t.at.slice(11, 16), !inPot && t.pot_name ? t.pot_name : "", t.kind === "spend" ? "Demo spend" : ""].filter(Boolean).join(" · ");
  return `<div class="row"><div class="dot" style="background:var(--soft);font-size:17px">${icon}</div>
    <div class="mid"><div class="t">${title}</div><div class="s">${esc(sub)}</div></div>
    <div class="r ${missed ? "muted" : amount > 0 ? "pos" : ""}">${missed ? "—" : money(amount, { plus: true })}</div></div>`;
}

function txList(txns, inPot) {
  if (!txns.length) return `<p class="footnote">Nothing here yet.</p>`;
  const sorted = [...txns].sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : b.id - a.id));
  let html = "", day = "";
  for (const t of sorted) {
    const d = t.at.slice(0, 10);
    if (d !== day) { html += `<div class="day">${dayLabel(d)}</div>`; day = d; }
    html += txRow(t, inPot);
  }
  return html;
}

function renderActivity() {
  $("#view-activity").innerHTML = txList(S.txns, false);
}

function renderPot() {
  const p = pot(openPot);
  if (!p) return closePage("#pot-page");
  const of = p.target > 0 ? `of ${money(p.target, { whole: true })}${p.target_date ? " by " + niceDate(p.target_date) : ""}` : "No target";
  $("#pot-page").innerHTML = `<div class="page-inner">
    <div class="page-nav">
      <button class="icon-btn" data-act="close-pot" aria-label="Back">‹</button>
      <span class="demo-pill">DEMO</span>
      <button class="icon-btn" data-act="pot-menu" data-id="${p.id}" aria-label="Pot options">⋯</button>
    </div>
    <div class="pot-hero">
      <div class="dot bg-${p.color}">${esc(p.emoji)}</div>
      <div class="name">${esc(p.name)}</div>
      <div class="balance">${bigMoney(p.balance)}</div>
      <div class="of">${esc(of)}</div>
      ${p.target > 0 ? `<div class="thin"><i class="fg-${p.color}" style="width:${p.plan.progress}%"></i></div>` : ""}
      <div class="plan">${esc(p.plan.summary)}</div>
      ${p.locked ? `<div class="lock">🔒 Locked until ${niceDate(p.locked_until)}</div>` : ""}
    </div>
    <div class="cta-row">
      <button class="btn primary" data-act="save-into" data-id="${p.id}">Save</button>
      <button class="btn light" data-act="take-out" data-id="${p.id}" ${p.locked || p.balance === 0 ? "disabled" : ""}>Take out</button>
    </div>
    ${txList(S.txns.filter((t) => t.pot_id === p.id), true)}
  </div>`;
}

function openPage(sel) { $(sel).classList.remove("hidden"); $(sel).scrollTop = 0; }
function closePage(sel) { $(sel).classList.add("hidden"); if (sel === "#pot-page") openPot = null; }
function openPotPage(id) { openPot = id; renderPot(); openPage("#pot-page"); }

// ---- number pad --------------------------------------------------------------
// opts: { title, button, sub(): text, choose: [pots] | null, pick: id, submit(amount, potId, errEl) }
let pad = null;

function openPad(opts) {
  pad = { ...opts, value: "" };
  drawPad();
  openPage("#pad");
}

function padText() {
  const [w, f] = pad.value.split(".");
  const whole = Number(w || "0").toLocaleString("en-US");
  return S.currency + whole + (f !== undefined ? "." + f : "");
}

function drawPad() {
  const choose = pad.choose
    ? `<div class="pad-choose"><select data-pad-pick>${pad.choose.map((p) => `<option value="${p.id}" ${p.id === pad.pick ? "selected" : ""}>${esc(p.emoji + "  " + p.name)}</option>`).join("")}</select></div>`
    : "";
  const keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", ".", "0", "⌫"];
  $("#pad").innerHTML = `<div class="page-inner">
    <div class="page-nav"><button class="icon-btn" data-act="close-pad" aria-label="Close">✕</button>
      <span class="pad-title">${esc(pad.title)}</span><span class="demo-pill">DEMO</span></div>
    <div class="pad-amount ${pad.value.length > 9 ? "small" : ""}">${esc(padText())}</div>
    <div class="pad-sub">${esc(pad.sub())}</div>
    ${choose}
    <div class="pad-err"></div>
    <div class="keys">${keys.map((k) => `<button data-key="${k}">${k}</button>`).join("")}</div>
    <button class="btn primary full" data-act="pad-go" ${pad.value && Number(pad.value) > 0 ? "" : "disabled"}>${esc(pad.button)}</button>
  </div>`;
}

function pressKey(k) {
  let v = pad.value;
  if (k === "⌫") v = v.slice(0, -1);
  else if (k === ".") { if (!v.includes(".")) v = (v || "0") + "."; }
  else {
    const [w, f] = v.split(".");
    if (f !== undefined && f.length >= 2) return;
    if (f === undefined && w.length >= 10) return;
    v = v === "0" ? k : v + k;
  }
  pad.value = v;
  drawPad();
}

async function padGo() {
  const err = $("#pad .pad-err");
  const ok = await pad.submit(pad.value, pad.pick, err);
  if (ok) closePage("#pad");
}

function saveInto(id) {
  openPad({
    title: "Save",
    button: "Save",
    choose: S.pots,
    pick: id ?? S.pots[0].id,
    sub: () => `From wallet · ${money(S.wallet)}`,
    submit: (amount, potId, err) => act("deposit", { id: potId, amount }, err),
  });
}
function takeOut(id) {
  openPad({
    title: "Take out",
    button: "Move to wallet",
    choose: null,
    pick: id,
    sub: () => `In ${pot(id).name} · ${money(pot(id).balance)}`,
    submit: (amount, potId, err) => act("withdraw", { id: potId, amount }, err),
  });
}
function addMoney() {
  openPad({
    title: "Add demo money",
    button: "Add to wallet",
    choose: null,
    sub: () => "Pretend money. Nothing real is charged.",
    submit: (amount, _, err) => act("top_up", { amount }, err),
  });
}
function spend() {
  const rp = pot(S.roundup.pot_id);
  openPad({
    title: "Pretend spend",
    button: "Spend (demo)",
    choose: null,
    sub: () => (rp ? `Spare change goes to ${rp.name}` : `From wallet · ${money(S.wallet)}`),
    submit: (amount, _, err) => act("spend", { amount, merchant: "Demo purchase" }, err),
  });
}

// ---- sheets (short forms and menus) ---------------------------------------
function openSheet(html, onSubmit) {
  const sheet = $("#sheet");
  sheet.innerHTML = `<div class="grab"></div><form novalidate>${html}<div class="err"></div></form>`;
  sheet.classList.remove("hidden");
  $("#sheet-backdrop").classList.remove("hidden");
  const form = sheet.querySelector("form");
  const err = sheet.querySelector(".err");
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    err.textContent = "";
    if (!onSubmit) return;
    const btn = form.querySelector("button[type=submit]");
    if (btn) btn.disabled = true;
    const ok = await onSubmit(form, err);
    if (btn) btn.disabled = false;
    if (ok) closeSheet();
  });
  return form;
}
function closeSheet() {
  $("#sheet").classList.add("hidden");
  $("#sheet-backdrop").classList.add("hidden");
}
const val = (form, name) => (form.elements[name] ? form.elements[name].value.trim() : "");
const menuRow = (act, title, sub, id = "") =>
  `<button type="button" class="row" data-act="${act}" ${id !== "" ? `data-id="${id}"` : ""}><div class="mid"><div class="t">${title}</div>${sub ? `<div class="s">${sub}</div>` : ""}</div><div class="r muted">›</div></button>`;

const EMOJIS = ["🐷", "☔", "💻", "✈️", "🏠", "🚗", "🎓", "💍", "🎁", "📱", "🩺", "🌱"];
const COLORS = ["mint", "sky", "sun", "rose", "grape", "slate"];

function potSheet(id) {
  const p = id ? pot(id) : null;
  const emoji = p ? p.emoji : "🐷";
  const color = p ? p.color : "mint";
  const extras = p && (p.target_date || p.rate_bps || p.locked);
  openSheet(`<h3>${p ? "Edit pot" : "New pot"}</h3>
    <div class="field"><input name="name" maxlength="40" placeholder="What are you saving for?" value="${p ? esc(p.name) : ""}"></div>
    <div class="field"><div class="emojis">${EMOJIS.map((e) => `<button type="button" data-emoji="${e}" class="${e === emoji ? "on" : ""}">${e}</button>`).join("")}</div>
      <input type="hidden" name="emoji" value="${esc(emoji)}"></div>
    <div class="field"><div class="colors">${COLORS.map((c) => `<button type="button" data-color="${c}" class="fg-${c} ${c === color ? "on" : ""}" aria-label="${c}"></button>`).join("")}</div>
      <input type="hidden" name="color" value="${color}"></div>
    <div class="field"><label>Target (optional)</label><input name="target" inputmode="decimal" placeholder="${esc(S.currency)}0" value="${p && p.target ? major(p.target) : ""}"></div>
    <button type="button" class="more-toggle ${extras ? "hidden" : ""}" data-act="more-options">More options ›</button>
    <div class="extras ${extras ? "" : "hidden"}">
      <div class="two">
        <div class="field"><label>Target date</label><input name="target_date" type="date" min="${addDays(S.today, 1)}" value="${p && p.target_date ? p.target_date : ""}"></div>
        <div class="field"><label>Demo interest %</label><input name="rate" inputmode="decimal" placeholder="0" value="${p && p.rate_bps ? p.rate_bps / 100 : ""}"></div>
      </div>
      <div class="field"><label>Lock until (no taking out before this day)</label><input name="locked_until" type="date" min="${p && p.locked ? p.locked_until : addDays(S.today, 1)}" value="${p && p.locked ? p.locked_until : ""}"></div>
    </div>
    <button class="btn primary full" type="submit">${p ? "Save changes" : "Create pot"}</button>`,
  async (f, err) => {
    const args = {
      name: val(f, "name"), emoji: val(f, "emoji"), color: val(f, "color"), target: val(f, "target"),
      target_date: val(f, "target_date"), rate: val(f, "rate"), locked_until: val(f, "locked_until"),
    };
    if (p) return act("update_pot", { ...args, id: p.id }, err);
    const before = new Set(S.pots.map((x) => x.id));
    const ok = await act("create_pot", args, err);
    const made = ok && S.pots.find((x) => !before.has(x.id));
    if (made) setTimeout(() => openPotPage(made.id), 0);
    return ok;
  });
}

function potMenu(id) {
  const p = pot(id);
  const auto = p.autosave ? `${money(p.autosave.amount)} ${p.autosave.every}, next ${niceDate(p.autosave.next_on)}` : "Off";
  const isRound = S.roundup.pot_id === p.id;
  openSheet(`<h3>${esc(p.emoji + " " + p.name)}</h3><div class="menu">
    ${menuRow("autosave", "Auto-save", esc(auto), id)}
    ${menuRow("toggle-roundup", isRound ? "Stop round-ups here" : "Send round-ups here", "Spare change from pretend spends", id)}
    ${menuRow("edit-pot", "Edit pot", p.rate_bps ? `Demo interest ${p.rate_bps / 100}% · earned ${money(p.interest_earned)}` : "Name, target, date, interest, lock", id)}
    ${menuRow("close-pot-confirm", `<span style="color:var(--bad)">Close pot</span>`, p.locked ? "Locked pots can't be closed yet" : "Money goes back to your wallet", id)}
  </div>`, null);
}

function autosaveSheet(id) {
  const p = pot(id);
  const every = p.autosave ? p.autosave.every : "weekly";
  openSheet(`<h3>Auto-save</h3><p class="hint">Moves demo money from your wallet into ${esc(p.name)}. If the wallet is short, that day is skipped.</p>
    <div class="field"><input name="amount" inputmode="decimal" placeholder="${esc(S.currency)}0" value="${p.autosave ? major(p.autosave.amount) : ""}"></div>
    <div class="field"><div class="seg">${["daily", "weekly", "monthly"].map((e) => `<button type="button" data-every="${e}" class="${e === every ? "on" : ""}">${e[0].toUpperCase() + e.slice(1)}</button>`).join("")}</div>
      <input type="hidden" name="every" value="${every}"></div>
    <div class="field"><label>Starting</label><input type="date" name="start" min="${S.today}" value="${S.today}"></div>
    <button class="btn primary full" type="submit">Turn on</button>
    ${p.autosave ? `<p style="text-align:center;margin:8px 0 0"><button type="button" class="link" style="color:var(--bad)" data-act="autosave-off" data-id="${id}">Turn off</button></p>` : ""}`,
  (f, err) => act("set_autosave", { id, amount: val(f, "amount"), every: val(f, "every"), start: val(f, "start") }, err));
}

function settingsSheet() {
  const rp = pot(S.roundup.pot_id);
  openSheet(`<h3>Settings</h3><div class="menu">
    ${menuRow("add-money", "Add demo money", `Wallet ${money(S.wallet)}`)}
    ${menuRow("spend", "Pretend card spend", "Try round-ups")}
    ${menuRow("roundup", "Round-ups", rp ? esc(`To ${rp.name}, up to the next ${money(S.roundup.to)}`) : "Off")}
    ${menuRow("currency", "Currency symbol", esc(S.currency))}
    ${window.PennyUpdates && window.PennyUpdates.available ? menuRow("check-updates", "Check for updates", esc(updatesLabel())) : ""}
    ${menuRow("sample", "Load sample pots", "")}
    ${menuRow("export", "Export data", "JSON")}
    ${menuRow("reset", `<span style="color:var(--bad)">Reset demo</span>`, "Start again with welcome money")}
  </div>
  <p class="note">Penny Pots is a practice app. Every balance is pretend. It isn't connected to any bank, card or payment service and keeps its data only on this device.</p>`, null);
}

function roundupSheet() {
  openSheet(`<h3>Round-ups</h3><p class="hint">Each pretend spend is rounded up and the spare change is saved.</p>
    <div class="field"><label>Save into</label><select name="id"><option value="">Off</option>
      ${S.pots.map((p) => `<option value="${p.id}" ${p.id === S.roundup.pot_id ? "selected" : ""}>${esc(p.emoji + " " + p.name)}</option>`).join("")}</select></div>
    <div class="field"><label>Round up to the next</label><select name="to">
      ${[10, 50, 100, 500, 1000].map((v) => `<option value="${v}" ${v * 100 === S.roundup.to ? "selected" : ""}>${money(v * 100)}</option>`).join("")}</select></div>
    <button class="btn primary full" type="submit">Save</button>`,
  (f, err) => act("set_roundup", { id: val(f, "id") ? Number(val(f, "id")) : null, to: val(f, "to") }, err));
}

function currencySheet() {
  openSheet(`<h3>Currency symbol</h3><p class="hint">Only changes how amounts look.</p>
    <div class="field"><input name="symbol" maxlength="4" value="${esc(S.currency)}"></div>
    <div class="emojis" style="margin-bottom:16px">${["₦", "$", "€", "£", "R"].map((c) => `<button type="button" data-sym="${c}">${c}</button>`).join("")}</div>
    <button class="btn primary full" type="submit">Save</button>`,
  (f, err) => act("set_currency", { symbol: val(f, "symbol") }, err));
}

function confirmSheet(title, text, button, onYes) {
  openSheet(`<h3>${esc(title)}</h3><p class="hint">${esc(text)}</p>
    <div class="cta-row" style="margin:0"><button type="button" class="btn light" data-act="sheet-cancel">Cancel</button>
    <button type="submit" class="btn danger">${esc(button)}</button></div>`, onYes);
}

function updatesLabel() {
  const U = window.PennyUpdates;
  if (U.pending) return "Update ready, tap to load it";
  return U.version ? `Screens updated ${niceDate(new Date(U.version * 1000).toISOString())}` : "Built-in screens";
}

async function checkUpdates() {
  const U = window.PennyUpdates;
  if (U.pending) return location.reload();
  toast("Checking for updates…");
  try {
    const r = await U.check();
    if (r.updated) {
      toast("Update downloaded. Loading it now");
      setTimeout(() => location.reload(), 900);
    } else if (r.needs_new_app) {
      toast("The newest update needs a newer version of the app", true);
    } else {
      toast("You're up to date");
    }
  } catch (e) {
    toast(String(e), true);
  }
}

async function exportData() {
  try {
    const text = JSON.stringify(await call("export"), null, 2);
    if (!window.__TAURI__) {
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
      a.download = "penny-pots-demo.json";
      a.click();
    }
    openSheet(`<h3>Your demo data</h3><textarea class="export" readonly>${esc(text)}</textarea>
      <button type="button" class="btn light full" data-act="copy-export">Copy</button>`, null);
  } catch (e) {
    toast(String(e), true);
  }
}

// ---- one click handler for everything ------------------------------------
document.addEventListener("click", async (e) => {
  const key = e.target.closest("[data-key]");
  if (key) return pressKey(key.dataset.key);
  for (const [attr, field] of [["emoji", "emoji"], ["color", "color"], ["every", "every"], ["sym", "symbol"]]) {
    const b = e.target.closest(`[data-${attr}]`);
    if (b) {
      b.parentElement.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
      $(`#sheet input[name=${field}]`).value = b.dataset[attr];
      return;
    }
  }
  const tab = e.target.closest("[data-tab]");
  if (tab) {
    document.querySelectorAll(".tabs button").forEach((b) => b.classList.toggle("active", b === tab));
    document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === "view-" + tab.dataset.tab));
    window.scrollTo(0, 0);
    return;
  }
  const el = e.target.closest("[data-act]");
  if (!el) return;
  const id = el.dataset.id ? Number(el.dataset.id) : null;
  const fromSheet = !!el.closest("#sheet");
  if (fromSheet && !["more-options", "copy-export"].includes(el.dataset.act)) closeSheet();
  switch (el.dataset.act) {
    case "open-pot": return openPotPage(id);
    case "close-pot": return closePage("#pot-page");
    case "pot-menu": return potMenu(id);
    case "new-pot": return potSheet(null);
    case "edit-pot": return potSheet(id);
    case "more-options": el.classList.add("hidden"); return $("#sheet .extras").classList.remove("hidden");
    case "save": return saveInto(null);
    case "save-into": return saveInto(id);
    case "take-out": return takeOut(id);
    case "add-money": return addMoney();
    case "spend": return spend();
    case "close-pad": return closePage("#pad");
    case "pad-go": return padGo();
    case "autosave": return autosaveSheet(id);
    case "autosave-off": return act("set_autosave", { id, on: false });
    case "toggle-roundup":
      return act("set_roundup", { id: S.roundup.pot_id === id ? null : id, to: String(S.roundup.to / 100) });
    case "settings": return settingsSheet();
    case "roundup": return roundupSheet();
    case "currency": return currencySheet();
    case "check-updates": return checkUpdates();
    case "sample": return act("seed_sample", {});
    case "export": return exportData();
    case "copy-export":
      try { await navigator.clipboard.writeText($("#sheet textarea").value); toast("Copied"); } catch { $("#sheet textarea").select(); }
      return;
    case "sheet-cancel": return;
    case "close-pot-confirm": {
      const p = pot(id);
      return confirmSheet(`Close ${p.name}?`, p.balance ? `${money(p.balance)} goes back to your wallet.` : "The pot is empty.", "Close pot",
        async (f, err) => { const ok = await act("delete_pot", { id }, err); if (ok) closePage("#pot-page"); return ok; });
    }
    case "reset":
      return confirmSheet("Reset the demo?", "All pots and history are deleted, and the wallet starts again with welcome money.", "Reset",
        (f, err) => act("reset", {}, err));
  }
});

document.addEventListener("change", (e) => {
  if (e.target.matches("[data-pad-pick]")) { pad.pick = Number(e.target.value); }
});
$("#sheet-backdrop").addEventListener("click", closeSheet);
document.addEventListener("keydown", (e) => {
  const padOpen = !$("#pad").classList.contains("hidden");
  if (padOpen && /^[0-9.]$/.test(e.key)) return pressKey(e.key);
  if (padOpen && e.key === "Backspace") return pressKey("⌫");
  if (padOpen && e.key === "Enter") return padGo();
  if (e.key === "Escape") {
    if (!$("#sheet").classList.contains("hidden")) closeSheet();
    else if (padOpen) closePage("#pad");
    else if (openPot !== null) closePage("#pot-page");
  }
});

// Pick up auto-saves and interest when the app comes back to the front.
document.addEventListener("visibilitychange", () => { if (!document.hidden) act("state", {}); });

(async function start() {
  try {
    S = await call("state");
    render();
    window.__pennyReady = true; // boot.js waits for this before trusting an update
  } catch (e) {
    document.body.innerHTML = `<p style="padding:20px">Couldn't start: ${esc(e)}</p>`;
  }
})();
