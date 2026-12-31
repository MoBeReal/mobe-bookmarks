# MoBe Bookmarks

A bookmark manager for Windows, with folders, tags, collections, notes and a reading list. It finds dead links, imports from your browsers, and has an extension that saves pages from Opera, Chrome or Edge.

![MoBe Bookmarks with folders, collections and tags](https://raw.githubusercontent.com/MoBeReal/mobe-bookmarks/main/docs/screenshot.png)

## Download

Get the latest `MoBeBookmarks-…-windows-x64.zip` from [Releases](https://github.com/MoBeReal/mobe-bookmarks/releases), unzip it and run `mobe-bookmarks.exe`. Keep `mobe-bookmarks-host.exe` in the same folder: the browser extension uses it. Windows may warn about an unknown publisher the first time, because the program isn't digitally signed: choose **More info**, then **Run anyway**.

## Features

- **Organize:** nested folders, coloured tags, your own order, and drag and drop. **Duplicates** finds links saved more than once and cleans them up.
- **Collections:** pages you put together about a project, a trip or a topic, with headings, notes and comments. Export one as a web page or Markdown.
- **Notes** that don't need a web address. Notes and bookmarks can be connected to each other.
- **Reading list**, with offline copies of its pages.
- **List or cards** with page pictures. A collection can also be a **board**: its headings are columns, and you drag cards between them.
- **Import** bookmarks from Opera, Chrome, Edge, Brave, Vivaldi, Firefox or an HTML file, and open tabs from Opera (by workspace) and the other Chromium-based browsers.
- **Short links:** tracking codes such as `?utm_source=…` are left out when you save, and can be cleaned off links you already have.
- **Link check:** once a week in the background, or whenever you like. Dead pages can be replaced by a copy from the Wayback Machine.
- **Look back:** a few older bookmarks each day, to keep, file or delete.
- **Protected folder:** encrypted, and opened with a PIN. If you lose both the PIN and the recovery code, nobody can open it.
- **Undo** for nearly everything, a Trash, and automatic backups.

## Search

Words can be in any order, and accents don't matter. Offline copies are searched too.

| Type | To find |
|---|---|
| `"exact words"` | Words side by side |
| `-word` | Leave out what matches; works with filters too |
| `tag:gaming` `folder:news` `site:cbc.ca` `collection:trip` | By tag, folder, website or collection |
| `title:word` `note:word` `page:word` | Only in the title, the notes or the offline copy |
| `is:unread` `is:read` `is:unsorted` `is:untagged` `is:note` `is:offline` | By state |
| `is:broken` `is:moved` `is:uncertain` `is:working` `is:unchecked` | By link check result |
| `added:week` `added:30d` `added:>6m` | By age |

Names with spaces need quotes: `tag:"to try"`. **Save search…** keeps a search in the sidebar.

## Browser extension

1. In the app, choose **Browser extension…** at the bottom of the sidebar and press **Connect browsers**.
2. Go to `opera://extensions`, `chrome://extensions` or `edge://extensions` and turn on **Developer mode**. Leave it on, or the browser switches the extension off.
3. Click **Load unpacked** and choose the folder the app shows.

The button, or a right-click on a page, a link or selected text, saves to the app, even when the app is closed.

| Keys | Action |
|---|---|
| Alt+Shift+B | Save the page |
| Alt+Shift+R | Add the page to the reading list |
| Alt+Shift+Q | Save the selected text, or write a note |
| Alt+Shift+F | Search your bookmarks |

You can also type `mobe`, a space and your search in the address bar.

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
| Left, Right | Move among the cards, or between a board's columns |
| Down, in the search box | Go to the results |
| Ctrl+A | Select all bookmarks in the list |
| Ctrl+Z | Undo the last change |
| Ctrl+Y, Ctrl+Shift+Z | Do an undone change again |
| Ctrl+L | Lock the protected folder |
| Ctrl+Enter | Save in the bookmark and note dialogs |

Double-click a bookmark to open it. Right-click bookmarks, folders and tags for more options.

## Updates

Once a day, the app asks GitHub for a newer version. Click **Update available** at the bottom of the sidebar, then **Install and restart**. The download is checked, and your bookmarks are backed up first. The extension follows by itself.

## Your data

Everything is in `%APPDATA%\MoBe Bookmarks`, and the bookmarks are in `bookmarks.db`. **Export & backups…** opens the folder, restores a backup, and exports to HTML or JSON. The last 30 daily backups are kept, plus 20 others, and you can choose a second place for them.

Your bookmarks aren't sent to any service. The app only contacts the websites you saved (for icons, pictures, offline copies and link checks), the Wayback Machine when you rescue a link, and GitHub for updates. Each can be turned off or is only used when you ask.

## Build

Install [Rust](https://rustup.rs) 1.95 or newer, then:

```
cargo build --release
```

This makes both programs. See [DEVELOPING.md](https://github.com/MoBeReal/mobe-bookmarks/blob/main/docs/DEVELOPING.md) for the code and releases, and [CHANGELOG.md](https://github.com/MoBeReal/mobe-bookmarks/blob/main/CHANGELOG.md) for what's new in each version.

## License

[MIT](https://github.com/MoBeReal/mobe-bookmarks/blob/main/LICENSE)
