// MoBe Bookmarks extension: right-click menu, keyboard shortcuts, address bar search, and the ✓ on the toolbar
// button for pages that are already saved. The save window itself is popup.js.

const HOST = "com.mobe.bookmarks";
const GREEN = "#2E7D32";
const RED = "#C63A3A";

/** Sends one request to the MoBe Bookmarks helper. Never throws: problems come back as { ok: false }. */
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

const isWebPage = (url) => /^https?:\/\//i.test(url || "");

// ---- keeping up with the app ------------------------------------------------

/** After an update, the app puts newer files in this extension's folder: load them. */
async function loadNewFiles() {
  const answer = await ask({ cmd: "hello" });
  const newer = answer.ok && answer.extension;
  if (!newer || newer === chrome.runtime.getManifest().version) return;
  // Once for each version: if this extension was loaded from another folder, reloading changes nothing.
  const { triedToLoad } = await chrome.storage.local.get("triedToLoad");
  if (triedToLoad === newer) return;
  // Not under an open save window; then it is done the next time.
  const windows = await chrome.runtime.getContexts({ contextTypes: ["POPUP"] });
  if (windows.length) return;
  await chrome.storage.local.set({ triedToLoad: newer });
  chrome.runtime.reload();
}
loadNewFiles(); // the browser starts this script anew each time it is needed

// ---- right-click menu -----------------------------------------------------

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    const menu = (id, title, contexts) => chrome.contextMenus.create({ id, title, contexts, documentUrlPatterns: ["http://*/*", "https://*/*"] });
    menu("save-page", "Save page to MoBe Bookmarks…", ["page"]);
    menu("read-later-page", "Add page to reading list", ["page"]);
    menu("save-quote", "Save selected text to MoBe Bookmarks…", ["selection"]);
    chrome.contextMenus.create({ id: "save-link", title: "Save link to MoBe Bookmarks", contexts: ["link"], targetUrlPatterns: ["http://*/*", "https://*/*"] });
    chrome.contextMenus.create({ id: "read-later-link", title: "Add link to reading list", contexts: ["link"], targetUrlPatterns: ["http://*/*", "https://*/*"] });
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  switch (info.menuItemId) {
    case "save-page":
      // Opens the save window; older browsers without that can't, so the page is saved to Unsorted.
      try {
        await chrome.action.openPopup();
      } catch {
        quickSave(tab, tab.url, tab.title, false);
      }
      break;
    case "save-quote":
      if (!(await openWindow({ note: true, quote: info.selectionText || "" }))) quickNote(tab, info.selectionText || "");
      break;
    case "read-later-page":
      quickSave(tab, tab.url, tab.title, true);
      break;
    case "save-link":
      // The browser doesn't give the link's text; selected text is used if any, else the helper reads the page's title.
      quickSave(tab, info.linkUrl, info.selectionText || "", false);
      break;
    case "read-later-link":
      quickSave(tab, info.linkUrl, info.selectionText || "", true);
      break;
  }
});

let openedFor = null; // what the save window was opened to do, for it to ask: { at, search, note, quote }

/** Opens the save window to do something in particular. False if this browser can't open it. */
async function openWindow(purpose) {
  openedFor = { ...purpose, at: Date.now() };
  try {
    await chrome.action.openPopup();
    return true;
  } catch {
    openedFor = null;
    return false;
  }
}

chrome.commands.onCommand.addListener(async (command, tab) => {
  if (command === "search") return void openWindow({ search: true });
  if (command === "note") return void openWindow({ note: true });
  if (command !== "reading-list") return;
  tab = tab || (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
  if (tab) quickSave(tab, tab.url, tab.title, true);
});

/** Saves without asking (to Unsorted), and shows how it went on the toolbar button for a moment. */
async function quickSave(tab, url, title, readLater) {
  if (!isWebPage(url)) return;
  const answer = await ask({ cmd: "quick_save", url, title: title || "", read_later: readLater });
  if (!answer.ok) {
    flash(tab, "!", RED, problemText(answer));
    return;
  }
  let text;
  if (answer.already && !answer.added_to_reading_list) text = `Already saved, in ${answer.folder || "MoBe Bookmarks"}`;
  else if (readLater) text = "Added to your reading list";
  else text = "Saved to Unsorted in MoBe Bookmarks";
  flash(tab, "✓", GREEN, text);
  if (tab && url === tab.url) saved.set(url, true);
}

/** Saves selected text without asking, where the save window can't be opened. */
async function quickNote(tab, quote) {
  const answer = await ask({ cmd: "save_note", quote, page_title: tab.title || "", page_url: tab.url });
  if (answer.ok) flash(tab, "✓", GREEN, "Saved to your notes in MoBe Bookmarks");
  else flash(tab, "!", RED, problemText(answer));
}

function problemText(answer) {
  return answer.notConnected
    ? "MoBe Bookmarks isn't connected. In the app, open Browser extension… and press Connect browsers."
    : `MoBe Bookmarks: ${answer.error}`;
}

/** Shows a badge and tooltip on the toolbar button for a few seconds, then the page's usual state. */
function flash(tab, text, color, title) {
  if (!tab || tab.id === undefined) return;
  chrome.action.setBadgeBackgroundColor({ tabId: tab.id, color });
  chrome.action.setBadgeText({ tabId: tab.id, text });
  chrome.action.setTitle({ tabId: tab.id, title });
  setTimeout(() => showState(tab.id), 3500);
}

// ---- searching from the address bar: "mobe", a space, then the words -----------

const xml = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&apos;");
let lastTyped = 0;

chrome.omnibox?.setDefaultSuggestion({ description: "Search MoBe Bookmarks" });

chrome.omnibox?.onInputChanged.addListener((text, suggest) => {
  const mine = ++lastTyped;
  // Wait for a pause in the typing: each search starts the helper.
  setTimeout(async () => {
    if (mine !== lastTyped || !text.trim()) return;
    const answer = await ask({ cmd: "search", query: text, limit: 8 });
    if (mine !== lastTyped) return;
    const n = answer.ok ? answer.total : 0;
    chrome.omnibox.setDefaultSuggestion({
      description: !answer.ok ? xml(problemText(answer)) : n ? `${n} in MoBe Bookmarks: Enter opens the first` : "Nothing found in MoBe Bookmarks",
    });
    if (!answer.ok) return;
    suggest(answer.results.map((b) => ({ content: b.url, description: `${xml(b.title || b.url)} <dim>- ${xml(b.site)}</dim>` })));
  }, 150);
});

chrome.omnibox?.onInputEntered.addListener(async (text, disposition) => {
  lastTyped++;
  let url = text;
  // Not one of the suggestions: open the best match.
  if (!/^(https?|ftp|file):\/\//i.test(text)) {
    const answer = await ask({ cmd: "search", query: text, limit: 1 });
    if (!answer.ok || !answer.results.length) return;
    url = answer.results[0].url;
  }
  if (disposition === "currentTab") chrome.tabs.update({ url });
  else chrome.tabs.create({ url, active: disposition === "newForegroundTab" });
});

// ---- ✓ on the toolbar button for saved pages -------------------------------

// Answers for recent addresses, so switching tabs doesn't start the helper every time.
const saved = new Map();

async function showState(tabId) {
  let tab;
  try {
    tab = await chrome.tabs.get(tabId);
  } catch {
    return; // closed
  }
  let isSaved = false;
  if (isWebPage(tab.url)) {
    if (saved.has(tab.url)) {
      isSaved = saved.get(tab.url);
    } else {
      const answer = await ask({ cmd: "lookup", url: tab.url });
      isSaved = Boolean(answer.ok && answer.saved);
      if (answer.ok) remember(tab.url, isSaved);
    }
  }
  chrome.action.setBadgeBackgroundColor({ tabId, color: GREEN });
  chrome.action.setBadgeText({ tabId, text: isSaved ? "✓" : "" });
  chrome.action.setTitle({
    tabId,
    title: isSaved ? "Saved in MoBe Bookmarks: click to edit (Alt+Shift+B)" : "Save to MoBe Bookmarks (Alt+Shift+B)",
  });
}

function remember(url, isSaved) {
  saved.set(url, isSaved);
  if (saved.size > 300) saved.delete(saved.keys().next().value);
}

chrome.tabs.onActivated.addListener(({ tabId }) => showState(tabId));
chrome.tabs.onUpdated.addListener((tabId, change, tab) => {
  if (change.url || change.status === "complete") {
    if (tab.active) showState(tabId);
  }
});
chrome.windows.onFocusChanged.addListener(() => {
  // Changes made in the app (moving a bookmark to the Trash, say) show up when coming back.
  saved.clear();
  chrome.tabs.query({ active: true, lastFocusedWindow: true }, (tabs) => tabs[0] && showState(tabs[0].id));
});

// The save window reports what it did.
chrome.runtime.onMessage.addListener((message, _sender, reply) => {
  if (message && message.type === "opened") {
    reply(openedFor && Date.now() - openedFor.at < 3000 ? openedFor : {});
    openedFor = null;
    return;
  }
  if (message && message.type === "changed" && message.url) {
    remember(message.url, message.saved);
    if (message.tabId !== undefined) showState(message.tabId);
  }
});
