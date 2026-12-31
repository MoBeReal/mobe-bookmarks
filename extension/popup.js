// The save window that opens from the toolbar button.

const HOST = "com.mobe.bookmarks";
const $ = (id) => document.getElementById(id);

let tab = null; // the page being saved
let info = null; // folders, tags and the saved bookmark, from the app
let existing = null; // the bookmark, if this page is already saved
let chosen = []; // tag names
let activeSuggestion = -1;
let mode = "page"; // or "note"

/** Why this window was opened: { search }, { note, quote }, or nothing in particular. */
const openedFor = chrome.runtime.sendMessage({ type: "opened" }).then((answer) => answer || {}, () => ({}));

function ask(message) {
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage(HOST, message, (answer) => {
        const err = chrome.runtime.lastError;
        if (err) resolve({ ok: false, error: err.message, notConnected: true });
        else resolve(answer || { ok: false, error: "MoBe Bookmarks didn't answer." });
      });
    } catch (e) {
      resolve({ ok: false, error: String(e), notConnected: true });
    }
  });
}

function show(id) {
  for (const s of document.querySelectorAll(".state")) s.hidden = s.id !== id;
  // The choice between page and note, while there is one.
  $("modes").hidden = !(info && info.ok && ["form", "note-form", "problem"].includes(id));
}

function problem(title, text, { setup = false, detail = "" } = {}) {
  // Nothing can be saved until the app is connected.
  if (setup) for (const b of document.querySelectorAll(".all-tabs-btn")) b.hidden = true;
  $("problem-title").textContent = title;
  $("problem-text").textContent = text;
  $("setup-steps").hidden = !setup;
  $("problem-detail").textContent = detail;
  show("problem");
  // On a page that can't be saved, searching is what is left to do.
  if (!setup) searchBox.focus();
}

async function start() {
  const purpose = await openedFor;
  if (purpose.search) {
    searchFirst = true;
    searchBox.focus();
  }
  // ?tab=<id> picks the page (used when this window is opened as a normal tab for testing).
  const wanted = new URLSearchParams(location.search).get("tab");
  try {
    tab = wanted ? await chrome.tabs.get(Number(wanted)) : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
  } catch {
    tab = null;
  }
  await offerAllTabs();
  let selected;
  [info, selected] = await Promise.all([
    ask({ cmd: "info", url: (isWebPage() && tab.url) || "", title: (tab && tab.title) || "" }),
    selectedText(purpose.quote || ""),
  ]);
  if (!info.ok) {
    if (info.notConnected) {
      problem("Connect MoBe Bookmarks first", "The extension saves pages through the MoBe Bookmarks app.", {
        setup: true,
        detail: info.error,
      });
    } else {
      problem("Something went wrong", info.error);
    }
    return;
  }
  if (isWebPage()) fill();
  await fillNote(selected);
  setMode(purpose.note ? "note" : "page");
}

const isWebPage = () => Boolean(tab) && /^https?:\/\//i.test(tab.url || "");

/** Shows the form for the page, or the one for a note. */
function setMode(wanted) {
  mode = wanted;
  $("mode-page").setAttribute("aria-pressed", String(mode === "page"));
  $("mode-note").setAttribute("aria-pressed", String(mode === "note"));
  if (mode === "page" && !isWebPage()) {
    problem("This page can\u2019t be saved", "Only web pages (addresses starting with http or https) can be bookmarked. You can still write a note.");
    return;
  }
  show(mode === "note" ? "note-form" : "form");
  // Not while searching, or when this window was opened to search.
  if (searchFirst || searchBox.value) return;
  const field = mode === "note" ? $("note-text") : $("title");
  field.focus();
  field.setSelectionRange(field.value.length, field.value.length);
}
for (const m of ["page", "note"]) {
  $(`mode-${m}`).addEventListener("click", () => {
    searchFirst = false;
    setMode(m);
  });
}

// ---- the form ----------------------------------------------------------------

function fill() {
  existing = info.bookmark;

  const icon = $("site-icon");
  icon.src = tab.favIconUrl || "icons/icon32.png";
  icon.onerror = () => {
    icon.onerror = null;
    icon.src = "icons/icon32.png";
  };

  if (existing) {
    $("heading").textContent = "Edit bookmark";
    const added = new Date(existing.added_at * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
    $("subheading").textContent = `\u2713 Saved in ${existing.folder} \u00b7 ${added}`;
    $("subheading").classList.add("saved");
    $("save").textContent = "Save changes";
    $("remove").hidden = false;
  } else {
    $("subheading").textContent = new URL(tab.url).hostname.replace(/^www\./, "");
  }

  $("title").value = existing ? existing.title : tab.title || "";
  $("url").textContent = existing ? existing.url : info.address || tab.url;
  $("url").title = $("url").textContent;

  const select = $("folder");
  select.add(new Option("Unsorted", ""));
  for (const f of info.folders) {
    const option = new Option("\u2003".repeat(f.depth) + f.name, String(f.id));
    option.title = f.path;
    select.add(option);
  }
  const folder = existing ? existing.folder_id : info.last_folder;
  select.value = folder == null ? "" : String(folder);

  chosen = existing ? [...existing.tags] : [];
  drawChips();

  if (existing && existing.notes) openNotes();
  $("notes").value = existing ? existing.notes : "";
  $("read-later").checked = Boolean(existing && existing.read_later);
  pageCollections = new CollectionPicker("page-collections", (existing && existing.collections) || []);
}

function openNotes() {
  $("notes-row").hidden = false;
  $("notes-btn").hidden = true;
}

$("notes-btn").addEventListener("click", () => {
  openNotes();
  $("notes").focus();
});

// New folder: created inside the folder chosen above (or at the top level for Unsorted).
function updateNewFolderHint() {
  const option = $("folder").selectedOptions[0];
  $("new-folder-where").textContent =
    option && option.value ? `Inside ${option.title}` : "At the top level, next to your other folders";
}
$("new-folder-btn").addEventListener("click", () => {
  const row = $("new-folder-row");
  row.hidden = !row.hidden;
  $("new-folder-btn").textContent = row.hidden ? "+ New folder" : "Cancel new folder";
  if (!row.hidden) {
    updateNewFolderHint();
    $("new-folder").focus();
  }
});
$("folder").addEventListener("change", updateNewFolderHint);

// ---- tags ----------------------------------------------------------------------

const dark = () => matchMedia("(prefers-color-scheme: dark)").matches;

function tagStyle(name) {
  const known = info.tags.find((t) => t.name.toLowerCase() === name.toLowerCase());
  // New tags get the colour the app will give them.
  const newOnes = chosen.filter((n) => !info.tags.some((t) => t.name.toLowerCase() === n.toLowerCase()));
  const index = known ? known.color : (info.tags.length + Math.max(0, newOnes.indexOf(name))) % 8;
  const styles = info.tag_styles[dark() ? "dark" : "light"];
  const [bg, fg] = styles[index % styles.length];
  return `background:${bg};color:${fg}`;
}

/** Tags used for other pages of this website, or named in the title. */
function drawSuggested() {
  const free = (info.suggested || []).filter((n) => !chosen.some((c) => c.toLowerCase() === n.toLowerCase()));
  const box = $("suggested");
  box.replaceChildren(...free.map((name) => {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "chip";
    chip.style.cssText = tagStyle(name);
    chip.textContent = `+ ${name}`;
    chip.addEventListener("click", () => addTag(name));
    return chip;
  }));
  box.hidden = free.length === 0;
}

function drawChips() {
  drawSuggested();
  const box = $("tags");
  for (const chip of box.querySelectorAll(".chip")) chip.remove();
  const input = $("tag-input");
  chosen.forEach((name, i) => {
    const chip = document.createElement("span");
    chip.className = "chip";
    chip.style.cssText = tagStyle(name);
    chip.textContent = name;
    const x = document.createElement("button");
    x.type = "button";
    x.textContent = "\u00d7";
    x.title = `Remove \u201c${name}\u201d`;
    x.addEventListener("click", () => {
      chosen.splice(i, 1);
      drawChips();
      input.focus();
    });
    chip.append(x);
    box.insertBefore(chip, input);
  });
  input.placeholder = chosen.length ? "" : "Add a tag";
}

function addTag(name) {
  name = name.trim().replace(/,+$/, "").trim();
  if (!name) return;
  const known = info.tags.find((t) => t.name.toLowerCase() === name.toLowerCase());
  if (known) name = known.name;
  if (!chosen.some((n) => n.toLowerCase() === name.toLowerCase())) chosen.push(name);
  $("tag-input").value = "";
  drawChips();
  suggest();
}

/** Matching tags under the field: the ones starting with the text first. */
function suggestions() {
  const text = $("tag-input").value.trim().toLowerCase();
  const free = info.tags.filter((t) => !chosen.some((n) => n.toLowerCase() === t.name.toLowerCase()));
  const starts = free.filter((t) => t.name.toLowerCase().startsWith(text));
  const contains = free.filter((t) => !t.name.toLowerCase().startsWith(text) && t.name.toLowerCase().includes(text));
  const list = [...starts, ...contains].slice(0, 10).map((t) => ({ name: t.name, isNew: false }));
  const typed = $("tag-input").value.trim();
  if (typed && !info.tags.some((t) => t.name.toLowerCase() === typed.toLowerCase()) && !chosen.some((n) => n.toLowerCase() === typed.toLowerCase())) {
    list.push({ name: typed, isNew: true });
  }
  return list;
}

function suggest() {
  const box = $("suggestions");
  const list = document.activeElement === $("tag-input") ? suggestions() : [];
  box.replaceChildren();
  activeSuggestion = Math.min(activeSuggestion, list.length - 1);
  list.forEach((s, i) => {
    const chip = document.createElement("span");
    chip.className = "chip" + (s.isNew ? " new" : "") + (i === activeSuggestion ? " active" : "");
    if (!s.isNew) chip.style.cssText = tagStyle(s.name);
    chip.textContent = s.isNew ? `+ New tag \u201c${s.name}\u201d` : s.name;
    // mousedown, so the field keeps the focus
    chip.addEventListener("mousedown", (e) => {
      e.preventDefault();
      addTag(s.name);
    });
    box.append(chip);
  });
  box.hidden = list.length === 0;
  return list;
}

const tagInput = $("tag-input");
tagInput.addEventListener("focus", () => suggest());
tagInput.addEventListener("blur", () => {
  activeSuggestion = -1;
  $("suggestions").hidden = true;
});
tagInput.addEventListener("input", () => {
  activeSuggestion = tagInput.value.trim() ? 0 : -1;
  if (tagInput.value.endsWith(",")) addTag(tagInput.value);
  else suggest();
});
tagInput.addEventListener("keydown", (e) => {
  const list = suggestions();
  if (e.key === "Enter" && !e.ctrlKey) {
    if (activeSuggestion >= 0 && list[activeSuggestion]) {
      e.preventDefault();
      addTag(list[activeSuggestion].name);
    } else if (tagInput.value.trim()) {
      e.preventDefault();
      addTag(tagInput.value);
    }
    // An empty field: Enter saves, as everywhere else in the form.
  } else if (e.key === "Backspace" && !tagInput.value && chosen.length) {
    chosen.pop();
    drawChips();
    suggest();
  } else if ((e.key === "ArrowDown" || e.key === "ArrowRight") && list.length && (e.key === "ArrowDown" || !tagInput.value || tagInput.selectionStart === tagInput.value.length)) {
    e.preventDefault();
    activeSuggestion = (activeSuggestion + 1) % list.length;
    suggest();
  } else if ((e.key === "ArrowUp" || e.key === "ArrowLeft") && activeSuggestion >= 0 && (e.key === "ArrowUp" || !tagInput.value)) {
    e.preventDefault();
    activeSuggestion -= 1;
    suggest();
  } else if (e.key === "Escape" && !$("suggestions").hidden) {
    // First Escape only closes the suggestions, not the whole window.
    e.preventDefault();
    e.stopPropagation();
    activeSuggestion = -1;
    $("suggestions").hidden = true;
  }
});
$("tags").addEventListener("click", (e) => {
  if (e.target === $("tags")) tagInput.focus();
});

// ---- collections -------------------------------------------------------------------

/** Chips for the chosen collections, and a menu to add others or name a new one. */
class CollectionPicker {
  constructor(id, chosen) {
    const box = $(id);
    this.known = info.collections; // missing if the helper is older than this extension
    this.chosen = [...chosen];
    this.chips = box.querySelector(".chips");
    this.select = box.querySelector("select");
    this.name = box.querySelector(".new-collection");
    box.hidden = !this.known;
    if (!this.known) return;
    this.select.addEventListener("change", () => {
      const isNew = this.select.value === "new";
      this.name.hidden = !isNew;
      if (isNew) {
        this.name.focus();
        return;
      }
      if (this.select.value) this.chosen.push(Number(this.select.value));
      this.draw();
    });
    this.draw();
  }

  draw() {
    const styles = info.tag_styles[dark() ? "dark" : "light"];
    const picked = this.known.filter((c) => this.chosen.includes(c.id));
    this.chips.replaceChildren(...picked.map((c) => {
      const chip = document.createElement("span");
      chip.className = "chip";
      const [bg, fg] = styles[c.color % styles.length];
      chip.style.cssText = `background:${bg};color:${fg}`;
      chip.textContent = c.name;
      const x = document.createElement("button");
      x.type = "button";
      x.textContent = "\u00d7";
      x.title = `Take out of \u201c${c.name}\u201d`;
      x.addEventListener("click", () => {
        this.chosen = this.chosen.filter((id) => id !== c.id);
        this.draw();
        this.select.focus();
      });
      chip.append(x);
      return chip;
    }));
    const others = this.known.filter((c) => !this.chosen.includes(c.id));
    this.select.replaceChildren(
      new Option(picked.length ? "Add another\u2026" : "None", ""),
      ...others.map((c) => new Option(c.name, String(c.id))),
      new Option("+ New collection\u2026", "new"),
    );
    if (!this.name.hidden) this.select.value = "new";
  }

  /** What to send to the app. */
  answer() {
    if (!this.known) return {};
    return { collections: this.chosen, new_collection: this.name.hidden ? "" : this.name.value.trim() };
  }
}

let pageCollections = null;
let noteCollections = null;

// ---- a note, or selected text --------------------------------------------------------

let quote = "";

/** The text selected on the page. The right-click menu knows it too (`fromMenu`), but without its line breaks. */
async function selectedText(fromMenu) {
  const plain = (s) => s.replace(/\s+/g, " ").trim();
  let texts = [];
  if (isWebPage()) {
    try {
      const frames = await chrome.scripting.executeScript({
        target: { tabId: tab.id, allFrames: true },
        func: () => String(getSelection() || ""),
      });
      texts = frames.map((f) => (f.result || "").trim()).filter(Boolean);
    } catch {
      // Pages that extensions can't look into, such as the browser's web store.
    }
  }
  if (!fromMenu) return texts[0] || "";
  return texts.find((t) => plain(t) === plain(fromMenu)) || fromMenu.trim();
}

async function fillNote(selected) {
  quote = selected;
  $("mode-note").textContent = quote ? "Selected text" : "Note";
  noteCollections = new CollectionPicker("note-collections", info.note_collections || []);
  $("note-page-row").hidden = !isWebPage();
  $("note-page-row").title = isWebPage() ? tab.url : "";
  $("note-page").checked = Boolean(quote);
  // Clicking outside this window closes it: what was being written is still there next time.
  const { noteDraft } = await chrome.storage.session.get("noteDraft");
  $("note-text").value = noteDraft || "";
  drawQuote();
}

function drawQuote() {
  $("quote-row").hidden = !quote;
  $("quote").textContent = quote;
  $("note-label").textContent = quote ? "Your own words (optional)" : "Note";
  $("note-text").rows = quote ? 3 : 6;
  $("note-text").placeholder = quote ? "" : "What\u2019s on your mind?";
  $("note-save").textContent = quote ? "Save quote" : "Save note";
}

$("no-quote").addEventListener("click", () => {
  quote = "";
  $("note-page").checked = false;
  drawQuote();
  $("note-text").focus();
});
$("note-text").addEventListener("input", () => {
  $("note-error").hidden = true;
  chrome.storage.session.set({ noteDraft: $("note-text").value });
});
$("note-cancel").addEventListener("click", async () => {
  await chrome.storage.session.remove("noteDraft");
  window.close();
});

$("note-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const problemWith = (text) => {
    $("note-error").textContent = text;
    $("note-error").hidden = false;
    busy(false);
  };
  const text = $("note-text").value.trim();
  if (!text && !quote) return problemWith("Write something first.");
  busy(true);
  const withPage = isWebPage() && $("note-page").checked;
  const answer = await ask({
    cmd: "save_note",
    quote,
    text,
    page_title: withPage ? tab.title || "" : "",
    page_url: withPage ? tab.url : "",
    ...noteCollections.answer(),
  });
  if (!answer.ok) return problemWith(tooOld(answer) || answer.error);
  await chrome.storage.session.remove("noteDraft");
  showDone(quote ? "Quote saved" : "Note saved", inPlaces(["your notes", ...answer.collections]));
});

/** "In A, B and C" */
function inPlaces(names) {
  const last = names.pop();
  return `In ${names.length ? `${names.join(", ")} and ` : ""}${last}`;
}

/** What to say if the helper doesn't know a request yet. */
const tooOld = (answer) =>
  /^Unknown request/.test(answer.error) && "Open the MoBe Bookmarks app once, so it can update its helper, then try again.";

// ---- saving ----------------------------------------------------------------------

function busy(on) {
  for (const b of document.querySelectorAll("button")) b.disabled = on;
}

function fail(message) {
  $("error").textContent = message;
  $("error").hidden = false;
  busy(false);
}

function finished(title, text, isSaved) {
  chrome.runtime.sendMessage({ type: "changed", url: tab.url, saved: isSaved, tabId: tab.id }).catch(() => {});
  showDone(title, text);
}

function showDone(title, text) {
  $("done-text").textContent = title;
  $("done-sub").textContent = text;
  show("done");
  setTimeout(() => window.close(), 1200);
}

$("form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (tagInput.value.trim()) addTag(tagInput.value);
  busy(true);
  $("error").hidden = true;
  const folder = $("folder").value;
  const answer = await ask({
    cmd: "save",
    id: existing ? existing.id : null,
    url: existing ? existing.url : tab.url,
    title: $("title").value,
    folder_id: folder ? Number(folder) : null,
    new_folder: $("new-folder-row").hidden ? "" : $("new-folder").value.trim(),
    tags: chosen,
    notes: $("notes").value,
    read_later: $("read-later").checked,
    ...pageCollections.answer(),
  });
  if (!answer.ok) return fail(answer.error);
  const places = [answer.folder, ...(answer.collections || [])];
  if ($("read-later").checked) places.push("your reading list");
  finished(answer.updated ? "Changes saved" : "Saved", inPlaces(places), true);
});

$("remove").addEventListener("click", async () => {
  busy(true);
  const answer = await ask({ cmd: "trash", id: existing.id });
  if (!answer.ok) return fail(answer.error);
  finished("Moved to the Trash", "You can bring it back from the Trash in MoBe Bookmarks.", false);
});

$("cancel").addEventListener("click", () => window.close());

document.addEventListener("keydown", (e) => {
  // In the search box, Ctrl+Enter opens the result in the background instead.
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && e.target !== searchBox) {
    const form = [$("form"), $("note-form"), $("tabs-form")].find((f) => !f.hidden);
    if (form) {
      e.preventDefault();
      form.requestSubmit();
    }
  }
});

// ---- saving all tabs -------------------------------------------------------------

let windowTabs = []; // this window's web pages: { tab, saved, chosen }

/** Tabs to list: the ones in this Opera workspace, or in the whole window. */
function scopedTabs() {
  return $("scope").value === "workspace" ? windowTabs.filter((t) => t.tab.workspaceId === tab.workspaceId) : windowTabs;
}

/** Shows "Save all tabs…" when the window has more than one page to save. */
async function offerAllTabs() {
  if (!tab) return;
  const all = (await chrome.tabs.query({ windowId: tab.windowId })).filter((t) => /^https?:\/\//i.test(t.url || ""));
  windowTabs = all.map((t) => ({ tab: t, saved: false, chosen: true }));
  // Opera says which workspace each tab is in (other browsers don't have workspaces).
  const here = all.filter((t) => t.workspaceId === tab.workspaceId).length;
  const workspaces = tab.workspaceId !== undefined && here > 0 && here < all.length;
  if (workspaces) {
    $("scope").add(new Option(`This workspace (${here})`, "workspace"));
    $("scope").add(new Option(`The whole window (${all.length})`, "window"));
    $("scope-row").hidden = false;
  }
  for (const b of document.querySelectorAll(".all-tabs-btn")) {
    b.hidden = all.length < 2;
    b.textContent = workspaces ? "Save all tabs in this workspace\u2026" : `Save all ${all.length} tabs in this window\u2026`;
    b.addEventListener("click", openTabs);
  }
}

async function openTabs() {
  show("loading");
  const answer = await ask({ cmd: "tabs_info", urls: windowTabs.map((t) => t.tab.url) });
  if (!answer.ok) {
    if (answer.notConnected) {
      problem("Connect MoBe Bookmarks first", "The extension saves pages through the MoBe Bookmarks app.", {
        setup: true,
        detail: answer.error,
      });
    } else {
      problem("Something went wrong", answer.error);
    }
    return;
  }
  // Pages that are saved already start unticked.
  windowTabs.forEach((t, i) => {
    t.saved = Boolean(answer.saved[i]);
    t.chosen = !t.saved;
  });
  const parent = $("tabs-parent");
  parent.replaceChildren(new Option("Top level", ""));
  for (const f of answer.folders) {
    const option = new Option("\u2003".repeat(f.depth) + f.name, String(f.id));
    option.title = f.path;
    parent.add(option);
  }
  const date = new Date().toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
  $("tabs-folder").value = `${tab.workspaceName || "Tabs"}, ${date}`;
  drawTabs();
  show("tabs-form");
  $("tabs-folder").focus();
  $("tabs-folder").select();
}

function drawTabs() {
  const rows = scopedTabs().map((t) => {
    const row = document.createElement("label");
    row.className = "check";
    row.title = t.tab.url;
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = t.chosen;
    input.addEventListener("change", () => {
      t.chosen = input.checked;
      countTabs();
    });
    const box = document.createElement("span");
    box.className = "box";
    const icon = document.createElement("img");
    icon.alt = "";
    icon.src = t.tab.favIconUrl || "icons/icon16.png";
    icon.onerror = () => {
      icon.onerror = null;
      icon.src = "icons/icon16.png";
    };
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = t.tab.title || t.tab.url;
    row.append(input, box, icon, name);
    if (t.saved) {
      const pill = document.createElement("span");
      pill.className = "saved";
      pill.textContent = "Saved";
      row.append(pill);
    }
    return row;
  });
  $("tab-list").replaceChildren(...rows);
  countTabs();
}

function countTabs() {
  const tabs = scopedTabs();
  const n = tabs.filter((t) => t.chosen).length;
  const already = tabs.filter((t) => t.saved).length;
  $("tabs-sub").textContent = `${n} of ${tabs.length} chosen` + (already ? ` \u00b7 ${already} already saved` : "");
  $("tabs-save").textContent = n === 1 ? "Save 1 tab" : `Save ${n} tabs`;
  $("tabs-save").disabled = n === 0;
}

$("scope").addEventListener("change", drawTabs);
for (const [id, on] of [["tabs-all", true], ["tabs-none", false]]) {
  $(id).addEventListener("click", () => {
    for (const t of scopedTabs()) t.chosen = on;
    drawTabs();
  });
}
$("tabs-cancel").addEventListener("click", () => window.close());

$("tabs-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const picked = scopedTabs().filter((t) => t.chosen);
  if (!picked.length) return;
  busy(true);
  $("tabs-error").hidden = true;
  const parent = $("tabs-parent").value;
  const answer = await ask({
    cmd: "save_tabs",
    folder: $("tabs-folder").value,
    parent_id: parent ? Number(parent) : null,
    read_later: $("tabs-read-later").checked,
    tabs: picked.map((t) => ({ url: t.tab.url, title: t.tab.title || "" })),
  });
  if (!answer.ok) {
    $("tabs-error").textContent = answer.error;
    $("tabs-error").hidden = false;
    busy(false);
    return;
  }
  for (const t of picked) {
    const tabId = t.tab.active ? t.tab.id : undefined;
    chrome.runtime.sendMessage({ type: "changed", url: t.tab.url, saved: true, tabId }).catch(() => {});
  }
  showDone(answer.saved === 1 ? "Saved 1 tab" : `Saved ${answer.saved} tabs`, `In ${answer.folder}`);
});

// ---- searching the bookmarks ---------------------------------------------------------

const searchBox = $("search");
let searchFirst = false; // opened with the search shortcut
let found = []; // results shown
let activeResult = 0;
let searchTimer = 0;
let shownFor = ""; // what the results shown are for
let searchCount = 0; // so a slow answer never replaces a newer one

/** One helper for all searches while this window is open, rather than starting it for each letter. */
let helper = null;
let waiting = []; // answers come in the order of the questions

function askHelper(message) {
  return new Promise((resolve) => {
    if (!helper) {
      try {
        helper = chrome.runtime.connectNative(HOST);
      } catch (e) {
        resolve({ ok: false, error: String(e), notConnected: true });
        return;
      }
      const port = helper;
      port.onMessage.addListener((answer) => waiting.shift()?.(answer));
      port.onDisconnect.addListener(() => {
        const error = chrome.runtime.lastError?.message || "The helper stopped.";
        if (helper === port) helper = null;
        for (const w of waiting.splice(0)) w({ ok: false, error, notConnected: true });
      });
    }
    waiting.push(resolve);
    helper.postMessage(message);
  });
}

function showResults(on) {
  document.body.classList.toggle("searching", on);
  $("results-view").hidden = !on;
}

async function search() {
  const query = searchBox.value.trim();
  const mine = ++searchCount;
  if (!query) {
    found = [];
    shownFor = "";
    showResults(false);
    return;
  }
  const answer = await askHelper({ cmd: "search", query, limit: 20, icons: true });
  if (mine !== searchCount) return;
  shownFor = query;
  const note = $("results-note");
  note.classList.toggle("error-text", !answer.ok);
  found = answer.ok ? answer.results : [];
  activeResult = 0;
  $("results").replaceChildren(...found.map(resultRow));
  if (!answer.ok) {
    note.textContent = answer.notConnected
      ? "MoBe Bookmarks isn\u2019t connected. In the app, open Browser extension\u2026 and press Connect browsers."
      : tooOld(answer) || answer.error;
  } else if (!found.length) {
    note.textContent = "No bookmarks found.";
  } else {
    const more = answer.total > found.length ? `First ${found.length} of ${answer.total}. ` : "";
    note.textContent = `${more}Enter opens it, Ctrl+Enter in the background.`;
  }
  showResults(true);
  markActive();
}

function resultRow(b, i) {
  const row = document.createElement("a");
  row.className = "result";
  row.href = b.url;
  row.title = b.url;
  row.tabIndex = -1;
  row.id = `result-${i}`;
  row.setAttribute("role", "option");
  let icon;
  if (b.icon) {
    icon = document.createElement("img");
    icon.alt = "";
    icon.src = b.icon;
  } else {
    icon = document.createElement("span");
    icon.className = "letter";
    icon.textContent = (b.site || "?")[0].toUpperCase();
  }
  const text = document.createElement("div");
  text.className = "result-text";
  const title = document.createElement("div");
  title.className = "result-title";
  title.textContent = b.title || b.url;
  const where = document.createElement("div");
  where.className = "result-where";
  where.textContent = [b.site, b.in_page && "in the text of the page", b.folder, ...b.tags.map((t) => `#${t}`)].filter(Boolean).join("  \u00b7  ");
  text.append(title, where);
  row.append(icon, text);
  if (b.broken) {
    const pill = document.createElement("span");
    pill.className = "broken";
    pill.textContent = "Broken";
    row.append(pill);
  }
  row.addEventListener("mousemove", () => {
    if (activeResult !== i) {
      activeResult = i;
      markActive(false);
    }
  });
  const open = (e) => {
    e.preventDefault();
    openResult(b, e.ctrlKey || e.metaKey || e.button === 1);
  };
  row.addEventListener("click", open);
  row.addEventListener("auxclick", (e) => e.button === 1 && open(e));
  return row;
}

function markActive(scroll = true) {
  [...$("results").children].forEach((row, i) => {
    row.classList.toggle("active", i === activeResult);
    row.setAttribute("aria-selected", String(i === activeResult));
    if (scroll && i === activeResult) row.scrollIntoView({ block: "nearest" });
  });
  if (found.length) searchBox.setAttribute("aria-activedescendant", `result-${activeResult}`);
  else searchBox.removeAttribute("aria-activedescendant");
}

/** Opens a bookmark in a new tab next to this one. In the background, this window stays open. */
async function openResult(b, background) {
  try {
    await chrome.tabs.create({ url: b.url, active: !background, ...(tab ? { index: tab.index + 1, windowId: tab.windowId } : {}) });
    if (!background) window.close();
  } catch (e) {
    $("results-note").classList.add("error-text");
    $("results-note").textContent = `The browser can\u2019t open this: ${e.message || e}`;
  }
}

searchBox.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(search, searchBox.value.trim() ? 120 : 0);
});
searchBox.addEventListener("keydown", async (e) => {
  if ((e.key === "ArrowDown" || e.key === "ArrowUp") && found.length) {
    e.preventDefault();
    activeResult = (activeResult + (e.key === "ArrowDown" ? 1 : -1) + found.length) % found.length;
    markActive();
  } else if (e.key === "Enter") {
    e.preventDefault();
    const background = e.ctrlKey || e.metaKey;
    // Typed quickly: the results shown may still be for fewer letters.
    clearTimeout(searchTimer);
    if (shownFor !== searchBox.value.trim()) await search();
    if (found[activeResult]) openResult(found[activeResult], background);
  } else if (e.key === "Escape" && searchBox.value) {
    // The first Escape goes back to the page, the next one closes the window.
    e.preventDefault();
    searchBox.value = "";
    search();
  }
});

start();
