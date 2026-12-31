# Changelog

What's new in each version.

## 0.20: a board for collections

- **Board view.** In a collection, click the new third button of the list and cards switch. Each heading
  becomes a column, with what is below it as cards. Drag a card to another column, or up and down in one.
- Drag a column by its heading to move it, with everything in it. **+  Heading** adds a column at the end.
- Near an edge, the board scrolls while you drag, so far-away columns can be reached.
- What comes before the first heading is in a column called *No heading*.
- Each collection remembers whether it is a board. The others, and your folders, stay as they were.
- It is the same collection as in the list: the order, headings, comments and exports match, and undo covers
  every move.

## 0.19: shorter links, and tags from the menu

- **No more tracking codes in saved links.** Text such as `?utm_source=…`, `?fbclid=…` or YouTube's `?si=…`
  only tells a website where you came from. It is now left out when you save, from the browser, by hand or by
  importing. What a page may need, such as a video's number, stays. To turn this off, use *Leave out
  tracking codes when saving links* in **Settings…**.
- **Clean up links you already have:** click **Clean up … links** above **All bookmarks**, or **Clean up
  saved links…** in Settings. You see what goes from each link first.
- **Other text after a "?"** is on a second list there. Some pages need it, so nothing is ticked until you
  choose. For one bookmark, right-click it and pick *Remove everything after "?"*.
- Undo covers all of this. The browser extension still sees a page as saved when its tab has the codes.
- Finding duplicates ignores many more of these codes than before.
- **Add tag** is now in the right-click menu of a single bookmark or note too, not only of several.

## 0.18: look back, and suggestions for collections

- **Look back.** Each day, five bookmarks and notes you saved over a month ago come up under **Look back**
  in the sidebar. **Keep** one (it stays where it is, and won't come up again for six months), put it in a
  collection, or move it to the Trash. When you're done, *Show a few more* goes on.
- What is in a collection, or still to be read on your reading list, doesn't come up: that isn't forgotten.
- **Suggestions in collections.** At the top of a collection, the app shows saved things that seem to belong
  there, and why: they share tags, a website or words with what is in it or with its name, or are connected
  to something in it. **+ Add** puts one in; the **×** stops suggesting it there. *Hide* closes the list for
  all collections until you choose *Show*. What you take out of a collection isn't suggested for it again.
- A collection named after a tag gets everything with that tag suggested, twelve at a time (since 0.18.1).
- In Look back, a button offers the collection that something seems to belong in.
- All of this is worked out on your computer: nothing is sent anywhere, and no AI service is used.
- What is in the protected folder comes up in neither. Inside it, its own collections have suggestions,
  based only on what is in there.
- Undo and backups cover this too. Older versions of the app can open the same data.

## 0.17: a protected folder

- **A folder that opens with a PIN.** Click **Protected folder** in the sidebar, below the Trash, to set it
  up. It can hold bookmarks and notes, with folders, tags and collections of its own.
- **What is in it shows nowhere else:** not in lists, searches, counts, the Trash, duplicates, exports or
  the browser extension. The folder's name can be seen, but not how much is in it.
- **Move things in** by dragging them onto it, or with right-click → *Move to*. That works for whole
  folders too. Inside, the same menu has *Out of the protected folder*. What moves leaves its
  collections, and loses its connections to things that stay behind; the app says so first.
- **It locks by itself** after 5 minutes without use, when the app closes, or right away with **Ctrl+L**.
  To change the time, the PIN or the name, right-click it and choose *Protected folder settings…*.
- **Encrypted** (AES-256, with the PIN strengthened by Argon2id), in the data file and in backups. A PIN
  of four digits stops people using your computer, not someone who copies the file and has the time to try
  them all. For that, choose a longer one; letters work too.
- **If you forget the PIN**, the recovery code you get at the start sets a new one. Without either, nobody
  can open the folder.
- Backups made before you moved something in still have it, without protection, until newer ones
  replace them (daily ones after 30 days).
- Offline copies and page pictures are ordinary files, so things in the protected folder don't have them.
  The browser extension can't save into the folder: save as usual, then move it in.
- Older versions of the app can open the same data, but don't show the protected folder.

## 0.16: cards, connections, collections to share

- **Card view.** The two buttons at the top right of the list switch between rows and cards with each
  page's picture. Your choice is remembered. Everything works as it does in the list: selecting, dragging,
  right-clicking, arranging a collection. Notes show their text.
- **Page pictures** are the ones websites offer for sharing. They're fetched the first time a card is
  shown, then kept in the data folder (`Page pictures`); they aren't part of the backups. Pages without
  one get a coloured card with their website's name. To fetch one again, right-click the card. To turn
  them off, use *Page pictures on cards* in **Settings…**.
- **Connect notes and bookmarks.** Right-click one and choose *Connections → Connect to…*, or use
  *Connected to* when editing it, and pick what belongs with it. It shows on both, and the same menu opens
  what a bookmark or note is connected to. To connect several at once, select them and right-click.
- **Export a collection** as one file: a web page that opens in any browser, or Markdown for note apps
  such as Obsidian. Use **Export…** at the top of the collection. It has the headings, notes and comments
  in your order. Your tags and private notes on bookmarks stay out, unless you tick them.
- Undo, the Trash, backups and JSON exports cover connections too.
- Older versions of the app can open the same data, but don't show connections.

## 0.15: notes and quotes from the browser

- **Save selected text.** Select something on a page, then right-click → *Save selected text to MoBe
  Bookmarks…*, or press **Alt+Shift+Q**. It becomes a note with the quote, your own words if you add
  any, and the page's title and address. In the app, the arrow on that note opens the page again.
- **Write a note from the browser.** The same shortcut with nothing selected, or **Note** at the top of
  the extension's window. A note you're writing is kept if the window closes before you save it.
- **Choose collections when saving**, for pages, quotes and notes, or make a new one there. The next note
  starts with the collections of the last one, for gathering several things in a row.
- **The glass effects are gone.** The sidebar, menus and messages have solid colours again.
- If a shortcut does nothing, another program or the browser already uses it: choose your own at
  `opera://extensions/shortcuts` (or `chrome://` / `edge://`).

## 0.14: collections and notes

- **Collections.** A folder says where a bookmark is kept; a collection is a page you put together about
  something: a project, a trip, a topic. Make one with the **+** next to *Collections* in the sidebar,
  then drag bookmarks onto it, or right-click them and choose *Collections*. A bookmark can be in as many
  as you like, and stays in its folder.
- **Arrange it your way.** Drag bookmarks, notes and headings up and down. **+ Heading** splits the page
  into parts, and right-click → *Add a comment…* says why a bookmark is there (shown only in that
  collection). The **×** on a row, or the **Delete** key, takes something out of the collection without
  deleting it. Notes also have a bin, which moves the note itself to the Trash.
- **Notes that don't need a web address.** **Ctrl+Shift+N** opens an empty note from anywhere in the app:
  type, press Ctrl+Enter, done. It goes into the folder, tag or collection you're looking at. All of them
  are under **Notes** in the sidebar, and they can have a title, a folder and tags.
- **Search** finds notes too, and the comments in collections. `is:note` lists only notes,
  `collection:trip` what is in a collection.
- Undo, the Trash and backups cover all of this, and so do JSON exports and imports. HTML files don't:
  browsers have nothing like it.
- Older versions of the app can open the same data, but show notes as bookmarks without an address, and
  no collections.

## 0.13: updates by itself, finds more, tidier tags

- **Install updates from the app.** When a new version is out, click *Update available* at the bottom
  of the sidebar, then **Install and restart**. The app downloads the release from GitHub, checks that
  it arrived intact (SHA-256), backs up your bookmarks, puts the new files in place of the old ones and
  opens again. If anything goes wrong, the version you have stays. This works for the versions
  *after* 0.13; this one still has to be unzipped by hand.
- **The extension keeps up too.** After an update it loads its new files by itself. (One last time by
  hand: click its reload arrow on the browser's extensions page after installing 0.13.) Keep
  **Developer mode** on there: without it, browsers switch off extensions loaded from a folder.
- **Merge tags.** Right-click a tag and choose *Merge with other tags…*: pick the ones that mean the
  same thing, and their bookmarks get the tag you keep.
- **Remove a tag from several bookmarks at once:** select them, then **Remove tag** in the bar at the
  bottom, or right-click.
- **Search inside offline copies.** The search box, and the one in the extension, also look in the text
  of the pages saved for reading offline. Those results come last, under their own heading, with the
  words around what was found. There, a word has to start with what you typed ("art" doesn't find
  "start"). `page:word` looks only in that text, `is:offline` lists the pages that have a copy, and
  `-word` ignores it (`-page:word` doesn't).
- **Saved searches.** *Save search…*, next to the results, keeps a search in the sidebar with the
  number of bookmarks it finds now. Right-click it to change or delete it.
- All of these can be undone with Ctrl+Z (apart from the update). JSON exports include saved searches.

## 0.12: safer, and easier to put right

- **Undo for more than the Trash.** **Ctrl+Z** now also undoes moving, tagging, reordering, editing,
  renaming, the reading list, imports, tag deletes and address changes, up to 100 steps back.
  **Ctrl+Y** does them again. What an undone change had added goes to the Trash. Steps are forgotten
  when the app closes, when something is deleted for good, and when a backup is restored.
- **Safer backups.** The last 30 daily backups are now kept apart from the others (the last 20 made
  before imports, before emptying the Trash, or by you), so a big clean-up can't push them out.
  In **Export & backups…** you can also choose a folder for a **second copy** of each backup: on
  another drive, or one that syncs such as OneDrive. If the drive isn't there, the app says so and
  catches up the next time it can. Backups that are only in the second folder can be restored too.
- **Search from the browser.** The extension's window has a search box at the top, with the same
  words and filters as the app. **Alt+Shift+F** opens it ready to type; Enter opens the bookmark,
  Ctrl+Enter opens it in the background. Or in the address bar: type `mobe`, a space, and what
  you're looking for.
- **Clean up duplicates.** In **Duplicates**, *Clean up…* keeps one copy of each page, with the tags
  and notes of all its copies, and moves the rest to the Trash. To choose which copy stays,
  right-click it and pick *Keep only this copy*.
- **The window opens where you left it**, with the same size.

## 0.11: links that look after themselves

- **Weekly link check.** Once a week, while the app is open, links are checked quietly in the
  background. You only hear about links that worked before and are broken now: a bar above the list
  offers to show them. A website that is only down for the moment isn't reported, and links you
  marked as working are left alone.
- **Rescue dead links.** Right-click a broken link and choose *Rescue from the Wayback Machine…*, or
  use **Rescue broken** in *Link check* for all of them. The app looks for the Internet Archive's
  copy closest to the day you saved each bookmark, and switches to it if you like it. The original
  address is remembered: right-click to go back to it.
- **Offline copies.** The text and pictures of each page on your reading list are saved, so you can
  read it without a connection or after the site is gone: right-click, *Open offline copy*. You can
  also save a copy of any other bookmark. Pages that need a sign-in, or that scripts put together,
  can't be saved. Copies are plain HTML files in the data folder (`Offline copies`), are not part of
  the backups, and go away after a bookmark leaves the reading list (unless you saved them by hand).
- **Tag suggestions**, in the app and in the extension: tags you used for other pages of the same
  website, and tags named in the title.
- **Reading list by age.** A menu shows only links added lately, or long ago. In the search box:
  `added:week`, `added:30d`, `added:2w`, and `added:>6m` for longer ago than that.
- **A bar for several selected bookmarks**, with reading list, move, tag and Trash.
- **Settings…** in the sidebar holds the theme, website icons, and a switch for
  each thing the app does in the background.

## 0.10: smarter search, long lists, all tabs at once

- **Search understands more.** Words can be in any order ("rust game" finds "Game development in
  Rust"), and accents don't matter ("cafe" finds "Café"). Rest the mouse on the search box for this
  list:

  | Type | To find |
  | --- | --- |
  | `"exact words"` | Words side by side |
  | `-word` | Leave out what matches (works with filters too: `-tag:news`) |
  | `tag:gaming` `folder:news` `site:cbc.ca` | By tag, folder (with its subfolders) or website |
  | `title:word` `note:word` | Only in the title or the notes |
  | `is:unread` `is:read` `is:unsorted` `is:untagged` | By state |
  | `is:broken` `is:moved` `is:uncertain` `is:working` `is:unchecked` | By link check result |

  Names with spaces need quotes: `tag:"to try"`.
- **Long lists are fast.** Only the bookmarks in view are drawn. With 10,000 bookmarks, a frame
  went from about 65 ms to under 1 ms.
- **Arrow keys** move in the list, with Page Up, Page Down, Home and End. Hold Shift to select on
  the way. Down goes from the search box to the results.
- **Save all tabs.** At the bottom of the extension's window, *Save all tabs…* puts this window's
  tabs in a new folder. Untick the ones you don't want; pages you've already saved start unticked.
  In Opera you can choose between this workspace and the whole window.
- **Check for updates.** Once a day the app asks GitHub whether a newer version exists, and says so
  at the bottom of the sidebar. Click the version there to check now or to turn this off. Nothing is
  installed by itself.
- **New icon**: a bookmark ribbon folded into a smiling M, on the app, its window and the extension.
- Fixed: pressing Esc with bookmarks selected could freeze the app.

## 0.9.1: Recently added

- **Recently added** in the sidebar shows what you saved lately, newest first, grouped by day
  (*Today*, *Yesterday*, the weekday, then dates). Choose how far back it looks: **Today**,
  **Last 7 days** (the default), **Last 30 days** or **Last 3 months**. Your choice is remembered,
  and the number next to it in the sidebar follows it.
- Bookmarks imported from a browser keep the date they were bookmarked there, so an import
  doesn't fill this view with old bookmarks.

## 0.9: browser extension

Save pages straight from Opera, Chrome or Edge, even when the app is closed.

- **Toolbar button** (or **Alt+Shift+B**): a small window to save the page you're on, with its
  title, folder (or a new folder), tags (with suggestions; new tags are created), a note, and the
  reading list. On a page that's already saved, the same window edits it, or **Remove** moves it
  to the Trash.
- **✓ on the button** when the page you're on is already saved.
- **Right-click** a page or a link: *Save page to MoBe Bookmarks…*, *Add page to reading list*,
  *Save link to MoBe Bookmarks* (to Unsorted, with the linked page's real title) and
  *Add link to reading list*. **Alt+Shift+R** adds the page you're on to the reading list.
- **The app updates by itself** when something is saved from the browser, and says what was saved.

### Setting it up (once)

1. Use a release zip (it has both programs), or build with `cargo build --release`, which also
   builds the small helper program the browser uses (`mobe-bookmarks-host.exe`); `cargo run`
   alone doesn't.
2. In the app, choose **Browser extension…** at the bottom of the sidebar and press
   **Connect browsers**. This copies the helper to the data folder and registers it for your
   Windows account (no administrator rights needed).
3. In Opera, go to `opera://extensions`, turn on **Developer mode**, click **Load unpacked** and
   choose the folder shown in the dialog (`%APPDATA%\MoBe Bookmarks\Browser extension`).
   Chrome and Edge: the same at `chrome://extensions` or `edge://extensions`.
4. Pin the button: in Opera, click the cube in the toolbar, then the pin next to MoBe Bookmarks.

When a new version of the app starts, it updates the extension's files and the helper by itself;
click the extension's reload arrow on the extensions page, or restart the browser, to use it.

## 0.8: link status, website icons, your own order

- **Every checked link shows its status**, including a green **✓ Works** badge for links that
  answered normally. In **Link check** (sidebar), the filter now also has **Works** and
  **Not checked yet**.
- **Website icons.** Each site's real icon replaces the letter tile. Icons are fetched in the
  background the first time a site appears, then saved, so the list stays fast and works offline.
  Sites without an icon keep their letter. If a site can't be reached, the app tries again next
  time. To turn icons off or fetch them again, use **Settings…** at the bottom of
  the sidebar.
- **Your own order inside a folder.** Choose **Custom order** in the sort menu, then drag a bookmark
  above or below another one (a blue line shows where it will land). Dropping on the middle of a
  bookmark still merges the two into a new folder. The sort you pick is remembered.
- **Import a JSON export.** In **Import bookmarks…**, *Choose a bookmarks file* now also accepts
  the JSON files made by **Export**, with notes, tags (and their colours), the reading list and
  the order.

## 0.7: dark mode, backups, export

- **Dark mode.** The **Theme** item at the bottom of the sidebar switches between *same as
  Windows* (the default; follows your Windows setting), *light* and *dark*. Your choice is saved.
- **Automatic backups** of all your bookmarks, kept in a `Backups` folder next to the database:
  once a day when the app starts, before each import, before emptying the Trash or deleting a
  folder for good, and before restoring a backup. The 30 most recent are kept.
- **Export & backups…** (bottom of the sidebar):
  - **Export** to a **bookmarks HTML file**, which any browser can import (folders, tags and dates
    included), or to **JSON** with everything: notes, tags, reading list, link-check results.
    Export everything, or just the folder you're viewing.
  - **Backups**: see the list, **Back up now**, or **Restore…** one. Restoring first backs up your
    current bookmarks, so it can be reversed.
  - **Open data folder** moved here from the sidebar.

## 0.6.1: Opera workspaces

- Importing Opera's **open tabs** now groups them **by workspace**, using your workspace names and
  Opera's order (each workspace becomes a folder; untick the ones you don't want, or use All / None).
  Other browsers, or Opera without workspaces, are still grouped by window.
- How it works: Opera stores the workspace names in the profile's `Preferences` file
  (ui → workspaces → config), and tags each tab in the session file with a `workspaces_state`
  value holding the workspace's id.
- While Opera is running it keeps its newest session file locked; the app now uses the most
  recent one it can read (normally saved moments earlier) instead of failing.
- A link open in two workspaces is imported once, into the first workspace.
- The import dialog now fits on smaller windows.

## 0.6: link checker

- **Check links** (top right of any list or folder) checks the bookmarks shown, or only the selected
  ones if several are selected. Right-click → **Check link** for a single one. A bar shows the
  progress, with a **Stop** button.
- Each link is marked:
  - **Broken**: the page is gone (404/410) or the website's name no longer exists
  - **Moved**: it now redirects somewhere else (hover to see where)
  - **Uncertain**: possibly temporary (timeout, server error, "forbidden", "too many requests").
    Worth a look, not necessarily a delete.
  - Redirects that only add https, "www." or a trailing slash count as working.
- **Link problems** in the sidebar lists everything found, most serious first, with a filter.
  **Use new addresses** updates all moved links at once (or right-click → *Use new address*).
- Right-click a problem link for **Open in the Wayback Machine** (an archived copy) or **Mark link
  as working** if you know it's fine.
- Hover any checked bookmark to see the result and when it was checked.
- If the computer seems to be offline, "website not found" is reported as Uncertain, not Broken.
- Links are checked 8 at a time in the background; the app stays usable meanwhile. The check
  only asks each page for its status; nothing is downloaded or sent.

## 0.5: drag and drop, selecting several

- **Drag bookmarks** onto a folder in the sidebar to move them, onto **Unsorted** to take them out
  of their folder, onto **Read later** to add them to the reading list, onto a **tag** to tag them,
  or onto **Trash**.
- **Drop a bookmark onto another bookmark** to put both in a new folder (you're asked for its name).
- **Drag folders** onto another folder to nest them, or onto the **Folders** heading to move them
  back to the top level (also: right-click → *Move to top level*). A folder can't be dropped into
  itself or its own subfolders.
- **Select several bookmarks**: Ctrl+click adds or removes one, Shift+click selects a range,
  Ctrl+A selects everything in the list. Dragging any selected bookmark takes all of them.
  Right-click offers Open, Read later, Move to, Tag with, Put in a new folder, Move to Trash for
  all of them. **Delete** moves them all to the Trash (one Undo brings them back).
- Esc cancels a drag, or clears the selection.

## 0.4: Trash

- Deleting no longer removes anything right away: bookmarks and folders go to the **Trash**
  (in the sidebar), where you can **Restore** them or **Delete forever**. **Empty Trash…** clears it.
- After each delete, the message at the bottom has an **Undo** button (also **Ctrl+Z**), which
  puts things back exactly as they were, including bookmarks moved out of a deleted folder.
- Deleting a bookmark (right-click → **Move to Trash**, or the **Delete** key) needs no
  confirmation any more, since it can be undone.
- Deleting a folder that holds bookmarks asks whether to move them to the Trash with it, or keep
  them (moved to Unsorted). Empty folders go straight to the Trash.
- In the Trash, a folder shows how many bookmarks were deleted with it, and restoring it brings
  them all back. A bookmark restored on its own brings back its folder if needed.
- **Unsorted → Move all to Trash…** clears out bookmarks that aren't in any folder.
- Things in the Trash don't count as duplicates, and are left out of searches and imports.
- Older databases are upgraded automatically the first time you open them with this version.
- Fixed: the Edit and Open buttons on a bookmark row could flicker and miss clicks.

## 0.3: import open tabs

- The import dialog also lists **open tabs** for Opera and the other Chromium-based browsers
  (Chrome, Edge, Brave, Vivaldi). Choose one to save the tabs as bookmarks, grouped by window
  (untick windows you don't want).
- They go into a dated folder such as "Opera tabs — Dec 18, 2026". Importing again on the same day
  adds only new tabs; another day gets its own folder.
- Start pages and other browser pages (`opera://startpage`, `about:blank`…) are skipped.
- The tabs come from the browser's session file (`Sessions\Session_…` in the profile folder),
  which it updates every few seconds. That format isn't documented, so a browser update could
  break this feature. The fallback always works: in Opera, right-click a tab → **Save** →
  **All tabs to Speed Dial folder**, then import Opera's bookmarks (keep *Speed Dial* ticked).
  That only saves the current workspace of the current window.

## 0.2: import from browsers

- **Import bookmarks…** (bottom of the sidebar) finds the browsers on your computer and shows each
  profile with its number of bookmarks:
  - Opera, Opera GX and other Opera variants, Chrome, Edge, Brave, Vivaldi, Chromium
  - Firefox (all profiles; Firefox tags become MoBe tags)
  - any **bookmarks HTML file** exported from a browser
- Choose which groups to bring in (for example, untick Opera's *Speed Dial*), and whether to put
  everything in a new folder such as "Imported from Opera".
- **Skip links I already have**: the dialog shows how many are already saved before you import.
  Links count as the same even if they differ only by http/https, "www.", a trailing slash,
  a #section or tracking codes such as `utm_source`.
- Importing the same browser again only adds what's new: folders with the same name are merged.
- Browser-internal links (`javascript:` bookmarklets, `chrome://`, `opera://`…) and the browser's
  trash are left out.
- **Duplicates** view in the sidebar (shown when you have any) lists links saved more than once,
  grouped together, so you can delete the extra copies.
- Your browsers are only read, never changed. Firefox keeps its bookmarks database locked while it's
  running, so the app reads a temporary copy.

## 0.1

- Nested folders: create, rename, delete
- Bookmarks with title, web address, folder, tags, notes
- Your own tags, each with a colour; click a tag to see everything with it
- Reading list (**Read later**), with read / unread
- Search across titles, links, notes and tags
- Sort by newest, oldest or title
- Open in browser, copy link, move to another folder (right-click a bookmark)

On first launch the app adds a few sample folders, tags and bookmarks so it isn't empty. Delete them whenever you like.
