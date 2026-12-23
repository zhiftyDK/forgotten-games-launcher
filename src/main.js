const $ = (id) => document.getElementById(id);
const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
const modes = () => document.querySelectorAll('input[name="fullscreen"]');

let games = [];
let discs = new Map(); // game id -> inserted disc
let installed = new Map(); // game id -> path of the installed .exe
let current = null; // game shown on the game page
let busy = null; // { id, label } while installing or playing
let message = "";

const fileName = (path) => path.split(/[\\/]/).pop();

// A game's settings: the user's choices, or else the defaults in games.json.
function loadFixes(game) {
  const saved = JSON.parse(localStorage.getItem(`fixes:${game.id}`) || "{}");
  return {
    safeDiscLoader: "safeDiscLoader" in game.fixes && (saved.safeDiscLoader ?? game.fixes.safeDiscLoader),
    // Games without a "fullscreen" entry always run as they are.
    fullscreen: game.fullscreen ? (saved.fullscreen ?? game.fullscreen) : "native",
  };
}

function saveFix(name, value) {
  const fixes = { ...loadFixes(current), [name]: value };
  localStorage.setItem(`fixes:${current.id}`, JSON.stringify(fixes));
  showHint();
}

// The hint can be one text, or one text per fullscreen mode.
function showHint() {
  const hint = current.launchHint;
  const text = typeof hint === "string" ? hint : hint?.[loadFixes(current).fullscreen];
  $("hint").textContent = text ?? "";
  $("hint").hidden = !text;
}

async function findInstalled(game) {
  let path = null;
  for (const release of game.releases) {
    path = await invoke("find_installed", {
      saved: localStorage.getItem(`exe:${game.id}`),
      exeName: fileName(release.exe),
    });
    if (path) break;
  }
  if (path) {
    installed.set(game.id, path);
    localStorage.setItem(`exe:${game.id}`, path);
  } else {
    installed.delete(game.id);
  }
}

// Checks which supported games are on this computer and redraws the lists.
async function refreshInstalled() {
  for (const game of games) await findInstalled(game);
  render();
  update();
}

function tile(game, note) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "tile";
  const img = document.createElement("img");
  img.src = game.cover;
  img.alt = "";
  const name = document.createElement("span");
  name.textContent = game.title;
  const art = document.createElement("div");
  art.className = "art";
  art.append(img);
  if (note) {
    const badge = document.createElement("small");
    badge.textContent = note;
    art.append(badge);
  }
  button.append(art, name);
  button.addEventListener("click", () => show(game));
  return button;
}

function navButton(game) {
  const button = document.createElement("button");
  button.type = "button";
  const img = document.createElement("img");
  img.src = game.cover;
  img.alt = "";
  const name = document.createElement("span");
  name.textContent = game.title;
  button.append(img, name);
  button.title = game.title;
  button.classList.toggle("in-drive", discs.has(game.id));
  button.dataset.id = game.id;
  button.addEventListener("click", () => show(game));
  return button;
}

// The top of the library: the inserted disc, or a prompt to insert one.
function renderBanner(game) {
  $("inserted").hidden = !game;
  $("nodisc").hidden = Boolean(game);
  if (!game) return;
  $("banner-cover").src = game.cover;
  $("banner-title").textContent = game.title;
  $("banner-note").textContent = !discs.get(game.id).known
    ? "This disc version has not been tested."
    : installed.has(game.id) ? "Installed and ready to play." : "Not installed yet.";
  $("banner-open").textContent = installed.has(game.id) ? "Play" : "Install";
  $("banner-open").disabled = busy !== null;
  $("banner-open").onclick = () => {
    show(game);
    onAction();
  };
}

function render() {
  const inserted = games.filter((game) => discs.has(game.id));
  renderBanner(inserted[0]);
  $("grid").replaceChildren(
    ...games.map((game) =>
      tile(game, discs.has(game.id) ? "In drive" : installed.has(game.id) ? "Installed" : ""),
    ),
  );

  // Inserted discs that are not installed yet sit above the Installed list.
  $("nav-discs").replaceChildren(...inserted.filter((g) => !installed.has(g.id)).map(navButton));
  // In the Installed list, the game whose disc is inserted comes first.
  const owned = games
    .filter((game) => installed.has(game.id))
    .sort((a, b) => discs.has(b.id) - discs.has(a.id));
  $("installed").hidden = owned.length === 0;
  $("nav-installed").replaceChildren(...owned.map(navButton));
  markCurrent();
}

function markCurrent() {
  for (const button of $("drawer").querySelectorAll("#nav button")) {
    const active = current ? button.dataset.id === current.id : button === $("home");
    button.toggleAttribute("aria-current", active);
    if (active) button.setAttribute("aria-current", "page");
  }
}

function update() {
  if (!current) return;
  const disc = discs.get(current.id);
  const isInstalled = installed.has(current.id);
  const working = busy?.id === current.id;

  $("action").hidden = !disc && !working;
  $("action").textContent = working ? busy.label : isInstalled ? "Play" : "Install";
  $("action").disabled = busy !== null;
  $("locate").hidden = isInstalled || busy !== null;
  $("uninstall").hidden = !isInstalled;
  $("uninstall").disabled = busy !== null;
  $("status").textContent =
    message ||
    (disc
      ? disc.known ? "" : "This disc version has not been tested."
      : isInstalled ? "Installed. Insert the disc to play." : "Insert the game disc to install or play.");
  $("safeDiscLoader").disabled = working;
  for (const radio of modes()) radio.disabled = working;
}

function show(game) {
  current = game;
  message = "";
  $("title").textContent = game.title;
  $("cover").src = game.cover;
  $("cover").alt = game.title;
  showHint();
  const fixes = loadFixes(game);
  $("safeDiscLoader").checked = fixes.safeDiscLoader;
  $("safeDiscLoader").parentElement.hidden = !("safeDiscLoader" in game.fixes);
  for (const radio of modes()) radio.checked = radio.value === fixes.fullscreen;
  $("fullscreen").hidden = !game.fullscreen;
  $("settings").hidden = !game.fullscreen && Object.keys(game.fixes).length === 0;
  $("library").hidden = true;
  $("game").hidden = false;
  markCurrent();
  update();
  // It may have been installed or removed outside the launcher.
  findInstalled(game).then(() => {
    render();
    update();
  });
}

function showLibrary() {
  current = null;
  $("game").hidden = true;
  $("library").hidden = false;
  markCurrent();
}

// Runs one install or play at a time and reports errors on the game's page.
async function run(game, label, task) {
  busy = { id: game.id, label };
  message = "";
  render();
  update();
  try {
    await task();
  } catch (error) {
    if (current === game) message = String(error);
  }
  busy = null;
  render();
  update();
}

function onAction() {
  const game = current;
  const disc = discs.get(game.id);
  if (installed.has(game.id)) {
    run(game, "Running…", async () => {
      await findInstalled(game); // it may have been uninstalled
      if (!installed.has(game.id)) throw "The game is no longer installed.";
      await invoke("play_game", { path: installed.get(game.id), fixes: loadFixes(game) });
    });
  } else {
    run(game, "Installing…", async () => {
      await invoke("install_game", { path: disc.root + game.releases[disc.release].installer });
      await findInstalled(game);
      if (!installed.has(game.id)) throw "The installed game was not found. Use “Locate it” below.";
    });
  }
}

async function locate() {
  const game = current;
  const path = await invoke("pick_game_exe");
  if (!path) return;
  localStorage.setItem(`exe:${game.id}`, path);
  await findInstalled(game);
  message = "";
  render();
  update();
}

function uninstall() {
  const game = current;
  const path = installed.get(game.id);
  run(game, "Uninstalling…", async () => {
    if (!(await invoke("uninstall_game", { path }))) return;
    // Some uninstallers keep working after they report that they are done.
    for (let attempt = 0; attempt < 10; attempt++) {
      await findInstalled(game);
      if (installed.get(game.id) !== path) break;
      await new Promise((resolve) => setTimeout(resolve, 2000));
    }
    lastCheck = 0; // check again when the user returns to the launcher
    if (installed.get(game.id) !== path) await invoke("clean_up", { path });
  });
}

// Looks for supported discs every few seconds.
async function scan() {
  try {
    const found = await invoke("detect_discs", {
      games: games.map(({ id, releases }) => ({ id, releases })),
    });
    const next = new Map(found.map((disc) => [disc.id, disc]));
    if (JSON.stringify([...next]) !== JSON.stringify([...discs])) {
      discs = next;
      for (const game of games.filter((g) => discs.has(g.id))) await findInstalled(game);
      message = "";
      render();
      update();
    }
  } catch (error) {
    $("error").textContent = `Could not check for discs: ${error}`;
    $("error").hidden = false;
  }
  setTimeout(scan, 3000);
}

function setDrawer(open) {
  document.body.classList.toggle("drawer-closed", !open);
  $("menu").setAttribute("aria-expanded", String(open));
  localStorage.setItem("drawer", open ? "open" : "closed");
}

async function start() {
  setDrawer(localStorage.getItem("drawer") !== "closed");
  markCurrent();
  try {
    const response = await fetch("games.json");
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    games = await response.json();
  } catch (error) {
    $("error").textContent = `Could not load games.json: ${error.message}`;
    $("error").hidden = false;
    return;
  }
  render();
  await refreshInstalled();
  scan();
}

$("menu").addEventListener("click", () => setDrawer(document.body.classList.contains("drawer-closed")));
$("home").addEventListener("click", showLibrary);
$("website").addEventListener("click", () =>
  window.__TAURI__.opener?.openUrl("https://zhiftydk.github.io/ForgottenGames/"),
);
$("back").addEventListener("click", showLibrary);
$("action").addEventListener("click", onAction);
$("locate").addEventListener("click", locate);
$("uninstall").addEventListener("click", uninstall);
$("safeDiscLoader").addEventListener("change", (e) => saveFix("safeDiscLoader", e.target.checked));
for (const radio of modes()) {
  radio.addEventListener("change", () => saveFix("fullscreen", radio.value));
}
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") showLibrary();
});

// Coming back to the launcher: a game may have been installed or removed.
let lastCheck = Date.now();
window.addEventListener("focus", () => {
  if (busy || Date.now() - lastCheck < 30000) return;
  lastCheck = Date.now();
  refreshInstalled();
});

start();
