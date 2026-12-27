const $ = (id) => document.getElementById(id);
const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
const modes = () => document.querySelectorAll('input[name="fullscreen"]');
const newFixes = () => ({
  safeDiscLoader: false,
  fullscreen: "native",
  size: "auto",
  keepAspect: true,
  skipPopup: "auto",
  log: false,
});
let resolutions = ["640x480", "800x600", "1024x768"];
let runtimeMissing = false;

let games = [];
let discs = [];
let current = null;
let draft = null;
let busy = null;
let message = "";
const onPc = new Map();
const failed = new Map();

const discOf = (game) => discs.find((d) => d.id === game.disc);
const gameOf = (disc) => games.find((g) => g.disc === disc.id);
const fileName = (path) => path.split(/[\\/]/).pop();

function showError(text) {
  $("error").textContent = text;
  $("error").hidden = !text;
}

async function reload() {
  games = await invoke("list_games");
  games.sort((a, b) => a.title.localeCompare(b.title));
  if (current) current = games.find((g) => g.id === current.id) ?? null;
  render();
}

function picture(url) {
  const img = document.createElement("img");
  img.src = url || "logo.svg";
  img.alt = "";
  img.classList.toggle("noart", !url);
  return img;
}

function setPicture(img, url) {
  img.src = url || "logo.svg";
  img.classList.toggle("noart", !url);
}

function tile(game) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "tile";
  const art = document.createElement("div");
  art.className = "art";
  art.append(picture(game.coverUrl));
  const note = discOf(game) ? "In drive" : game.installed ? "" : "Not installed";
  if (note) {
    const badge = document.createElement("small");
    badge.textContent = note;
    art.append(badge);
  }
  const name = document.createElement("span");
  name.textContent = game.title;
  button.append(art, name);
  button.addEventListener("click", () => show(game));
  return button;
}

function navButton(title, cover, inDrive, onClick) {
  const button = document.createElement("button");
  button.type = "button";
  button.title = title;
  const name = document.createElement("span");
  name.textContent = title;
  button.append(picture(cover), name);
  button.classList.toggle("in-drive", inDrive);
  button.addEventListener("click", onClick);
  return button;
}

async function lookFor(disc) {
  if (onPc.has(disc.id)) return;
  onPc.set(disc.id, "searching");
  let found = { candidates: [], uninstall: null };
  try {
    found = await invoke("find_game", { root: disc.root, label: disc.label });
  } catch (error) {
    showError(`Could not look for the game on this computer: ${error}`);
  }
  onPc.set(disc.id, found);
  render();
}

function renderBanner() {
  const disc = discs.find(gameOf) ?? discs[0];
  $("inserted").hidden = !disc;
  $("nodisc").hidden = Boolean(disc);
  if (!disc) return;

  const game = gameOf(disc);
  const installed = Boolean(game?.installed);
  if (!installed) lookFor(disc);
  const found = onPc.get(disc.id);
  const searching = !installed && found === "searching";
  const existing = installed || searching ? null : found?.candidates[0];
  const working = busy?.id === disc.id || Boolean(game && busy?.id === game.id);

  setPicture($("banner-cover"), game?.coverUrl);
  $("banner-title").textContent = game?.title ?? existing?.name ?? (disc.label || "Unnamed disc");
  const problem = installed ? undefined : failed.get(disc.id);
  $("banner-note").textContent = installed
    ? "Installed and ready to play."
    : searching
      ? "Checking if it is already installed…"
      : problem
        ? problem
        : existing
          ? "Already installed on this computer."
          : disc.installer
            ? "Not installed."
            : "Not installed. No installer was found, so choose it yourself.";
  $("banner-open").textContent = working
    ? busy.label
    : installed ? "Play"
    : searching ? "Checking…"
    : existing ? "Add to library"
    : disc.installer ? "Install" : "Choose installer";
  $("banner-open").disabled = busy !== null || searching;
  $("banner-open").onclick = () => {
    if (installed) {
      show(game);
      play();
    } else if (existing) {
      const next = draftFor(disc, game);
      applyFound(next, found);
      edit(next);
    } else if (disc.installer) install(disc, disc.installer);
    else chooseInstaller(disc);
  };
  const idle = !installed && !searching && busy === null;
  $("banner-installer").hidden = !idle || !disc.installer || !(problem || existing);
  $("banner-installer").textContent = problem ? "Choose another installer" : "Install from disc instead";
  $("banner-installer").onclick = () =>
    problem ? chooseInstaller(disc) : install(disc, disc.installer);
  $("banner-add").hidden = !idle || Boolean(existing);
  $("banner-add").onclick = () => edit(draftFor(disc, game));
}

function render() {
  renderBanner();
  $("grid").replaceChildren(...games.map(tile));
  $("nogames").hidden = games.length > 0;

  $("nav-discs").replaceChildren(
    ...discs
      .filter((d) => !gameOf(d)?.installed)
      .map((d) => navButton(d.label || "Unnamed disc", null, true, showLibrary)),
  );
  const owned = games.filter((g) => g.installed).sort((a, b) => Boolean(discOf(b)) - Boolean(discOf(a)));
  $("installed").hidden = owned.length === 0;
  $("nav-installed").replaceChildren(
    ...owned.map((game) => {
      const button = navButton(game.title, game.coverUrl, Boolean(discOf(game)), () => show(game));
      button.dataset.id = game.id;
      return button;
    }),
  );
  markCurrent();
  update();
}

function markCurrent() {
  for (const button of document.querySelectorAll("#nav button")) {
    const active = current ? button.dataset.id === current.id : button === $("home") && !draft;
    if (active) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
}

function page(name) {
  for (const id of ["library", "game", "editor"]) $(id).hidden = id !== name;
  $("content").scrollTop = 0;
}

function showSettings(container, fixes) {
  $(container).append($("settings"));
  $("safeDiscLoader").checked = fixes.safeDiscLoader;
  const mode = fixes.fullscreen === "native" ? "native" : "patch";
  for (const radio of modes()) radio.checked = radio.value === mode;
  const size = fixes.size ?? "auto";
  const sizes = ["auto", ...resolutions];
  if (!sizes.includes(size)) sizes.push(size);
  $("size").replaceChildren(
    ...sizes.map((s) => new Option(s === "auto" ? "Auto" : s.replace("x", " × "), s, false, s === size)),
  );
  $("keepAspect").checked = fixes.keepAspect ?? true;
  $("skipPopup").value = fixes.skipPopup ?? "auto";
  $("log").checked = Boolean(fixes.log);
  expandPatch(false);
  enablePatch();
  checkRuntime();
}

// only matters when the copy protection fix is on
function showRuntime() {
  $("runtime").hidden = !(runtimeMissing && $("safeDiscLoader").checked);
}

async function checkRuntime() {
  showRuntime();
  try {
    runtimeMissing = await invoke("missing_vc_runtime");
  } catch {
    runtimeMissing = false;
  }
  showRuntime();
}

function expandPatch(open) {
  $("patch-settings").hidden = !open;
  $("patch-toggle").setAttribute("aria-expanded", String(open));
}

// the settings only do something when the patch is picked
function enablePatch() {
  const off = readFixes().fullscreen !== "patch";
  for (const control of $("patch-settings").querySelectorAll("input, select")) control.disabled = off;
  $("patch-settings").classList.toggle("off", off);
}

const readFixes = () => ({
  safeDiscLoader: $("safeDiscLoader").checked,
  fullscreen: [...modes()].find((r) => r.checked)?.value ?? "native",
  size: $("size").value,
  keepAspect: $("keepAspect").checked,
  skipPopup: $("skipPopup").value,
  log: $("log").checked,
});

function update() {
  if (!current) return;
  const disc = discOf(current);
  const working = busy?.id === current.id;
  const needsDisc = Boolean(current.disc) && !disc;

  setPicture($("cover"), current.coverUrl);
  $("cover").alt = current.title;
  $("title").textContent = current.title;
  $("action").textContent = working
    ? busy.label
    : current.installed ? "Play" : "Install";
  $("action").hidden = !working && (needsDisc || (!current.installed && !disc?.installer));
  $("action").disabled = busy !== null;
  $("uninstall").hidden = !current.installed;
  $("edit").disabled = $("uninstall").disabled = $("remove").disabled = busy !== null;
  $("status").textContent =
    message ||
    (needsDisc
      ? current.installed ? "Installed. Insert the disc to play." : "Insert the disc to install."
      : "");
  // some games run fine without their disc
  if (needsDisc && current.installed && !working) {
    const anyway = document.createElement("button");
    anyway.type = "button";
    anyway.className = "link";
    anyway.textContent = "Start anyway";
    anyway.disabled = busy !== null;
    anyway.addEventListener("click", play);
    $("status").append(" ", anyway);
  }
}

function show(game) {
  resetRemove();
  current = game;
  draft = null;
  message = "";
  showSettings("game-settings", game.fixes);
  page("game");
  markCurrent();
  update();
}

function showLibrary() {
  current = null;
  draft = null;
  page("library");
  markCurrent();
}

async function run(id, label, task) {
  if (busy) return;
  busy = { id, label };
  message = "";
  showError("");
  render();
  try {
    await task();
  } catch (error) {
    if (current) message = String(error);
    else showError(String(error));
  }
  busy = null;
  render();
}

function play() {
  const game = current;
  run(game.id, "Running…", () => invoke("play_game", { id: game.id }));
}

function draftFor(disc, game) {
  return {
    id: game?.id ?? null,
    title: game?.title ?? disc?.label ?? "",
    exe: game?.exe ?? "",
    disc: disc?.id ?? game?.disc ?? null,
    uninstall: game?.uninstall ?? null,
    fixes: game?.fixes ?? newFixes(),
    coverUrl: game?.coverUrl ?? null,
    candidates: [],
    installed: false,
  };
}

function install(disc, installer) {
  const game = gameOf(disc);
  run(game?.id ?? disc.id, "Installing…", async () => {
    failed.delete(disc.id);
    let found;
    try {
      found = await invoke("install_game", { path: installer, root: disc.root, label: disc.label });
    } catch (error) {
      failed.set(disc.id, String(error));
    }
    if (found && !found.candidates.length) {
      failed.set(disc.id, "The game was not found after installing.");
    }
    if (failed.has(disc.id)) {
      showLibrary();
      return;
    }
    const next = draftFor(disc, game);
    next.installed = true;
    applyFound(next, found);
    edit(next);
  });
}

async function chooseInstaller(disc) {
  const path = await invoke("pick_exe", { folder: disc.root });
  if (path) install(disc, path);
}

function applyFound(target, found) {
  target.candidates = found.candidates;
  target.uninstall = found.uninstall ?? target.uninstall;
  const first = found.candidates[0];
  if (!first) return;
  target.exe = first.exe;
  if (!target.id) target.title = first.name;
}

function showExe() {
  $("exe").value = draft.exe;
  const others = draft.candidates.filter((c) => c.exe !== draft.exe);
  $("others").hidden = others.length === 0;
  $("others").textContent = `Not the right file? ${others.length} other ${others.length === 1 ? "match" : "matches"}`;
  if (!others.length) $("candidates").hidden = true;
  $("others").setAttribute("aria-expanded", String(!$("candidates").hidden));
  $("candidates").replaceChildren(
    ...others.map((candidate) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = candidate.exe;
      button.addEventListener("click", () => {
        draft.exe = candidate.exe;
        $("candidates").hidden = true;
        showExe();
      });
      return button;
    }),
  );
  $("rescan").hidden = !discOf(draft) || (!draft.installed && Boolean(draft.exe));
  $("editor-note").textContent = draft.exe
    ? "Check that the name and file are right, then pick a cover."
    : "The game was not found automatically. Check again when the installer is done, or choose the file.";
}

function edit(next) {
  draft = next;
  current = null;
  $("editor-title").textContent = next.id ? "Edit game" : "Add game";
  next.firstName = next.title;
  $("name").value = next.title;
  $("candidates").hidden = true;
  $("form-error").hidden = true;
  showExe();
  showSettings("editor-settings", next.fixes);
  page("editor");
  markCurrent();
  searchCovers();
}

let results = [];
let searchNumber = 0;
let searchTimer;

function coverButton(src, selected, onClick) {
  const button = document.createElement("button");
  button.type = "button";
  button.setAttribute("aria-pressed", String(selected));
  if (src) {
    const img = picture(src);
    img.referrerPolicy = "no-referrer";
    img.addEventListener("error", () => button.remove());
    button.append(img);
    button.setAttribute("aria-label", "Cover");
  } else {
    button.textContent = "Choose file…";
  }
  button.addEventListener("click", onClick);
  return button;
}

function drawCovers() {
  const choose = (cover, preview) => {
    draft.cover = cover;
    draft.preview = preview;
    for (const b of $("covers").children) b.setAttribute("aria-pressed", "false");
  };
  const row = [];
  if (draft.coverUrl) {
    row.push(coverButton(draft.coverUrl, !draft.cover, () => {
      choose(null);
      drawCovers();
    }));
  }
  if (draft.cover?.kind === "file") row.push(coverButton(draft.preview, true, () => {}));
  for (const found of results) {
    const button = coverButton(found.thumb, draft.cover?.full === found.full, () => {
      choose({ kind: "web", ...found });
      button.setAttribute("aria-pressed", "true");
    });
    row.push(button);
  }
  row.push(coverButton(null, false, async () => {
    const target = draft;
    const file = await invoke("pick_cover");
    if (!file || draft !== target) return;
    choose({ kind: "file", path: file.path }, file.preview);
    drawCovers();
  }));
  $("covers").replaceChildren(...row);
}

async function searchCovers() {
  const number = ++searchNumber;
  const target = draft;
  const name = $("name").value.trim();
  results = [];
  if (target.cover?.kind === "web") target.cover = null;
  drawCovers();
  $("covers-status").textContent = name ? "Searching for covers…" : "";
  if (!name) return;
  let found = [];
  let problem = "";
  try {
    found = await invoke("search_covers", { name });
    if (!found.length) problem = "No covers were found. Try another name or choose a file.";
  } catch (error) {
    problem = `Could not search for covers: ${error}`;
  }
  if (number !== searchNumber || draft !== target) return;
  results = found;
  if (found.length && !target.coverUrl && !target.cover) target.cover = { kind: "web", ...found[0] };
  $("covers-status").textContent = problem;
  drawCovers();
}

async function save(event) {
  event.preventDefault();
  const target = draft;
  $("save").disabled = true;
  $("form-error").hidden = true;
  try {
    const id = await invoke("save_game", {
      entry: {
        id: target.id,
        title: $("name").value,
        exe: target.exe,
        disc: target.disc,
        uninstall: target.uninstall,
        fixes: readFixes(),
        cover: target.cover ?? null,
      },
    });
    await reload();
    show(games.find((g) => g.id === id));
  } catch (error) {
    $("form-error").textContent = String(error);
    $("form-error").hidden = false;
  }
  $("save").disabled = false;
}

function leaveEditor() {
  const game = games.find((g) => g.id === draft?.id);
  if (game) show(game);
  else showLibrary();
}

function uninstall() {
  const game = current;
  run(game.id, "Uninstalling…", async () => {
    const gone = await invoke("uninstall_game", { id: game.id });
    onPc.clear();
    await reload();
    if (gone) showLibrary();
  });
}

// click twice to confirm
let removeTimer;
async function remove() {
  if ($("remove").dataset.sure !== "yes") {
    $("remove").dataset.sure = "yes";
    $("remove").textContent = "Click again to remove (the game stays installed)";
    removeTimer = setTimeout(resetRemove, 4000);
    return;
  }
  resetRemove();
  await invoke("remove_game", { id: current.id });
  onPc.clear();
  showLibrary();
  await reload();
}

function resetRemove() {
  clearTimeout(removeTimer);
  delete $("remove").dataset.sure;
  $("remove").textContent = "Remove from library";
}

async function scan() {
  try {
    const found = await invoke("detect_discs");
    if (JSON.stringify(found) !== JSON.stringify(discs)) {
      discs = found;
      for (const id of onPc.keys()) {
        if (!discs.some((d) => d.id === id)) onPc.delete(id);
      }
      for (const id of failed.keys()) {
        if (!discs.some((d) => d.id === id)) failed.delete(id);
      }
      message = "";
      render();
    }
  } catch (error) {
    showError(`Could not check for discs: ${error}`);
  }
  setTimeout(scan, 3000);
}

async function start() {
  try {
    await reload();
  } catch (error) {
    showError(String(error));
  }
  try {
    const found = await invoke("list_resolutions");
    if (found?.length) resolutions = found;
  } catch {
    // the short list will do
  }
  markCurrent();
  scan();
}

$("home").addEventListener("click", showLibrary);
$("back").addEventListener("click", showLibrary);
$("website").addEventListener("click", () =>
  window.__TAURI__.opener?.openUrl("https://zhiftydk.github.io/ForgottenGames/"),
);
$("action").addEventListener("click", () => {
  if (current.installed) return play();
  const disc = discOf(current);
  install(disc, disc.installer);
});
$("edit").addEventListener("click", () => edit(draftFor(discOf(current), current)));
$("uninstall").addEventListener("click", uninstall);
$("remove").addEventListener("click", remove);
$("cancel").addEventListener("click", leaveEditor);
$("form").addEventListener("submit", save);
$("name").addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(searchCovers, 800);
});
$("browse").addEventListener("click", async () => {
  const target = draft;
  const path = await invoke("pick_exe", { folder: null });
  if (!path || draft !== target) return;
  target.exe = path;
  target.uninstall = null;
  if (!$("name").value.trim()) {
    $("name").value = fileName(path).replace(/\.exe$/i, "");
    searchCovers();
  }
  showExe();
});
$("others").addEventListener("click", () => {
  $("candidates").hidden = !$("candidates").hidden;
  showExe();
});
$("rescan").addEventListener("click", async () => {
  const target = draft;
  const disc = discOf(target);
  let found = await invoke("detect_install");
  if (!found.candidates.length) found = await invoke("find_game", { root: disc.root, label: disc.label });
  if (draft !== target) return;
  const name = $("name").value;
  applyFound(target, found);
  const first = found.candidates[0];
  if (first && !target.id && name === target.firstName) $("name").value = first.name;
  showExe();
  searchCovers();
});
async function saveFixes() {
  if (!current) return;
  current.fixes = readFixes();
  await invoke("set_fixes", { id: current.id, fixes: current.fixes });
}
$("safeDiscLoader").addEventListener("change", () => {
  saveFixes();
  checkRuntime();
});
$("runtime-download").addEventListener("click", () =>
  window.__TAURI__.opener?.openUrl("https://aka.ms/vc14/vc_redist.x86.exe"),
);
// they might have just installed it
window.addEventListener("focus", checkRuntime);
for (const radio of modes()) {
  radio.addEventListener("change", () => {
    enablePatch();
    saveFixes();
  });
}
for (const id of ["size", "keepAspect", "skipPopup", "log"]) $(id).addEventListener("change", saveFixes);
$("patch-toggle").addEventListener("click", () => expandPatch($("patch-settings").hidden));

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (draft) leaveEditor();
  else showLibrary();
});

window.addEventListener("focus", () => {
  if (!busy && !draft) reload().catch((error) => showError(String(error)));
});

start();
