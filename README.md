# MoBe Bookmarks

A bookmark manager for Windows, written in Rust with [egui](https://www.egui.rs/): folders, tags,
collections, notes, a view with page pictures, a reading list, dead-link checking, import from your browsers (including Opera's open tabs and
workspaces), and an extension to save pages from Opera, Chrome or Edge.

## Download

Get the latest `MoBeBookmarks-…-windows-x64.zip` from the
[Releases page](https://github.com/MoBeReal/mobe-bookmarks/releases), unzip it, and run
`mobe-bookmarks.exe`. Keep `mobe-bookmarks-host.exe` in the same folder: it's the helper the
browser extension uses. Windows may warn that the app is from an unknown publisher (it isn't
signed); choose **More info → Run anyway**.

To build it yourself instead, see [Build and run](#build-and-run).

## Version 0.18: look back, and suggestions for collections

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

## Version 0.17: a protected folder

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

## Version 0.16: cards, connections, collections to share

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

## Version 0.15: notes and quotes from the browser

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

## Version 0.14: collections and notes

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

## Version 0.13: updates by itself, finds more, tidier tags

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

## Version 0.12: safer, and easier to put right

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

## Version 0.11: links that look after themselves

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

## Version 0.10: smarter search, long lists, all tabs at once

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

## Version 0.9.1: Recently added

- **Recently added** in the sidebar shows what you saved lately, newest first, grouped by day
  (*Today*, *Yesterday*, the weekday, then dates). Choose how far back it looks: **Today**,
  **Last 7 days** (the default), **Last 30 days** or **Last 3 months**. Your choice is remembered,
  and the number next to it in the sidebar follows it.
- Bookmarks imported from a browser keep the date they were bookmarked there, so an import
  doesn't fill this view with old bookmarks.

## Version 0.9: browser extension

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

## Version 0.8: link status, website icons, your own order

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

## Version 0.7: dark mode, backups, export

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

## Version 0.6.1: Opera workspaces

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

## Version 0.6: link checker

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

## Version 0.5: drag and drop, selecting several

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

## Version 0.4: Trash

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

## Version 0.3: import open tabs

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

## Version 0.2: import from browsers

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

## Version 0.1

- Nested folders: create, rename, delete
- Bookmarks with title, web address, folder, tags, notes
- Your own tags, each with a colour; click a tag to see everything with it
- Reading list (**Read later**), with read / unread
- Search across titles, links, notes and tags
- Sort by newest, oldest or title
- Open in browser, copy link, move to another folder (right-click a bookmark)

On first launch the app adds a few sample folders, tags and bookmarks so it isn't empty. Delete them whenever you like.

## Build and run

Requires Rust 1.95 or newer (run `rustup update` first). On Windows you also need the
Visual Studio C++ Build Tools, which the Rust installer sets up.

```
cargo build --release
cargo run --release
```

`cargo build` makes both the app and the helper for the browser extension; after that,
`cargo run --release` is enough until the next update. The first build takes a few minutes,
mostly to compile egui and SQLite.

## Publishing a release

Every push to GitHub builds and tests the app on Windows (see the **Actions** tab), and the zip
can be downloaded from the run's page for 30 days. To publish a release:

1. Set the new version in `Cargo.toml` and in `extension/manifest.json` (a test checks that they
   match), and add a section to this README.
2. Commit and push.
3. Tag the version and push the tag:

   ```
   git tag v0.17.0
   git push origin v0.17.0
   ```

GitHub then builds both programs and publishes a release named after the tag, with the zip
attached and a list of changes. The build stops if the tag doesn't match the version in
`Cargo.toml`.

## Where your data is stored

One SQLite file:

- Windows: `%APPDATA%\MoBe Bookmarks\bookmarks.db`
- Linux: `~/.local/share/MoBe Bookmarks/bookmarks.db`

**Export & backups… → Open data folder** opens it. The window's size and position are in `window.ron`,
next to it. The searchable text of the offline copies is in `Offline copies\text.db`; it is made again if you
delete it. `Page pictures` holds the pictures on the cards, which are fetched again if you delete them. To back up
your bookmarks, copy `bookmarks.db` while the app is closed. To use a different file, set the `MOBE_BOOKMARKS_DB` environment variable.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+N | Add bookmark |
| Ctrl+Shift+N | Write a note |
| Ctrl+F | Search |
| Esc | Clear search, close dialog, cancel a drag, or clear the selection |
| Enter | Open selected bookmarks |
| F2 | Edit selected bookmark |
| Delete | Move selected bookmarks to the Trash (in a collection: take them out of it) |
| Up, Down, Page Up, Page Down, Home, End | Move in the list (with Shift: select on the way) |
| Left, Right | Move among the cards |
| Down, in the search box | Go to the results |
| Ctrl+A | Select all bookmarks in the list |
| Ctrl+Z | Undo the last change |
| Ctrl+Y, Ctrl+Shift+Z | Do an undone change again |
| Ctrl+L | Lock the protected folder |
| Ctrl+Enter | Save in the bookmark and note dialogs |

Double-click a bookmark to open it. Right-click bookmarks, folders and tags for more options.

## Code layout

- `src/main.rs`: startup and window; `src/lib.rs`: what the app and the helper share, data folder
- `src/host/main.rs`: the helper program the browser extension talks to
- `src/bridge.rs`: the helper's requests (look up, save, edit, remove a page; save a note)
- `src/search.rs`: the search box's words and filters
- `src/suggest.rs`: tag suggestions
- `src/pagetext.rs`: the text of the offline copies, for searching
- `src/app/searches_ui.rs`, `src/app/tags_ui.rs`: saved searches; merging and removing tags
- `src/undo.rs`: undo and redo
- `src/vault.rs`, `src/app/protected_ui.rs`: the protected folder: encryption and moving things; its window
- `src/app/collections_ui.rs`, `src/app/notes_ui.rs`: collections; writing notes
- `src/app/cards_ui.rs`, `src/pictures.rs`: the card view; fetching and keeping page pictures
- `src/app/connections_ui.rs`: connecting notes and bookmarks
- `src/app/export_ui.rs`: exporting a collection
- `src/wayback.rs`, `src/app/rescue_ui.rs`: finding copies of dead pages in the Wayback Machine
- `src/offline.rs`, `src/app/offline_ui.rs`: offline copies of pages
- `src/app/settings_ui.rs`: the Settings dialog, and the bar for several selected bookmarks
- `src/updates.rs`, `src/app/update_ui.rs`: checking GitHub for a new version, and installing it
- `src/app/ui_tests.rs`: tests that run the real interface without a window
- `src/browsers.rs`: Connect browsers: installs the extension's files and registers the helper
- `assets/`: the icon; `assets/draw_icon.py` draws it, `build.rs` puts it in the Windows .exe
- `extension/`: the browser extension (built into the app, which writes it out when connecting)
- `src/app/browser_ui.rs`: the Browser extension dialog, and noticing saves from the browser
- `.github/workflows/build.yml`: the automatic Windows build and release
- `src/db.rs`: SQLite storage, data model, import and duplicate detection
- `src/importer.rs`: finds browsers and reads Chromium, Firefox and HTML bookmark formats
- `src/sessions.rs`: reads open tabs from Chromium/Opera session files
- `src/linkcheck.rs`: checks links in background threads
- `src/backups.rs`, `src/export.rs`: automatic backups; HTML, JSON and Markdown export
- `src/favicons.rs`, `src/app/icons.rs`: fetching, storing and drawing website icons
- `src/app/links_ui.rs`, `src/app/trash_ui.rs`: the link-check progress and the Trash view
- `src/app.rs`: the window: sidebar, list, dialogs
- `src/app/import_ui.rs`: the Import bookmarks dialog
- `src/theme.rs`: colours, fonts (Segoe UI on Windows), egui style
- `src/widgets.rs`: custom-painted widgets (rows, pills, icons, buttons)

Run `cargo test` for the storage and import tests.

## Ideas for later

- A Firefox version of the extension (Firefox needs extensions to be signed by Mozilla)

## License

MIT, see [LICENSE](LICENSE).
