// The save window that opens from the toolbar button.

const HOST = "com.mobe.bookmarks";
const $ = (id) => document.getElementById(id);

let tab = null; // the page being saved
let info = null; // folders, tags and the saved bookmark, from the app
let existing = null; // the bookmark, if this page is already saved
let chosen = []; // tag names
let activeSuggestion = -1;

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
}

function problem(title, text, { setup = false, detail = "" } = {}) {
  $("problem-title").textContent = title;
  $("problem-text").textContent = text;
  $("setup-steps").hidden = !setup;
  $("problem-detail").textContent = detail;
  show("problem");
}

async function start() {
  // ?tab=<id> picks the page (used when this window is opened as a normal tab for testing).
  const wanted = new URLSearchParams(location.search).get("tab");
  try {
    tab = wanted ? await chrome.tabs.get(Number(wanted)) : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
  } catch {
    tab = null;
  }
  if (!tab || !/^https?:\/\//i.test(tab.url || "")) {
    problem("This page can\u2019t be saved", "Only web pages (addresses starting with http or https) can be bookmarked.");
    return;
  }
  info = await ask({ cmd: "info", url: tab.url });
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
  fill();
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
  $("url").textContent = existing ? existing.url : tab.url;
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

  show("form");
  const title = $("title");
  title.focus();
  title.setSelectionRange(title.value.length, title.value.length);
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

function drawChips() {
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
  });
  if (!answer.ok) return fail(answer.error);
  const where = $("read-later").checked ? `In ${answer.folder} and on your reading list` : `In ${answer.folder}`;
  finished(answer.updated ? "Changes saved" : "Saved", where, true);
});

$("remove").addEventListener("click", async () => {
  busy(true);
  const answer = await ask({ cmd: "trash", id: existing.id });
  if (!answer.ok) return fail(answer.error);
  finished("Moved to the Trash", "You can bring it back from the Trash in MoBe Bookmarks.", false);
});

$("cancel").addEventListener("click", () => window.close());

document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !$("form").hidden) {
    e.preventDefault();
    $("form").requestSubmit();
  }
});

start();
