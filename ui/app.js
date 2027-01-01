"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (q) => document.querySelector(q);
const $$ = (q) => [...document.querySelectorAll(q)];
const WINDOWS = navigator.userAgent.includes("Windows"), LINUX = navigator.userAgent.includes("Linux");

const FOILS = {
  Rainbow: { colors: ["#ff5fa0", "#ffb84d", "#f4f36a", "#5df2a0", "#4fc3ff", "#a878ff"], shift: 10, wave: 52, swirl: 46, angle: 58, shine: 60, glitter: 45, edge: 26 },
  "Oil slick": { colors: ["#6a2bd9", "#1fa3c9", "#2fd19a", "#d8c23a", "#e0569a", "#3b49d6"], shift: 35, wave: 38, swirl: 78, angle: 30, shine: 28, glitter: 10, edge: 22 },
  Pearl: { colors: ["#ffd9ec", "#d8e8ff", "#fff6cf", "#d2fbea", "#e6d9ff"], shift: 0, wave: 60, swirl: 50, angle: 60, shine: 62, glitter: 30, edge: 22 },
  "Gold leaf": { colors: ["#fff1b0", "#e9b949", "#b8791a", "#ffd97a", "#fff8dc", "#d99a2b"], shift: 20, wave: 44, swirl: 52, angle: 64, shine: 55, glitter: 60, edge: 20 },
  Chrome: { colors: ["#f7f9fb", "#9aa6b3", "#e3e8ee", "#717d8a", "#ffffff", "#b9c4cf"], shift: 0, wave: 40, swirl: 62, angle: 52, shine: 75, glitter: 12, edge: 20 },
  Sunset: { colors: ["#ff7a59", "#ffc15e", "#ff5f93", "#c65bff", "#ff9a6b"], shift: 15, wave: 58, swirl: 40, angle: 80, shine: 50, glitter: 50, edge: 24 },
  Volt: { colors: ["#c6f432", "#f4ff7d", "#7df5b2", "#5fe3e6", "#b6f03a"], shift: 0, wave: 50, swirl: 55, angle: 58, shine: 62, glitter: 45, edge: 36 },
};
const PLAIN = "Plain", NONE = "No border";
const LOOP = 8;

const look = { kind: "sticker", padding: 18, border: null, foil: { seed: 7, ...FOILS.Rainbow } };
const pads = { sticker: 18, foil: 18 };
let ready = false; // a picture is open
let move = true; // kept while a look that can't move is chosen
let able = true; // some desktops on Linux can't move stickers

const moving = () => able && look.kind === "foil" && move;
const fps = () => Number($("input[name=fps]:checked").value);

// ---------------------------------------------------------------- messages

let hush;
function say(text, long) {
  const t = $("#toast");
  t.textContent = text;
  t.classList.add("on");
  clearTimeout(hush);
  hush = setTimeout(() => t.classList.remove("on"), long ? 7000 : 3500);
}
const attempt = (f) => async (...a) => {
  try {
    return await f(...a);
  } catch (e) {
    say(typeof e === "string" ? e : e.message || "Something went wrong.", true);
  }
};

// ---------------------------------------------------------------- preview

async function paint(size, t) {
  const canvas = $("#big"), px = new Uint8ClampedArray(await invoke("preview", { look, size, t }));
  if (canvas.width !== size) canvas.width = canvas.height = size;
  canvas.getContext("2d").putImageData(new ImageData(px, size, size), 0, 0);
}

let dirty = false, last = 0, busy = false;
async function tick(now) {
  requestAnimationFrame(tick);
  if (!ready || busy || document.hidden) return;
  const live = moving();
  const due = live && now - last >= 1000 / fps() - 4;
  if (!dirty && !due) return;
  busy = true;
  dirty = false;
  last = now;
  try {
    // Matching the chosen speed means the preview moves exactly like the desktop will.
    const step = LOOP * fps();
    const t = live ? (Math.floor((now / 1000) * fps()) % step) / step : 0;
    // Sharper when it stands still, lighter when it moves.
    await paint(live ? 512 : 768, t);
  } catch (e) {
    say(String(e), true);
  }
  busy = false;
}
requestAnimationFrame(tick);

const changed = () => (dirty = true);

// ---------------------------------------------------------------- opening a picture

async function opened(info) {
  pads.sticker = 18;
  pads.foil = info.solid ? 48 : 18;
  look.padding = pads[look.kind] ?? 18;
  show();
  $("#busy").hidden = info.cut !== "whole";
  document.body.classList.remove("empty");
  ready = true;
  changed();
  slap();
}

const openPath = attempt(async (path, convert) => {
  if (convert) return openBlob(new Blob([await invoke("picture_bytes", { path })], { type: mime(path) }));
  await opened(await invoke("open_picture", { path }));
});
const mime = (p) => (/\.svg$/i.test(p) ? "image/svg+xml" : /\.avif$/i.test(p) ? "image/avif" : "image/heic");

async function openBlob(blob) {
  const url = URL.createObjectURL(blob);
  try {
    const im = new Image();
    im.src = url;
    await im.decode().catch(() => {
      throw "This picture can't be opened. Try a PNG or JPG.";
    });
    const w = im.naturalWidth || 1024, h = im.naturalHeight || 1024, k = 1024 / Math.max(w, h);
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(w * k));
    c.height = Math.max(1, Math.round(h * k));
    const g = c.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage(im, 0, 0, c.width, c.height);
    const png = await new Promise((done) => c.toBlob(done, "image/png"));
    await opened(await invoke("open_bytes", new Uint8Array(await png.arrayBuffer())));
  } finally {
    URL.revokeObjectURL(url);
  }
}

const choose = attempt(async () => {
  const path = await invoke("choose_picture");
  if (path) await take([path]);
});
$("#choose").onclick = $("#change").onclick = choose;
addEventListener("paste", attempt(async (e) => {
  const f = [...e.clipboardData.files].find((f) => f.type.startsWith("image/"));
  if (f) await openBlob(f);
}));

// ---------------------------------------------------------------- putting it on folders

function slap() {
  const c = $("#big");
  c.classList.remove("slap");
  void c.offsetWidth;
  c.classList.add("slap");
}

const put = attempt(async (folders) => {
  if (!folders.length) return;
  if (!ready) return say("Drop a picture first, then the folder.");
  const { done, moving: live, failed } = await invoke("put", { folders, look, fps: moving() ? fps() : null });
  if (done.length) slap();
  if (failed.length) say(`${failed[0][0]}: ${failed[0][1]}`, true);
  else if (moving() && !live) say("Done. It stays still here, because stickers only move on the desktop.", true);
  else say(done.length === 1 ? `Done. “${done[0]}” has its sticker.` : `Done. ${done.length} folders have their stickers.`);
  await list();
  // macOS asks its question a moment later. If the answer was no, say so here rather than leaving a still sticker.
  if (moving()) setTimeout(async () => {
    await list();
    if (!$("#blocked").hidden && !$("#list").open) $("#list").showModal();
  }, 2500);
});
$("#folders").onclick = attempt(async () => put(await invoke("choose_folders")));
$("#save").onclick = attempt(async () => {
  const name = await invoke("save_png", { look });
  if (name) say(`Saved as ${name}.`);
});

async function take(paths) {
  const { folders, picture, convert, other } = await invoke("sort_out", { paths });
  if (picture) await openPath(picture, convert);
  if (folders.length) await put(folders);
  if (!picture && !folders.length && other) say("That isn't a picture or a folder. Try a PNG or JPG.");
}

// ---------------------------------------------------------------- drag and drop

const cover = $("#drop");
listen("tauri://drag-enter", async ({ payload }) => {
  const { folders, picture } = await invoke("sort_out", { paths: payload.paths });
  cover.firstElementChild.textContent = picture
    ? "Let go to use this picture"
    : !folders.length ? "That isn't a picture or a folder"
    : !ready ? "Start with a picture, then drop your folder"
    : folders.length > 1 ? `Let go to put it on ${folders.length} folders` : "Let go to put it on this folder";
  cover.hidden = false;
});
listen("tauri://drag-leave", () => (cover.hidden = true));
listen("tauri://drag-drop", attempt(async ({ payload }) => {
  cover.hidden = true;
  await take(payload.paths);
}));

// Dropped on the app's icon, perhaps before this window existed.
const collect = attempt(async () => {
  const paths = await invoke("waiting");
  if (paths.length) await take(paths);
});

// ---------------------------------------------------------------- settings

// Makes every control match the chosen look.
function show() {
  const foil = look.kind === "foil";
  for (const e of $$("[data-for]")) e.hidden = !e.dataset.for.split(" ").includes(look.kind);
  $("#look-name").textContent = $("input[name=look]:checked").value;
  $("#move").hidden = !able;
  $("#still").hidden = able;
  $("#moving").checked = moving();
  $("#moving").disabled = !foil;
  $("#move").title = foil ? "Moves on your desktop. Inside open folders it stays still." : "Only the shiny looks can move.";
  $("#fps").hidden = !moving();
  $("#padding").value = look.padding;
  for (const s of $$("[data-foil]")) s.value = look.foil[s.dataset.foil];
  $$("input[type=range]").forEach(fill);
}
const fill = (s) => s.style.setProperty("--v", s.value / 100);

const swatch = (colors) => `conic-gradient(from 35deg, ${[...colors, colors[0]].join()})`;
for (const name of [PLAIN, ...Object.keys(FOILS), NONE]) {
  const l = document.createElement("label"), input = document.createElement("input"), dot = document.createElement("i");
  l.title = name;
  Object.assign(input, { type: "radio", name: "look", value: name, checked: name === PLAIN });
  input.setAttribute("aria-label", name);
  input.onchange = () => {
    look.kind = name === PLAIN ? "sticker" : name === NONE ? "original" : "foil";
    look.padding = pads[look.kind] ?? 18;
    if (FOILS[name]) look.foil = { seed: look.foil.seed, ...FOILS[name] };
    show();
    changed();
  };
  if (FOILS[name]) dot.style.background = swatch(FOILS[name].colors);
  else dot.className = name === PLAIN ? "white" : "none";
  l.append(input, dot);
  $("#looks").append(l);
}

$("#tune").onclick = () => {
  const open = document.body.classList.toggle("adjusting");
  $("#tune").setAttribute("aria-expanded", open);
};
$("#moving").onchange = (e) => {
  move = e.target.checked;
  show();
  changed();
};
$("#padding").oninput = (e) => {
  look.padding = pads[look.kind] = Number(e.target.value);
  fill(e.target);
  changed();
};
for (const s of $$("[data-foil]"))
  s.oninput = () => {
    look.foil[s.dataset.foil] = Number(s.value);
    fill(s);
    changed();
  };
for (const r of $$("input[name=border]"))
  r.onchange = () => {
    look.border = r.value === "own" ? $("#own").value : r.value || null;
    changed();
  };
$("#own").oninput = $("#own").onclick = (e) => {
  $("input[name=border][value=own]").checked = true;
  look.border = e.target.value;
  changed();
};
$("#shuffle").onclick = () => {
  look.foil.seed = Math.floor(Math.random() * 1e6);
  changed();
};
show();
// Room for the three buttons a Mac puts in the corner.
document.body.classList.toggle("mac", navigator.userAgent.includes("Mac"));

// Start with the look that was used last.
attempt(async () => {
  const last = await invoke("last_look");
  able = await invoke("can_move");
  show();
  if (!last || ready) return;
  Object.assign(look, last.look);
  move = look.kind !== "foil" || last.fps != null;
  const same = Object.keys(FOILS).find((n) => FOILS[n].colors.join() === look.foil.colors.join());
  const name = look.kind === "sticker" ? PLAIN : look.kind === "original" ? NONE : same ?? "Rainbow";
  $(`input[name=look][value="${name}"]`).checked = true;
  const speed = $(`input[name=fps][value="${last.fps}"]`);
  if (speed) speed.checked = true;
  const border = look.border == null ? "" : ["#ffffff", "#15171c"].includes(look.border) ? look.border : "own";
  $(`input[name=border][value="${border}"]`).checked = true;
  if (border === "own") $("#own").value = look.border;
  show();
})().then(() => listen("waiting", collect)).then(collect);

// ---------------------------------------------------------------- your folders

const button = (text, f) => {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = text;
  b.onclick = attempt(async () => {
    b.disabled = true;
    try {
      await f();
    } finally {
      b.disabled = false;
      await list();
    }
  });
  return b;
};

let urls = [];
const list = attempt(async () => {
  const s = await invoke("folders");
  if (s.mended) say(s.mended === 1 ? "A sticker had been wiped. It's back on." : `${s.mended} stickers had been wiped. They're back on.`, true);
  $("#open-list").hidden = !s.rows.length;
  $("#count").textContent = s.rows.length;
  $("#open-list").setAttribute("aria-label", `Your folders: ${s.rows.length}`);
  $("#blocked").hidden = !s.blocked;
  const live = s.rows.some((r) => r.fps);
  $("#login-row").hidden = !live;
  $("#login").checked = s.at_login && s.settled;
  $("#login").disabled = !s.settled;
  $("#login-note").textContent = s.settled ? "Starts quietly when you log in." : WINDOWS ? "Install Slapfold first." : LINUX ? "Move Slapfold out of the temporary folder first." : "Move Slapfold to your Applications folder first.";
  if (!s.rows.length && $("#list").open) $("#list").close();
  const old = urls;
  urls = [];
  const rows = await Promise.all(s.rows.map(async (r) => {
    const li = document.createElement("li"), im = new Image(), text = document.createElement("div"), acts = document.createElement("div");
    im.alt = "";
    const png = await invoke("thumb", { id: r.id }).catch(() => null);
    if (png) urls.push((im.src = URL.createObjectURL(new Blob([png], { type: "image/png" }))));
    const name = document.createElement("b"), more = document.createElement("small");
    name.textContent = r.name;
    more.textContent = r.state === "gone" ? "This folder was moved or deleted"
      : r.state === "lost" ? "Something removed this sticker"
      : `${r.place} · ${!r.fps ? "Still" : s.blocked ? "Waiting for permission to move" : `Moving, ${r.fps} fps`}`;
    text.append(name, more);
    acts.className = "acts";
    if (r.state === "lost") acts.append(button("Put back", () => invoke("put_back", { id: r.id })));
    if (r.state === "on") acts.append(button("Show", () => invoke("show_folder", { id: r.id })));
    acts.append(button(r.state === "gone" ? "Forget" : "Undo", () => invoke("undo", { id: r.id })));
    li.append(im, text, acts);
    return li;
  }));
  $("#rows").replaceChildren(...rows);
  old.forEach(URL.revokeObjectURL);
});
$("#open-list").onclick = async () => {
  await list();
  $("#list").showModal();
};
$("#close-list").onclick = () => $("#list").close();
$("#login").onchange = attempt(async (e) => {
  await invoke("at_login", { on: e.target.checked });
  await list();
});
$("#allow").onclick = attempt(() => invoke("open_permission"));
addEventListener("focus", list);
list();

// ---------------------------------------------------------------- newer versions

// Asked once, when the window opens. No connection and no news look the same: nothing shows up.
const news = $("#news"), newsText = $("#news-text"), update = $("#update");
const announce = (text, go) => {
  news.classList.remove("busy");
  news.style.removeProperty("--done");
  newsText.textContent = text;
  update.textContent = go;
  news.hidden = false;
};
invoke("newer").then((n) => n && announce(`Slapfold ${n.version} is ready.`, n.here ? "Update" : "Download"), () => {});
$("#later").onclick = () => (news.hidden = true);
update.onclick = async () => {
  // "Download" only opens a page, so there is nothing to wait for.
  const here = update.textContent !== "Download";
  if (here) {
    news.classList.add("busy");
    newsText.textContent = "Downloading the new version…";
  }
  await invoke("update").catch((e) => announce(String(e), here ? "Try again" : "Download"));
};
listen("update", ({ payload }) => {
  news.style.setProperty("--done", `${payload}%`);
  newsText.textContent = payload < 100 ? `Downloading the new version… ${payload}%` : "Putting it in place. Slapfold opens again in a moment.";
});
