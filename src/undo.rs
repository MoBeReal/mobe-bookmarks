//! Undo and redo: what a change did is worked out by comparing the library before and after it,
//! so every kind of change can be undone the same way.

use std::collections::{HashMap, HashSet};

use rusqlite::params;

use crate::db::{Bookmark, Collection, Db, Folder, Id, Library, SavedSearch, Tag, connect, decline, write_items};

/// Something before and after a change. None: it didn't exist.
type Pair<T> = (Option<T>, Option<T>);

/// Everything one change did.
#[derive(Clone, Debug, Default)]
pub struct Change {
    bookmarks: Vec<Pair<Bookmark>>,
    folders: Vec<Pair<Folder>>,
    tags: Vec<Pair<Tag>>,
    searches: Vec<Pair<SavedSearch>>,
    collections: Vec<Pair<Collection>>,
}

fn pairs<'a, T: Clone + 'a>(
    before: impl Iterator<Item = &'a T>,
    after: impl Iterator<Item = &'a T>,
    id: impl Fn(&T) -> Id,
    same: impl Fn(&T, &T) -> bool,
) -> Vec<Pair<T>> {
    let mut old: HashMap<Id, &T> = before.map(|x| (id(x), x)).collect();
    let mut out = Vec::new();
    for new in after {
        match old.remove(&id(new)) {
            Some(o) if same(o, new) => {}
            o => out.push((o.cloned(), Some(new.clone()))),
        }
    }
    out.extend(old.into_values().map(|o| (Some(o.clone()), None)));
    out
}

fn tag_set(b: &Bookmark) -> HashSet<Id> {
    b.tag_ids.iter().copied().collect()
}

/// Equal, whatever order the tags were read in.
fn same_bookmark(a: &Bookmark, b: &Bookmark) -> bool {
    if a.tag_ids == b.tag_ids {
        return a == b;
    }
    tag_set(a) == tag_set(b) && *a == Bookmark { tag_ids: a.tag_ids.clone(), ..b.clone() }
}

/// The address, and what the last link check said about it: these belong together.
type Link<'a> = (&'a str, crate::db::LinkStatus, Option<i64>, Option<&'a str>, Option<&'a str>, Option<&'a str>);

fn link(b: &Bookmark) -> Link<'_> {
    (
        &b.url,
        b.link_status,
        b.last_checked,
        b.check_detail.as_deref(),
        b.final_url.as_deref(),
        b.original_url.as_deref(),
    )
}

impl Change {
    pub fn between(before: &Library, after: &Library) -> Self {
        Change {
            bookmarks: pairs(
                before.items().chain(&before.trash_bookmarks),
                after.items().chain(&after.trash_bookmarks),
                |b| b.id,
                same_bookmark,
            ),
            folders: pairs(
                before.folders.iter().chain(&before.trash_folders),
                after.folders.iter().chain(&after.trash_folders),
                |f| f.id,
                |a, b| a == b,
            ),
            tags: pairs(before.tags.iter(), after.tags.iter(), |t| t.id, |a, b| a == b),
            searches: pairs(before.searches.iter(), after.searches.iter(), |s| s.id, |a, b| a == b),
            collections: pairs(
                before.collections.iter().chain(&before.trash_collections),
                after.collections.iter().chain(&after.trash_collections),
                |c| c.id,
                |a, b| a == b,
            ),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.bookmarks.is_empty()
            && self.folders.is_empty()
            && self.tags.is_empty()
            && self.searches.is_empty()
            && self.collections.is_empty()
    }
}

impl Db {
    /// Puts back what `change` changed. Anything that was changed again since then (by a link
    /// check or from the browser, say) is left as it is now. Bookmarks the change added go to
    /// the Trash, never away for good.
    ///
    /// Returns false if something that was deleted couldn't get its old id back: other changes
    /// that mention it can't be undone any more.
    pub fn revert(&mut self, change: &Change) -> rusqlite::Result<bool> {
        let lib = self.load()?;
        let batch = self.next_batch();
        let tx = self.conn.transaction()?;
        let mut same_ids = true;

        // ---- tags ----
        let mut new_tag: HashMap<Id, Id> = HashMap::new();
        for pair in &change.tags {
            match pair {
                (Some(old), None) => {
                    let id = if let Some(t) = lib.tags.iter().find(|t| t.name.eq_ignore_ascii_case(&old.name)) {
                        t.id
                    } else {
                        let id = lib.tag(old.id).is_none().then_some(old.id);
                        tx.execute(
                            "INSERT INTO tags (id, name, color) VALUES (?1, ?2, ?3)",
                            params![id, old.name, old.color as i64],
                        )?;
                        tx.last_insert_rowid()
                    };
                    same_ids &= id == old.id;
                    new_tag.insert(old.id, id);
                }
                (Some(old), Some(new)) if lib.tag(old.id) == Some(new) => {
                    // The old name may have been given to another tag meanwhile; then it stays as it is.
                    tx.execute(
                        "UPDATE OR IGNORE tags SET name = ?1, color = ?2 WHERE id = ?3",
                        params![old.name, old.color as i64, old.id],
                    )?;
                }
                _ => {}
            }
        }

        // ---- saved searches ----
        for pair in &change.searches {
            let now = |id: Id| lib.searches.iter().find(|s| s.id == id);
            match pair {
                (Some(old), None) => {
                    let id = now(old.id).is_none().then_some(old.id);
                    tx.execute(
                        "INSERT INTO searches (id, name, query) VALUES (?1, ?2, ?3)",
                        params![id, old.name, old.query],
                    )?;
                    same_ids &= id.is_some();
                }
                (Some(old), Some(new)) if now(old.id) == Some(new) => {
                    tx.execute(
                        "UPDATE searches SET name = ?1, query = ?2 WHERE id = ?3",
                        params![old.name, old.query, old.id],
                    )?;
                }
                (None, Some(new)) if now(new.id) == Some(new) => {
                    tx.execute("DELETE FROM searches WHERE id = ?1", [new.id])?;
                }
                _ => {}
            }
        }

        // ---- folders ----
        let mut folder_ids: HashSet<Id> = lib.folders.iter().chain(&lib.trash_folders).map(|f| f.id).collect();
        let mut new_folder: HashMap<Id, Id> = HashMap::new();
        for pair in &change.folders {
            if let (Some(old), None) = pair {
                let id = (!folder_ids.contains(&old.id)).then_some(old.id);
                tx.execute(
                    "INSERT INTO folders (id, name, deleted_at) VALUES (?1, ?2, ?3)",
                    params![id, old.name, old.deleted_at],
                )?;
                let id = tx.last_insert_rowid();
                same_ids &= id == old.id;
                folder_ids.insert(id);
                new_folder.insert(old.id, id);
            }
        }
        // Where a folder is now; the top level (or Unsorted) if it is gone.
        let place = |f: Option<Id>| f.map(|f| *new_folder.get(&f).unwrap_or(&f)).filter(|f| folder_ids.contains(f));
        for pair in &change.folders {
            match pair {
                (Some(old), None) => {
                    tx.execute(
                        "UPDATE folders SET parent_id = ?1 WHERE id = ?2",
                        params![place(old.parent_id), place(Some(old.id))],
                    )?;
                }
                (Some(old), Some(new)) => {
                    let Some(now) = lib.folder_any(old.id) else { continue };
                    if old.name != new.name && now.name == new.name {
                        tx.execute("UPDATE folders SET name = ?1 WHERE id = ?2", params![old.name, old.id])?;
                    }
                    if old.parent_id != new.parent_id && now.parent_id == new.parent_id {
                        tx.execute(
                            "UPDATE folders SET parent_id = ?1 WHERE id = ?2",
                            params![place(old.parent_id), old.id],
                        )?;
                    }
                    if old.deleted_at != new.deleted_at && now.deleted_at == new.deleted_at {
                        tx.execute(
                            "UPDATE folders SET deleted_at = ?1 WHERE id = ?2",
                            params![old.deleted_at, old.id],
                        )?;
                    }
                }
                _ => {}
            }
        }

        // ---- bookmarks ----
        let current: HashMap<Id, &Bookmark> = lib.items().chain(&lib.trash_bookmarks).map(|b| (b.id, b)).collect();
        for pair in &change.bookmarks {
            let (old, new) = match pair {
                (Some(old), Some(new)) => (old, new),
                (None, Some(new)) => {
                    tx.execute(
                        "UPDATE bookmarks SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                        [batch, new.id],
                    )?;
                    continue;
                }
                _ => continue,
            };
            let Some(now) = current.get(&old.id) else { continue };
            if old.folder_id != new.folder_id && now.folder_id == new.folder_id {
                tx.execute("UPDATE bookmarks SET folder_id = ?1 WHERE id = ?2", params![place(old.folder_id), old.id])?;
            }
            if old.position != new.position && now.position == new.position {
                tx.execute("UPDATE bookmarks SET position = ?1 WHERE id = ?2", [old.position, old.id])?;
            }
            if old.title != new.title && now.title == new.title {
                tx.execute("UPDATE bookmarks SET title = ?1 WHERE id = ?2", params![old.title, old.id])?;
            }
            if old.notes != new.notes && now.notes == new.notes {
                tx.execute("UPDATE bookmarks SET notes = ?1 WHERE id = ?2", params![old.notes, old.id])?;
            }
            if old.read_state != new.read_state && now.read_state == new.read_state {
                tx.execute("UPDATE bookmarks SET read_state = ?1 WHERE id = ?2", [old.read_state.to_i64(), old.id])?;
            }
            if old.looked_at != new.looked_at && now.looked_at == new.looked_at {
                tx.execute("UPDATE bookmarks SET looked_at = ?1 WHERE id = ?2", params![old.looked_at, old.id])?;
            }
            if old.deleted_at != new.deleted_at && now.deleted_at == new.deleted_at {
                tx.execute("UPDATE bookmarks SET deleted_at = ?1 WHERE id = ?2", params![old.deleted_at, old.id])?;
            }
            // With another address, what a check said since then was about the wrong page.
            let link_untouched = if old.url != new.url { now.url == new.url } else { link(now) == link(new) };
            if link(old) != link(new) && link_untouched {
                tx.execute(
                    "UPDATE bookmarks SET url = ?1, link_status = ?2, last_checked = ?3, check_detail = ?4,
                         final_url = ?5, original_url = ?6
                     WHERE id = ?7",
                    params![
                        old.url,
                        old.link_status.to_i64(),
                        old.last_checked,
                        old.check_detail,
                        old.final_url,
                        old.original_url,
                        old.id
                    ],
                )?;
            }
            let (had, has) = (tag_set(old), tag_set(new));
            for t in has.difference(&had) {
                tx.execute("DELETE FROM bookmark_tags WHERE bookmark_id = ?1 AND tag_id = ?2", [old.id, *t])?;
            }
            for t in had.difference(&has) {
                // Only if the tag (still) exists.
                tx.execute(
                    "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) SELECT ?1, id FROM tags WHERE id = ?2",
                    [old.id, *new_tag.get(t).unwrap_or(t)],
                )?;
            }
            // Both ends of a connection say the same, so doing this twice changes nothing.
            for c in new.connected.iter().filter(|c| !old.connected.contains(c)) {
                tx.execute("DELETE FROM connections WHERE a = ?1 AND b = ?2", [old.id.min(*c), old.id.max(*c)])?;
            }
            for c in old.connected.iter().filter(|c| !new.connected.contains(c)) {
                connect(&tx, old.id, *c)?;
            }
        }

        // ---- collections ----
        for pair in &change.collections {
            let now = |id: Id| lib.collections.iter().chain(&lib.trash_collections).find(|c| c.id == id);
            match pair {
                (Some(old), None) => {
                    let id = now(old.id).is_none().then_some(old.id);
                    tx.execute(
                        "INSERT INTO collections (id, name, about, color, deleted_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![id, old.name, old.about, old.color as i64, old.deleted_at],
                    )?;
                    write_items(&tx, tx.last_insert_rowid(), &old.items)?;
                    same_ids &= id.is_some();
                }
                (Some(old), Some(new)) => {
                    let Some(now) = now(old.id) else { continue };
                    if (&old.name, &old.about, old.color) != (&new.name, &new.about, new.color)
                        && (&now.name, &now.about, now.color) == (&new.name, &new.about, new.color)
                    {
                        tx.execute(
                            "UPDATE collections SET name = ?1, about = ?2, color = ?3 WHERE id = ?4",
                            params![old.name, old.about, old.color as i64, old.id],
                        )?;
                    }
                    if old.deleted_at != new.deleted_at && now.deleted_at == new.deleted_at {
                        tx.execute(
                            "UPDATE collections SET deleted_at = ?1 WHERE id = ?2",
                            params![old.deleted_at, old.id],
                        )?;
                    }
                    if old.items != new.items && now.items == new.items {
                        write_items(&tx, old.id, &old.items)?;
                    }
                    for b in new.declined.iter().filter(|b| !old.declined.contains(b)) {
                        let sql = "DELETE FROM collection_declined WHERE collection_id = ?1 AND bookmark_id = ?2";
                        tx.execute(sql, [old.id, *b])?;
                    }
                    for b in old.declined.iter().filter(|b| !new.declined.contains(b)) {
                        decline(&tx, old.id, *b)?;
                    }
                }
                // Only what was put together goes; what is in it stays.
                (None, Some(new)) if now(new.id) == Some(new) => {
                    tx.execute("DELETE FROM collections WHERE id = ?1", [new.id])?;
                }
                _ => {}
            }
        }

        // ---- what the change created ----
        // Folders go if nothing is left in them, inner ones first; those that still hold what went
        // to the Trash just now go there too. If anything else was put in one, it stays.
        let mut created: Vec<Id> =
            change.folders.iter().filter(|p| p.0.is_none()).filter_map(|p| p.1.as_ref()).map(|f| f.id).collect();
        for sql in [
            "DELETE FROM folders WHERE id = ?1 AND ?2 > 0
                 AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE folder_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM folders WHERE parent_id = ?1)",
            "UPDATE folders SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL
                 AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE folder_id = ?1 AND deleted_at IS NULL)
                 AND NOT EXISTS (SELECT 1 FROM folders WHERE parent_id = ?1 AND deleted_at IS NULL)",
        ] {
            loop {
                let mut left = Vec::new();
                for id in &created {
                    if tx.execute(sql, [*id, batch])? == 0 {
                        left.push(*id);
                    }
                }
                let progress = left.len() < created.len();
                created = left;
                if !progress {
                    break;
                }
            }
        }
        for new in change.tags.iter().filter(|p| p.0.is_none()).filter_map(|p| p.1.as_ref()) {
            tx.execute(
                "DELETE FROM tags WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM bookmark_tags WHERE tag_id = ?1)",
                [new.id],
            )?;
        }
        tx.commit()?;
        Ok(same_ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{BookmarkInput, CollectionItem, LinkStatus, ReadState};

    /// Everything that can be compared, in a fixed order.
    #[allow(clippy::type_complexity)]
    fn picture(db: &Db) -> (Vec<Bookmark>, Vec<Folder>, Vec<Tag>, Vec<SavedSearch>, Vec<Collection>) {
        let lib = db.load().unwrap();
        let mut b: Vec<Bookmark> = lib.bookmarks.into_iter().chain(lib.notes).chain(lib.trash_bookmarks).collect();
        b.iter_mut().for_each(|b| b.tag_ids.sort());
        b.sort_by_key(|b| b.id);
        let mut f: Vec<Folder> = lib.folders.into_iter().chain(lib.trash_folders).collect();
        f.sort_by_key(|f| f.id);
        let mut c: Vec<Collection> = lib.collections.into_iter().chain(lib.trash_collections).collect();
        c.sort_by_key(|c| c.id);
        (b, f, lib.tags, lib.searches, c)
    }

    fn sample_db(name: &str) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("mobe-undo-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = Db::open(&path).unwrap();
        db.seed_samples().unwrap();
        (db, path)
    }

    /// Does something; returns the change.
    fn doing(db: &mut Db, f: impl FnOnce(&mut Db)) -> Change {
        let before = db.load().unwrap();
        f(db);
        Change::between(&before, &db.load().unwrap())
    }

    #[test]
    fn every_kind_of_change_goes_back_and_forth() {
        let (mut db, path) = sample_db("all");
        let lib = db.load().unwrap();
        let ids: Vec<Id> = lib.bookmarks.iter().map(|b| b.id).take(4).collect();
        let gaming = lib.folders.iter().find(|f| f.name == "Gaming").unwrap().id;
        let news = lib.folders.iter().find(|f| f.name == "News").unwrap().id;
        let used = lib.tags.iter().find(|t| lib.bookmarks.iter().any(|b| b.tag_ids.contains(&t.id))).unwrap().clone();
        let moved_link = crate::linkcheck::CheckResult {
            id: ids[1],
            status: LinkStatus::Moved,
            code: Some(301),
            final_url: Some("https://new.example/".into()),
            detail: "Moved".into(),
        };
        db.save_link_results(&[moved_link]).unwrap();
        let search = db.add_search("Rust games", "rust tag:games").unwrap();
        let collection = db.add_collection("Winter", "About", 2, &ids[..2]).unwrap();
        let turned: Vec<CollectionItem> = [Some(ids[1]), None, Some(ids[0])]
            .map(|bookmark| CollectionItem { bookmark, text: "words".into() })
            .to_vec();
        let turned = &turned;
        let tag_ids: Vec<Id> = lib.tags.iter().map(|t| t.id).collect();
        let all: &[Id] = &lib.bookmarks.iter().map(|b| b.id).collect::<Vec<_>>();
        type Step<'a> = (&'a str, Box<dyn Fn(&mut Db) + 'a>);
        let i = &ids;
        let steps: Vec<Step> = vec![
            ("move", Box::new(move |db| db.move_bookmarks(i, None).unwrap())),
            ("order", Box::new(move |db| db.set_order(Some(news), &[i[3], i[0], i[1]]).unwrap())),
            ("read", Box::new(move |db| db.set_read_state(i, ReadState::Read).unwrap())),
            (
                "tag",
                Box::new(move |db| {
                    db.add_tag_to(i, used.id).unwrap();
                }),
            ),
            ("tag name", Box::new(move |db| db.update_tag(used.id, "Zzz", 3).unwrap())),
            ("tags merged", Box::new(move |db| db.merge_tags(&tag_ids, used.id).unwrap())),
            (
                "tag taken off",
                Box::new(move |db| {
                    db.remove_tag_from(all, used.id).unwrap();
                }),
            ),
            ("tag gone", Box::new(move |db| db.delete_tag(used.id).unwrap())),
            (
                "search",
                Box::new(move |db| {
                    db.add_search("New", "is:unread").unwrap();
                }),
            ),
            ("search changed", Box::new(move |db| db.update_search(search, "Other", "x").unwrap())),
            ("search gone", Box::new(move |db| db.delete_search(search).unwrap())),
            (
                "collection",
                Box::new(move |db| {
                    db.add_collection("New", "", 0, i).unwrap();
                }),
            ),
            (
                "added to collection",
                Box::new(move |db| {
                    db.add_to_collection(collection, i).unwrap();
                }),
            ),
            ("collection arranged", Box::new(move |db| db.set_collection_items(collection, turned).unwrap())),
            ("taken out of collection", Box::new(move |db| db.remove_from_collection(collection, &i[..1]).unwrap())),
            ("suggestion declined", Box::new(move |db| db.decline_suggestion(collection, i[3]).unwrap())),
            ("looked at", Box::new(move |db| db.keep_looked_at(i).unwrap())),
            ("collection changed", Box::new(move |db| db.update_collection(collection, "Summer", "", 1).unwrap())),
            ("collection gone", Box::new(move |db| db.trash_collection(collection).unwrap())),
            (
                "connected",
                Box::new(move |db| {
                    db.connect_all(i).unwrap();
                }),
            ),
            ("connected otherwise", Box::new(move |db| db.set_connections(i[1], &[i[3]]).unwrap())),
            (
                "new folder",
                Box::new(move |db| {
                    db.new_folder_with(Some(gaming), "Fresh", i).unwrap();
                }),
            ),
            ("folder name", Box::new(move |db| db.rename_folder(gaming, "Games").unwrap())),
            ("folder place", Box::new(move |db| db.move_folder(news, Some(gaming)).unwrap())),
            (
                "trash",
                Box::new(move |db| {
                    db.trash_bookmarks(i).unwrap();
                }),
            ),
            (
                "trash folder",
                Box::new(move |db| {
                    db.trash_folder(gaming, false).unwrap();
                }),
            ),
            (
                "keep",
                Box::new(move |db| {
                    db.trash_folder(gaming, true).unwrap();
                }),
            ),
            (
                "address",
                Box::new(move |db| {
                    db.use_new_addresses(i).unwrap();
                }),
            ),
            (
                "shorten",
                Box::new(move |db| {
                    db.shorten_addresses(&[(i[0], "https://short.example/".into())]).unwrap();
                }),
            ),
            ("link ok", Box::new(move |db| db.mark_links_ok(i).unwrap())),
            (
                "edit",
                Box::new(move |db| {
                    let b = BookmarkInput {
                        folder_id: Some(news),
                        title: "Other".into(),
                        url: "https://other.example/".into(),
                        notes: "n".into(),
                        read_state: ReadState::Unread,
                        tag_ids: vec![],
                    };
                    db.update_bookmark(i[1], &b).unwrap()
                }),
            ),
        ];
        for (name, step) in &steps {
            let before = picture(&db);
            let change = doing(&mut db, step);
            assert!(!change.is_empty(), "{name}");
            let after = picture(&db);
            let back = doing(&mut db, |db| assert!(db.revert(&change).unwrap()));
            assert_eq!(picture(&db), before, "undo {name}");
            db.revert(&back).unwrap();
            assert_eq!(picture(&db), after, "redo {name}");
            db.revert(&change).unwrap();
            assert_eq!(picture(&db), before, "undo {name} again");
        }
        // All of them in a row, then all the way back.
        let before = picture(&db);
        let changes: Vec<Change> = steps.iter().map(|(_, step)| doing(&mut db, step)).collect();
        for c in changes.iter().rev() {
            db.revert(c).unwrap();
        }
        assert_eq!(picture(&db), before);
        drop(steps);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn what_was_added_goes_to_the_trash() {
        let (mut db, path) = sample_db("added");
        let change = doing(&mut db, |db| {
            let outer = db.add_folder(None, "Outer").unwrap();
            db.add_folder(Some(outer), "Empty").unwrap();
            let pages = [("A".to_string(), "https://a.example/".to_string())];
            db.add_folder_of_pages(Some(outer), "Inner", &pages, ReadState::None).unwrap();
        });
        let with = picture(&db);
        let back = doing(&mut db, |db| assert!(db.revert(&change).unwrap()));
        let lib = db.load().unwrap();
        assert!(lib.folders.iter().all(|f| !["Outer", "Inner", "Empty"].contains(&f.name.as_str())));
        assert_eq!(lib.trash_bookmarks.len(), 1);
        assert_eq!(lib.trash_top_folders().len(), 1);
        assert_eq!(lib.trash_folder_count(lib.trash_top_folders()[0].id), 1);
        db.revert(&back).unwrap();
        assert_eq!(picture(&db), with);

        // Something was put in the new folder since: it stays.
        let inner = db.load().unwrap().folders.iter().find(|f| f.name == "Inner").unwrap().id;
        db.add_folder_of_pages(Some(inner), "Later", &[("B".into(), "https://b.example/".into())], ReadState::None)
            .unwrap();
        db.revert(&change).unwrap();
        let lib = db.load().unwrap();
        assert!(lib.folder(inner).is_some());
        assert!(lib.bookmarks.iter().any(|b| b.title == "B"));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn later_changes_are_kept() {
        let (mut db, path) = sample_db("later");
        let id = db.load().unwrap().bookmarks[0].id;
        let (title, url) = db.load().unwrap().bookmark(id).map(|b| (b.title.clone(), b.url.clone())).unwrap();
        let input = |title: &str, notes: &str| BookmarkInput {
            folder_id: None,
            title: title.into(),
            url: url.clone(),
            notes: notes.into(),
            read_state: ReadState::None,
            tag_ids: vec![],
        };
        let change = doing(&mut db, |db| db.update_bookmark(id, &input("Mine", "x")).unwrap());
        // From the browser, meanwhile:
        db.update_bookmark(id, &input("Theirs", "x")).unwrap();
        db.revert(&change).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmark(id).unwrap().title, "Theirs");
        assert_ne!(lib.bookmark(id).unwrap().notes, "x");
        assert_ne!(title, "Theirs");

        // A deleted tag whose id was given to another one comes back under a new id.
        let lib = db.load().unwrap();
        let last = lib.tags.iter().max_by_key(|t| t.id).unwrap().clone();
        db.add_tag_to(&[id], last.id).unwrap();
        let change = doing(&mut db, |db| db.delete_tag(last.id).unwrap());
        assert_eq!(db.add_tag("Newcomer", 0).unwrap(), last.id);
        assert!(!db.revert(&change).unwrap());
        let lib = db.load().unwrap();
        let back = lib.tags.iter().find(|t| t.name == last.name).unwrap();
        assert_ne!(back.id, last.id);
        assert!(lib.bookmark(id).unwrap().tag_ids.contains(&back.id));
        assert!(!lib.bookmark(id).unwrap().tag_ids.contains(&last.id));
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
