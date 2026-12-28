//! A folder is a matched pair of markers, not a playlist. In particular
//! deletion must never send the web player's recursive range removal.
use crate::player::RootlistEntry as Row;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Create {
        id: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        source: String,
        parent: Option<String>,
    },
    Dissolve(String),
}

pub fn new_id() -> String {
    format!("{:016x}", rand::random::<u64>())
}

fn bounds(rows: &[Row], key: &str) -> Option<(usize, usize)> {
    let mut found = None;
    for (i, row) in rows.iter().enumerate() {
        match row {
            Row::FolderStart { id, .. } if id == key => {
                let mut depth = 1;
                let end = rows[i + 1..].iter().position(|r| {
                    match r {
                        Row::FolderStart { .. } => depth += 1,
                        Row::FolderEnd => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })?;
                if found.replace((i, i + 1 + end)).is_some() {
                    return None;
                }
            }
            Row::Playlist(uri) if uri == key && found.replace((i, i)).is_some() => return None,
            _ => {}
        }
    }
    found
}

/// Skip the moving subtree and its current parent. Paths distinguish
/// folders with the same name under different parents.
pub fn destinations(rows: &[Row], source: &str, library: &str) -> Vec<(Option<String>, String)> {
    let Some((start, end)) = bounds(rows, source) else {
        return Vec::new();
    };
    let mut targets = vec![(None, library.to_owned())];
    let mut stack = Vec::new();
    let mut names = Vec::new();
    let mut parent = 0;
    for (i, row) in rows.iter().enumerate() {
        if i == start {
            parent = stack.last().copied().unwrap_or(0);
        }
        if (start..=end).contains(&i) {
            continue;
        }
        match row {
            Row::FolderStart { id, name } => {
                stack.push(targets.len());
                names.push(name.as_str());
                targets.push((Some(id.clone()), names.join(" / ")));
            }
            Row::FolderEnd => {
                stack.pop();
                names.pop();
            }
            Row::Playlist(_) => {}
        }
    }
    targets.remove(parent);
    targets
}

fn movement(rows: &[Row], source: &str, parent: Option<&str>) -> Option<(usize, usize, usize)> {
    let (start, end) = bounds(rows, source)?;
    let target = match parent {
        Some(id) => {
            let (i, j) = bounds(rows, id)?;
            if i == j {
                return None;
            }
            i + 1
        }
        None => 0,
    };
    (!(start..=end + 1).contains(&target)).then_some((start, end, target))
}

impl Edit {
    pub fn preview(&self, rows: &[Row]) -> Option<Vec<Row>> {
        let mut next = rows.to_vec();
        match self {
            Self::Create { id, name } => {
                if name.trim().is_empty()
                    || id.len() != 16
                    || !id.bytes().all(|b| b.is_ascii_hexdigit())
                    || bounds(rows, id).is_some()
                {
                    return None;
                }
                next.splice(
                    0..0,
                    [
                        Row::FolderStart {
                            id: id.clone(),
                            name: name.clone(),
                        },
                        Row::FolderEnd,
                    ],
                );
            }
            Self::Rename { id, name } => {
                let (i, _) = bounds(rows, id)?;
                let Row::FolderStart { name: old, .. } = &mut next[i] else {
                    return None;
                };
                if name.trim().is_empty() || name == old {
                    return None;
                }
                old.clone_from(name);
            }
            Self::Dissolve(id) => {
                let (i, j) = bounds(rows, id)?;
                if i == j {
                    return None;
                }
                next.remove(j);
                next.remove(i);
            }
            Self::Move { source, parent } => {
                let (i, j, k) = movement(rows, source, parent.as_deref())?;
                if k < i {
                    next[k..=j].rotate_right(j - i + 1);
                } else {
                    next[i..k].rotate_left(j - i + 1);
                }
            }
        }
        Some(next)
    }
}

#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::{
        api::ApiError, free_playlist_edits::rootlist_query, free_reads::answer, web_player::Reader,
    };
    use serde_json::{Value, json};

    // Unlike display parsing, reject partial, repaired and ambiguous trees.
    fn checked_rows(v: &Value) -> Option<Vec<Row>> {
        let list = &v["contents"];
        let items = list["items"].as_array()?;
        if list["pos"] != 0
            || list["truncated"] != false
            || v["length"].as_u64()? != items.len() as u64
        {
            return None;
        }
        let mut stack = Vec::new();
        let mut ids = std::collections::HashSet::new();
        let mut uris = Vec::new();
        for item in items {
            let uri = item["uri"].as_str()?;
            if let Some(start) = uri.strip_prefix("spotify:start-group:") {
                let id = start.split(':').next()?;
                if id.is_empty()
                    || !id.bytes().all(|b| b.is_ascii_alphanumeric())
                    || !ids.insert(id)
                {
                    return None;
                }
                stack.push(id);
            } else if let Some(end) = uri.strip_prefix("spotify:end-group:") {
                if stack.pop() != Some(end) {
                    return None;
                }
            } else if !uri.starts_with("spotify:playlist:") {
                return None;
            }
            uris.push(uri.to_owned());
        }
        stack
            .is_empty()
            .then(|| crate::player::parse_rootlist(&uris))
    }

    fn change(v: &Value, account: &str, edit: &Edit, now: i64) -> Option<Value> {
        let rows = checked_rows(v)?;
        let rev = v["revision"].as_str().filter(|r| !r.is_empty())?;
        edit.preview(&rows)?;
        let marker = |id: &str, name: &str| {
            format!(
                "spotify:start-group:{id}:{}",
                urlencoding::encode(name).replace("%20", "+")
            )
        };
        let item = |uri: String| json!({"uri":uri,"attributes":{"timestamp":now.to_string()}});
        // A removal accepts a marker id only. Neither a playlist URI nor an
        // index or item count can reach REM, even for a nonempty folder.
        let remove = |id: &str| json!({"kind":"REM","rem":{"itemsAsKey":true,"items":[{"uri":format!("spotify:start-group:{id}")}]}});
        let ops = match edit {
            Edit::Create { id, name } => {
                json!([{"kind":"ADD","add":{"addFirst":true,"items":[item(marker(id,name)),item(format!("spotify:end-group:{id}"))]}}])
            }
            Edit::Dissolve(id) => {
                json!([{"kind":"REM","rem":{"itemsAsKey":true,"items":[{"uri":format!("spotify:end-group:{id}")},{"uri":format!("spotify:start-group:{id}")}]}}])
            }
            Edit::Rename { id, name } => {
                // Spotify swaps through a temporary start marker so the id
                // never occurs twice. The closing marker stays in place.
                let tmp = new_id();
                let add = |new: &str, before: &str| json!({"kind":"ADD","add":{"addBeforeItem":{"uri":format!("spotify:start-group:{before}")},"items":[item(marker(new,name))]}});
                json!([add(&tmp, id), remove(id), add(id, &tmp), remove(&tmp)])
            }
            Edit::Move { source, parent } => {
                let (i, j, k) = movement(&rows, source, parent.as_deref())?;
                json!([{"kind":"MOV","mov":{"fromIndex":i,"toIndex":k,"length":j-i+1,"items":[]}}])
            }
        };
        Some(
            json!({"playlistChanges":{"rootlist":account,"body":{"baseRevision":rev,"deltas":[{"ops":ops,"info":{"source":{"client":"WEBPLAYER"}}}]}}}),
        )
    }
    pub async fn apply(reader: &Reader, account: &str, edit: &Edit) -> Result<(), ApiError> {
        let read = rootlist_query(account);
        let v = answer(reader.query(&read).await)?;
        let failed = || ApiError::Decode("Folder change was not confirmed".into());
        let query = change(&v, account, edit, jiff::Timestamp::now().as_millisecond())
            .ok_or_else(failed)?;
        let expected = edit
            .preview(&checked_rows(&v).ok_or_else(failed)?)
            .ok_or_else(failed)?;
        let reply = answer(reader.query(&query).await)?;
        if reply.get("error").is_some() || reply.get("errors").is_some() {
            return Err(failed());
        }
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            if checked_rows(&answer(reader.query(&read).await)?).as_ref() == Some(&expected) {
                return Ok(());
            }
        }
        Err(failed())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        fn tree() -> Value {
            json!({"revision":"rev1","length":6,"contents":{"pos":0,"truncated":false,"items":[
            {"uri":"spotify:start-group:a:One"},{"uri":"spotify:playlist:x"},{"uri":"spotify:start-group:b:Two"},{"uri":"spotify:playlist:y"},{"uri":"spotify:end-group:b"},{"uri":"spotify:end-group:a"}]}})
        }
        #[test]
        fn dissolve_never_removes_playlists_or_nested_groups() {
            let v = tree();
            let edit = Edit::Dissolve("a".into());
            let next = edit.preview(&checked_rows(&v).unwrap()).unwrap();
            assert_eq!(next.len(), 4);
            assert!(matches!(next[1], Row::FolderStart { .. }));
            assert_eq!(next[0], Row::Playlist("spotify:playlist:x".into()));
            assert_eq!(next[2], Row::Playlist("spotify:playlist:y".into()));
            let q = change(&v, "person", &edit, 0).unwrap();
            assert_eq!(q["playlistChanges"]["body"]["baseRevision"], "rev1");
            assert_eq!(
                q.pointer("/playlistChanges/body/deltas/0/ops/0/rem")
                    .unwrap(),
                &json!({"itemsAsKey":true,"items":[{"uri":"spotify:end-group:a"},{"uri":"spotify:start-group:a"}]})
            );
            assert!(
                change(
                    &v,
                    "person",
                    &Edit::Dissolve("spotify:playlist:x".into()),
                    0
                )
                .is_none()
            );
        }
        #[test]
        fn partial_stale_and_mismatched_boundaries_are_refused() {
            for (path, bad) in [
                ("/length", json!(5)),
                ("/revision", json!("")),
                ("/contents/truncated", json!(true)),
                ("/contents/items/4/uri", json!("spotify:end-group:a")),
                (
                    "/contents/items/2/uri",
                    json!("spotify:start-group:a:Again"),
                ),
            ] {
                let mut v = tree();
                *v.pointer_mut(path).unwrap() = bad;
                assert!(change(&v, "person", &Edit::Dissolve("a".into()), 0).is_none());
            }
        }
        #[test]
        fn moves_are_whole_revisions_not_copies_and_cannot_form_cycles() {
            let v = tree();
            let mv = |src: &str, parent: Option<&str>| Edit::Move {
                source: src.into(),
                parent: parent.map(str::to_owned),
            };
            assert!(change(&v, "person", &mv("a", Some("b")), 0).is_none());
            let q = change(&v, "person", &mv("b", None), 0).unwrap();
            assert_eq!(
                q.pointer("/playlistChanges/body/deltas/0/ops/0/mov")
                    .unwrap(),
                &json!({"fromIndex":2,"length":3,"toIndex":0,"items":[]})
            );
            let next = mv("spotify:playlist:x", Some("b"))
                .preview(&checked_rows(&v).unwrap())
                .unwrap();
            assert_eq!(next[2], Row::Playlist("spotify:playlist:x".into()));
        }
        #[test]
        fn move_menu_lists_only_other_parents_and_skips_the_moving_tree() {
            let rows = checked_rows(&tree()).unwrap();
            let choices = |source| destinations(&rows, source, "Library");
            assert!(choices("a").is_empty());
            assert!(choices("missing").is_empty());
            assert_eq!(choices("b"), [(None, "Library".into())]);
            assert_eq!(
                choices("spotify:playlist:x"),
                [
                    (None, "Library".into()),
                    (Some("b".into()), "One / Two".into()),
                ]
            );
            for source in ["a", "b", "spotify:playlist:x", "spotify:playlist:y"] {
                for (parent, _) in choices(source) {
                    let edit = Edit::Move {
                        source: source.into(),
                        parent,
                    };
                    assert!(edit.preview(&rows).is_some());
                }
            }
        }
        #[test]
        fn create_and_rename_encode_marker_names() {
            let recording: Value =
                serde_json::from_str(include_str!("testdata/free/account-rootlist.json")).unwrap();
            assert_eq!(checked_rows(&recording).unwrap().len(), 2);
            let id = "0123456789abcdef".to_owned();
            let name = "A + B".to_owned();
            let q = change(
                &tree(),
                "person",
                &Edit::Create {
                    id,
                    name: name.clone(),
                },
                123,
            )
            .unwrap();
            assert_eq!(
                q.pointer("/playlistChanges/body/deltas/0/ops/0/add/items/0/uri")
                    .unwrap(),
                "spotify:start-group:0123456789abcdef:A+%2B+B"
            );
            let rename = change(
                &tree(),
                "person",
                &Edit::Rename {
                    id: "b".into(),
                    name,
                },
                123,
            )
            .unwrap();
            assert!(!rename.to_string().contains("spotify:playlist:"));
        }
    }
}
#[cfg(free_helper)]
pub use wire::apply;
