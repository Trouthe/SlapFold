"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (q) => document.querySelector(q);
const $$ = (q) => [...document.querySelectorAll(q)];
const WINDOWS = navigator.userAgent.includes("Windows");
document.body.classList.toggle("windows", WINDOWS);

const FOILS = {
  Rainbow: { colors: ["#ff5fa0", "#ffb84d", "#f4f36a", "#5df2a0", "#4fc3ff", "#a878ff"], shift: 10, wave: 52, swirl: 46, angle: 58, shine: 60, glitter: 45, edge: 26 },
  "Oil slick": { colors: ["#6a2bd9", "#1fa3c9", "#2fd19a", "#d8c23a", "#e0569a", "#3b49d6"], shift: 35, wave: 38, swirl: 78, angle: 30, shine: 28, glitter: 10, edge: 22 },
  Pearl: { colors: ["#ffd9ec", "#d8e8ff", "#fff6cf", "#d2fbea", "#e6d9ff"], shift: 0, wave: 60, swirl: 50, angle: 60, shine: 62, glitter: 30, edge: 22 },
  "Gold leaf": { colors: ["#fff1b0", "#e9b949", "#b8791a", "#ffd97a", "#fff8dc", "#d99a2b"], shift: 20, wave: 44, swirl: 52, angle: 64, shine: 55, glitter: 60, edge: 20 },
  Chrome: { colors: ["#f7f9fb", "#9aa6b3", "#e3e8ee", "#717d8a", "#ffffff", "#b9c4cf"], shift: 0, wave: 40, swirl: 62, angle: 52, shine: 75, glitter: 12, edge: 20 },
  Sunset: { colors: ["#ff7a59", "#ffc15e", "#ff5f93", "#c65bff", "#ff9a6b"], shift: 15, wave: 58, swirl: 40, angle: 80, shine: 50, glitter: 50, edge: 24 },
  Volt: { colors: ["#c6f432", "#f4ff7d", "#7df5b2", "#5fe3e6", "#b6f03a"], shift: 0, wave: 50, swirl: 55, angle: 58, shine: 62, glitter: 45, edge: 36 },
};
const LOOP = 8;

const look = { kind: "sticker", padding: 18, border: null, foil: { seed: 7, ...FOILS.Rainbow } };
const pads = { sticker: 18, foil: 18 };
let ready = false; // a picture is open
let turn = 0; // goes up whenever a newer picture or setting makes older answers stale

const moving = () => look.kind === "foil" && $("#moving").checked;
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

async function paint(canvas, size, t = 0, as = look) {
  const mine = turn;
  const px = new Uint8ClampedArray(await invoke("preview", { look: as, size, t }));
  if (mine !== turn && canvas.id !== "big") return;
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
  const still = dirty;
  dirty = false;
  last = now;
  try {
    // Matching the chosen speed means the preview moves exactly like the desktop will.
    const step = LOOP * fps();
    const t = live ? (Math.floor((now / 1000) * fps()) % step) / step : 0;
    // Sharper when it stands still, lighter when it moves.
    await paint($("#big"), live ? 512 : 768, t);
    if (still) small();
  } catch (e) {
    say(String(e), true);
  }
  busy = false;
}
requestAnimationFrame(tick);

function small() {
  for (const c of $$(".sizes canvas")) {
    const n = c.dataset.size * 1.5;
    c.width = c.height = n;
    const g = c.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage($("#big"), 0, 0, n, n);
  }
}

function changed() {
  turn++;
  dirty = true;
}

async function thumbs() {
  for (const l of $$(".looks label")) {
    const kind = l.querySelector("input").value;
    await paint(l.querySelector("canvas"), 128, 0, { ...look, kind, padding: pads[kind] ?? 18 });
  }
}

// ---------------------------------------------------------------- opening a picture

async function opened(info) {
  pads.sticker = 18;
  pads.foil = info.solid ? 48 : 18;
  look.padding = pads[look.kind] ?? 18;
  $("#padding").value = look.padding;
  $("#busy").hidden = info.cut !== "whole";
  document.body.classList.remove("empty");
  ready = true;
  changed();
  slap();
  await thumbs();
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

function showFor() {
  for (const e of $$("[data-for]")) e.hidden = !e.dataset.for.split(" ").includes(look.kind);
  $("#fps").hidden = !$("#moving").checked;
}
for (const r of $$("input[name=kind]"))
  r.onchange = () => {
    look.kind = r.value;
    look.padding = pads[r.value] ?? 18;
    $("#padding").value = look.padding;
    showFor();
    changed();
  };
$("#padding").oninput = (e) => {
  look.padding = pads[look.kind] = Number(e.target.value);
  changed();
};
$("#moving").onchange = () => {
  showFor();
  changed();
};
for (const r of $$("input[name=border]"))
  r.onchange = () => {
    look.border = r.value === "own" ? $("#own").value : r.value || null;
    changed();
  };
$("#own").oninput = (e) => {
  $("input[name=border][value=own]").checked = true;
  look.border = e.target.value;
  changed();
};
for (const s of $$("[data-foil]"))
  s.oninput = () => {
    look.foil[s.dataset.foil] = Number(s.value);
    changed();
  };
$("#shuffle").onclick = () => {
  look.foil.seed = Math.floor(Math.random() * 1e6);
  changed();
};
function foilSliders() {
  for (const s of $$("[data-foil]")) s.value = look.foil[s.dataset.foil];
}
Object.entries(FOILS).forEach(([name, foil], i) => {
  const l = document.createElement("label");
  l.title = name;
  l.innerHTML = `<input type="radio" name="foil"><canvas width="64" height="64"></canvas>`;
  const input = l.firstElementChild;
  input.setAttribute("aria-label", name);
  input.checked = !i;
  input.onchange = () => {
    look.foil = { seed: look.foil.seed, ...foil };
    foilSliders();
    changed();
  };
  const g = l.lastElementChild.getContext("2d");
  const ramp = g.createConicGradient(0.6, 32, 32);
  [...foil.colors, foil.colors[0]].forEach((c, i, all) => ramp.addColorStop(i / (all.length - 1), c));
  g.fillStyle = ramp;
  g.fillRect(0, 0, 64, 64);
  $("#presets").append(l);
});
foilSliders();
showFor();

// Start with the look that was used last.
attempt(async () => {
  const last = await invoke("last_look");
  if (!last || ready) return;
  Object.assign(look, last.look);
  $(`input[name=kind][value=${look.kind}]`).checked = true;
  $("#moving").checked = look.kind !== "foil" || last.fps != null;
  const speed = $(`input[name=fps][value="${last.fps}"]`);
  if (speed) speed.checked = true;
  const border = look.border == null ? "" : ["#ffffff", "#15171c"].includes(look.border) ? look.border : "own";
  $(`input[name=border][value="${border}"]`).checked = true;
  if (border === "own") $("#own").value = look.border;
  const same = Object.values(FOILS).findIndex((f) => f.colors.join() === look.foil.colors.join());
  if (same >= 0) $$("input[name=foil]")[same].checked = true;
  foilSliders();
  showFor();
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
  $("#open-list").hidden = !s.rows.length;
  $("#count").textContent = s.rows.length;
  $("#blocked").hidden = !s.blocked;
  const live = s.rows.some((r) => r.fps);
  $("#login-row").hidden = !live;
  $("#login").checked = s.at_login && s.settled;
  $("#login").disabled = !s.settled;
  $("#login-note").textContent = s.settled ? "Starts quietly when you log in." : WINDOWS ? "Install Slapfold first." : "Move Slapfold to your Applications folder first.";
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
