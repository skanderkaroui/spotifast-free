//! Playlist edits for a Spotify Free account, made as Spotify's own web
//! player makes them (see `free_reads`): songs are added, moved and removed
//! with the player's pathfinder mutations, which name rows by their `uid`
//! from `fetchPlaylist`, and a playlist is created, renamed, described and
//! listed on the profile through the playlist service, as JSON changes the
//! page posts with its own sign-in (`playlistChanges` in Diagnostics.js).
//! Each answer has the shape the Web API's answer has for Premium, and the
//! playlist's new revision is reported as its snapshot.

use serde_json::{Value, json};

use crate::api::ApiError;
use crate::api::models::{Owner, Playlist, RangeMove};
use crate::backend::{ApiRequest, ApiResponse};
use crate::free_reads as free;
use crate::session_reads::RemovedRow;

/// The web player's playlist mutations share one persisted query.
const MUTATION: &str = "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a";
/// Rows read per `fetchPlaylist` page when the whole list is needed.
const PAGE: u32 = 100;

/// Answers `request` for a Free sign-in, or `None` when this module does
/// not cover it.
pub async fn handle(
    reader: &crate::web_player::Reader,
    account: Option<&str>,
    request: &ApiRequest,
) -> Option<ApiResponse> {
    Some(match request {
        ApiRequest::CopyPlaylist { id, generation } => ApiResponse::CopyPlaylist {
            id: id.clone(),
            generation: *generation,
            result: crate::free_playlist_copy::read(reader, id).await,
        },
        ApiRequest::Curate {
            id,
            generation,
            query,
        } => ApiResponse::Curate {
            id: id.clone(),
            generation: *generation,
            result: ask(reader, crate::free_curation::web::query(query))
                .await
                .and_then(|body| crate::free_curation::web::parse(query, &body)),
        },
        ApiRequest::PlaylistAccess {
            id,
            generation,
            change,
        } => ApiResponse::PlaylistAccess {
            id: id.clone(),
            generation: *generation,
            result: crate::free_access::web::run(reader, account, id, change).await,
        },
        ApiRequest::AddToPlaylist {
            playlist_id,
            playlist_name,
            uris,
            position,
        } => ApiResponse::PlaylistItemsChanged {
            id: playlist_id.clone(),
            message: format!("Added to {playlist_name}"),
            added: true,
            result: add(reader, playlist_id, uris, *position).await,
        },
        ApiRequest::RemoveFromPlaylist {
            playlist_id, uris, ..
        } => ApiResponse::PlaylistItemsChanged {
            id: playlist_id.clone(),
            message: "Removed from playlist".to_string(),
            added: false,
            result: remove_songs(reader, playlist_id, uris).await,
        },
        ApiRequest::ReorderPlaylist {
            playlist_id, moves, ..
        } => ApiResponse::PlaylistItemsChanged {
            id: playlist_id.clone(),
            message: String::new(),
            added: false,
            result: reorder(reader, playlist_id, moves).await,
        },
        ApiRequest::PlaylistHolds { id, uri } => ApiResponse::PlaylistHolds {
            id: id.clone(),
            uri: uri.clone(),
            result: rows(reader, id)
                .await
                .map(|list| list.rows.iter().any(|row| row.uri == *uri)),
        },
        // Both ways of asking read the playlist's own picture, which the
        // web player has as soon as Spotify makes it.
        ApiRequest::PlaylistCover { id, .. } => ApiResponse::PlaylistCover {
            id: id.clone(),
            result: ask(reader, free::playlist_query(&playlist_uri(id), 0, 1))
                .await
                .and_then(|body| free::playlist(&body))
                .map(|playlist| playlist.images),
        },
        ApiRequest::CheckPlaylistDuplicates {
            playlist_id,
            playlist_name,
            items,
            position,
        } => {
            let uris: Vec<String> = items.iter().map(|item| item.uri().to_string()).collect();
            ApiResponse::PlaylistDuplicatesChecked {
                result: rows(reader, playlist_id).await.map(|list| {
                    uris.iter()
                        .filter(|uri| list.rows.iter().any(|row| row.uri == **uri))
                        .cloned()
                        .collect()
                }),
                playlist_id: playlist_id.clone(),
                playlist_name: playlist_name.clone(),
                items: items.clone(),
                position: *position,
            }
        }
        ApiRequest::CreatePlaylist {
            name,
            public,
            description,
        } => {
            ApiResponse::PlaylistCreated(create(reader, account, name, *public, description).await)
        }
        ApiRequest::UpdatePlaylist {
            id,
            name,
            description,
            public,
        } => ApiResponse::PlaylistUpdated {
            id: id.clone(),
            result: update(
                reader,
                account,
                id,
                name.as_deref(),
                description.as_deref(),
                *public,
            )
            .await,
        },
        ApiRequest::UploadPlaylistCover {
            id,
            request,
            previous_urls,
            cover,
        } => ApiResponse::PlaylistCoverUploaded {
            id: id.clone(),
            request: *request,
            previous_urls: previous_urls.clone(),
            cover: cover.clone(),
            result: upload_cover(reader, id, &cover.encoded).await,
        },
        _ => return None,
    })
}

fn playlist_uri(id: &str) -> String {
    format!("spotify:playlist:{id}")
}

async fn ask(reader: &crate::web_player::Reader, query: Value) -> Result<Value, ApiError> {
    free::answer(reader.query(&query).await)
}

/// One row of a playlist as the web player names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub uid: String,
    pub uri: String,
}

/// Every row of a playlist and the revision they were read at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub revision: Option<String>,
    pub rows: Vec<Row>,
    pub total: u32,
}

/// The rows of one `fetchPlaylist` page, its revision and the list's size.
pub fn page_rows(body: &Value) -> Result<Rows, ApiError> {
    let list = body
        .pointer("/data/playlistV2")
        .filter(|list| list.get("content").is_some())
        .ok_or_else(|| ApiError::Decode("Spotify sent no playlist".into()))?;
    let rows = list
        .pointer("/content/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            Some(Row {
                uid: row.get("uid")?.as_str()?.to_owned(),
                uri: row
                    .pointer("/itemV2/data/uri")
                    .or_else(|| row.pointer("/itemV2/uri"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect();
    Ok(Rows {
        revision: list
            .get("revisionId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        rows,
        total: free::u32_at(list, "/content/totalCount").unwrap_or_default(),
    })
}

/// Every row of the playlist, page by page from one revision: a list
/// edited between pages is refused rather than read half old, half new.
async fn rows(reader: &crate::web_player::Reader, id: &str) -> Result<Rows, ApiError> {
    let mut all = Rows::default();
    loop {
        let offset = u32::try_from(all.rows.len()).unwrap_or(u32::MAX);
        let page = page_rows(
            &ask(
                reader,
                free::playlist_query(&playlist_uri(id), offset, PAGE),
            )
            .await?,
        )?;
        if offset == 0 {
            all.revision = page.revision;
        } else if page.revision != all.revision {
            return Err(changed());
        }
        all.total = page.total;
        let empty = page.rows.is_empty();
        all.rows.extend(page.rows);
        if empty || all.rows.len() as u32 >= all.total {
            return Ok(all);
        }
    }
}

fn changed() -> ApiError {
    ApiError::Status {
        status: 409,
        message: "The playlist changed meanwhile. Check it and try again.".into(),
    }
}

/// The playlist's revision now, which the app keeps as its snapshot.
async fn revision(
    reader: &crate::web_player::Reader,
    id: &str,
) -> Result<Option<String>, ApiError> {
    Ok(page_rows(&ask(reader, free::playlist_query(&playlist_uri(id), 0, 1)).await?)?.revision)
}

/// Where new or moved rows go, as the web player names it.
fn position(move_type: &str, from_uid: Option<&str>) -> Value {
    json!({"moveType": move_type, "fromUid": from_uid})
}

/// `addToPlaylist`: `uris` at the end, or before the row at `before`.
pub fn add_query(playlist_id: &str, uris: &[String], before: Option<&str>, top: bool) -> Value {
    let new_position = match (top, before) {
        (true, _) => position("TOP_OF_PLAYLIST", None),
        (false, Some(uid)) => position("BEFORE_UID", Some(uid)),
        (false, None) => position("BOTTOM_OF_PLAYLIST", None),
    };
    free::persisted(
        "addToPlaylist",
        MUTATION,
        json!({
            "playlistUri": playlist_uri(playlist_id),
            "playlistItemUris": uris,
            "newPosition": new_position,
            "interactionId": null,
        }),
    )
}

/// `removeFromPlaylist`: exactly the rows named.
pub fn remove_query(playlist_id: &str, uids: &[String]) -> Value {
    free::persisted(
        "removeFromPlaylist",
        MUTATION,
        json!({"playlistUri": playlist_uri(playlist_id), "uids": uids}),
    )
}

/// `moveItemsInPlaylist`: the rows `uids` to the end, or before `before`.
pub fn move_query(playlist_id: &str, uids: &[String], before: Option<&str>) -> Value {
    let new_position = match before {
        Some(before) => position("BEFORE_UID", Some(before)),
        None => position("BOTTOM_OF_PLAYLIST", None),
    };
    free::persisted(
        "moveItemsInPlaylist",
        MUTATION,
        json!({"playlistUri": playlist_uri(playlist_id), "uids": uids, "newPosition": new_position}),
    )
}

async fn add(
    reader: &crate::web_player::Reader,
    id: &str,
    uris: &[String],
    at: Option<u32>,
) -> Result<Option<String>, ApiError> {
    if uris.is_empty() {
        return Ok(None);
    }
    let query = match at {
        None => add_query(id, uris, None, false),
        Some(0) => add_query(id, uris, None, true),
        Some(at) => {
            let list = rows(reader, id).await?;
            let before = list.rows.get(at as usize).map(|row| row.uid.as_str());
            add_query(id, uris, before, false)
        }
    };
    ask(reader, query).await?;
    revision(reader, id).await
}

/// Removes every copy of each song, as the Web API's removal by URI does.
async fn remove_songs(
    reader: &crate::web_player::Reader,
    id: &str,
    uris: &[String],
) -> Result<Option<String>, ApiError> {
    let list = rows(reader, id).await?;
    let uids: Vec<String> = list
        .rows
        .iter()
        .filter(|row| uris.contains(&row.uri))
        .map(|row| row.uid.clone())
        .collect();
    if uids.is_empty() {
        return Ok(list.revision);
    }
    ask(reader, remove_query(id, &uids)).await?;
    revision(reader, id).await
}

/// Makes `moves` in order, each counting the list as the one before left
/// it, as the Web API's playlist reorder does.
async fn reorder(
    reader: &crate::web_player::Reader,
    id: &str,
    moves: &[RangeMove],
) -> Result<Option<String>, ApiError> {
    let list = rows(reader, id).await?;
    let mut uids: Vec<String> = list.rows.iter().map(|row| row.uid.clone()).collect();
    let mut asked = false;
    for step in moves {
        let (start, before) = (step.start as usize, step.before as usize);
        let end = start + step.length as usize;
        let moved = uids.get(start..end).ok_or_else(changed)?.to_vec();
        if (start..=end).contains(&before) {
            continue;
        }
        let target = uids.get(before).cloned();
        ask(reader, move_query(id, &moved, target.as_deref())).await?;
        asked = true;
        uids.drain(start..end);
        let at = if before > start {
            before.min(uids.len() + moved.len()) - moved.len()
        } else {
            before
        };
        uids.splice(at..at, moved);
    }
    if !asked {
        return Ok(list.revision);
    }
    revision(reader, id).await
}

/// Removes exactly the picked rows, leaving the song's other copies
/// (#937), by their uids in the list as it stands now. A row no longer
/// where it was is refused rather than another row removed on a guess.
pub async fn remove_rows(
    reader: &crate::web_player::Reader,
    id: &str,
    picked: &[RemovedRow],
) -> Result<Option<String>, ApiError> {
    let list = rows(reader, id).await?;
    let uris: Vec<String> = list.rows.iter().map(|row| row.uri.clone()).collect();
    let indices = crate::session_reads::removal_indices(&uris, picked).ok_or_else(changed)?;
    let uids: Vec<String> = indices
        .iter()
        .map(|(index, _)| list.rows[*index as usize].uid.clone())
        .collect();
    ask(reader, remove_query(id, &uids)).await?;
    revision(reader, id).await
}

fn source() -> Value {
    json!({"source": {"client": "WEBPLAYER"}})
}

fn list_changes(ops: Value) -> Value {
    json!({
        "deltas": [{"ops": ops, "info": source()}],
    })
}

/// A new playlist named `name`, as the web player creates one: the list
/// first, then its place at the top of the account's library. Bodies are
/// what the web player's protobuf `toJSON` writes, which leaves out empty
/// lists and false flags.
pub fn create_query(name: &str, description: &str) -> Value {
    let mut values = json!({"name": name});
    if !description.is_empty() {
        values["description"] = json!(description);
    }
    json!({"playlistChanges": {"create": true, "body": {
        "ops": [{"kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": {
            "newAttributes": {"values": values}}}],
    }}})
}

/// The account's playlist list, folders included, as the web player's
/// sidebar reads it through the helper (GET playlist/v2/.../rootlist).
pub fn rootlist_query(username: &str) -> Value {
    json!({"rootlist": username})
}

/// The rows of a rootlist answer in Spotify's order (REA: the page finds a
/// row by `contents.items[].uri`), with the playlists the account may edit
/// from `contents.metaItems[].capabilities.canEditItems`, as librespot reads
/// the same list for Premium.
pub fn rootlist(body: &Value) -> Result<crate::player::Rootlist, ApiError> {
    let contents = body
        .get("contents")
        .ok_or_else(|| ApiError::Decode("Spotify sent no playlist list".into()))?;
    let items = contents
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let metas = contents
        .get("metaItems")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let uris: Vec<String> = items
        .iter()
        .filter_map(|item| item.get("uri").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let editable = items
        .iter()
        .zip(metas)
        .filter(|(_, meta)| {
            meta.pointer("/capabilities/canEditItems")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|(item, _)| item.get("uri").and_then(Value::as_str).map(str::to_owned))
        .collect();
    Ok(crate::player::Rootlist {
        entries: crate::player::parse_rootlist(&uris),
        editable,
    })
}

/// Puts `uri` at the top of the account's library, on the profile when
/// `public`.
pub fn library_add_query(username: &str, uri: &str, public: bool, timestamp_ms: i64) -> Value {
    let mut attributes = json!({
        "timestamp": timestamp_ms.to_string(),
    });
    if public {
        attributes["public"] = json!(true);
    }
    json!({"playlistChanges": {"rootlist": username, "body": list_changes(json!([
        {"kind": "ADD", "add": {"addFirst": true, "items": [{"uri": uri, "attributes": attributes}]}}
    ]))}})
}

/// Takes `uri` out of the account's library: for its own playlist, what
/// the web player's "Delete" does.
pub fn library_remove_query(username: &str, uri: &str) -> Value {
    json!({"playlistChanges": {"rootlist": username, "body": list_changes(json!([
        {"kind": "REM", "rem": {"itemsAsKey": true, "items": [{"uri": uri}]}}
    ]))}})
}

/// Shows `uri` on the profile or not, as the web player's "Add to
/// profile"/"Remove from profile": the Web API's `public`.
pub fn published_query(username: &str, uri: &str, public: bool) -> Value {
    json!({"playlistChanges": {"rootlist": username, "body": list_changes(json!([
        {"kind": "UPDATE_ITEM_ATTRIBUTES", "updateItemAttributes": {
            "item": {"uri": uri},
            "newAttributes": {"values": {"public": public}}}}
    ]))}})
}

/// A new name or description for the list. An empty description clears
/// it, as the web player does; `None` when nothing changes.
pub fn attributes_query(id: &str, name: Option<&str>, description: Option<&str>) -> Option<Value> {
    let mut values = json!({});
    let mut no_value = Vec::new();
    if let Some(name) = name {
        values["name"] = json!(name);
    }
    match description {
        Some("") => no_value.push("LIST_DESCRIPTION"),
        Some(description) => values["description"] = json!(description),
        None => {}
    }
    if name.is_none() && no_value.is_empty() && description.is_none() {
        return None;
    }
    let mut attributes = json!({"values": values});
    if !no_value.is_empty() {
        attributes["noValue"] = json!(no_value);
    }
    Some(
        json!({"playlistChanges": {"playlist": id, "body": list_changes(json!([
            {"kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": {"newAttributes": attributes}}
        ]))}}),
    )
}

async fn create_unlisted(
    reader: &crate::web_player::Reader,
    name: &str,
    description: &str,
) -> Result<String, ApiError> {
    let created = ask(reader, create_query(name, description)).await?;
    created
        .get("uri")
        .and_then(Value::as_str)
        .filter(|uri| uri.starts_with("spotify:playlist:"))
        .map(str::to_owned)
        .ok_or_else(|| ApiError::Decode("Spotify sent no new playlist".into()))
}

async fn create(
    reader: &crate::web_player::Reader,
    account: Option<&str>,
    name: &str,
    public: bool,
    description: &str,
) -> Result<Playlist, ApiError> {
    let account = account.ok_or(ApiError::NotSignedIn)?;
    let uri = create_unlisted(reader, name, description).await?;
    let now = jiff::Timestamp::now().as_millisecond();
    ask(reader, library_add_query(account, &uri, public, now)).await?;
    Ok(Playlist {
        id: uri.rsplit(':').next().unwrap_or_default().to_owned(),
        name: name.to_owned(),
        description: (!description.is_empty()).then(|| description.to_owned()),
        owner: Owner {
            id: Some(account.to_owned()),
            uri: Some(format!("spotify:user:{account}")),
            ..Owner::default()
        },
        public: Some(public),
        uri,
        ..Playlist::default()
    })
}

async fn update(
    reader: &crate::web_player::Reader,
    account: Option<&str>,
    id: &str,
    name: Option<&str>,
    description: Option<&str>,
    public: Option<bool>,
) -> Result<(), ApiError> {
    if name == Some("") {
        return Err(ApiError::Status {
            status: 400,
            message: "A playlist needs a name.".into(),
        });
    }
    if let Some(query) = attributes_query(id, name, description) {
        ask(reader, query).await?;
    }
    if let Some(public) = public {
        let account = account.ok_or(ApiError::NotSignedIn)?;
        ask(reader, published_query(account, &playlist_uri(id), public)).await?;
    }
    Ok(())
}

/// A new cover for `id`, as the web player sets one: the JPEG goes to the
/// image service, which registers it as a picture, and the list's
/// attributes then name that picture.
async fn upload_cover(
    reader: &crate::web_player::Reader,
    id: &str,
    encoded: &str,
) -> Result<(), ApiError> {
    let registered = ask(
        reader,
        json!({"playlistImage": {"playlist": id, "jpeg": encoded}}),
    )
    .await?;
    let picture = registered["picture"]
        .as_str()
        .ok_or_else(|| ApiError::Decode("Spotify registered no cover picture".into()))?;
    ask(reader, picture_query(id, picture)).await?;
    Ok(())
}

/// Names `picture`, as Spotify registered it, as the list's cover.
pub fn picture_query(id: &str, picture: &str) -> Value {
    json!({"playlistChanges": {"playlist": id, "body": list_changes(json!([
        {"kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": {
            "newAttributes": {"values": {"picture": picture}}}}
    ]))}})
}

/// Deletes the account's own playlist `id` from its library. Only the
/// live test uses it, on the scratch playlist it made itself.
#[cfg(test)]
pub async fn delete_own(
    reader: &crate::web_player::Reader,
    account: &str,
    id: &str,
) -> Result<(), ApiError> {
    ask(reader, library_remove_query(account, &playlist_uri(id))).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::web_player::Reader;
    use tokio::runtime::Runtime;

    #[test]
    fn the_free_rootlist_keeps_folders_and_editable_playlists() {
        let body = serde_json::json!({"revision": "AAAA", "contents": {
            "items": [
                {"uri": "spotify:playlist:aaaaaaaaaaaaaaaaaaaaaa"},
                {"uri": "spotify:start-group:f1:Road%20trips"},
                {"uri": "spotify:playlist:bbbbbbbbbbbbbbbbbbbbbb"},
                {"uri": "spotify:end-group:f1"},
            ],
            "metaItems": [
                {"capabilities": {"canEditItems": true}},
                {},
                {"capabilities": {"canEditItems": false}},
                {},
            ],
        }});
        let list = super::rootlist(&body).unwrap();
        assert_eq!(
            list.entries,
            vec![
                crate::player::RootlistEntry::Playlist(
                    "spotify:playlist:aaaaaaaaaaaaaaaaaaaaaa".into()
                ),
                crate::player::RootlistEntry::FolderStart {
                    id: "f1".into(),
                    name: "Road trips".into()
                },
                crate::player::RootlistEntry::Playlist(
                    "spotify:playlist:bbbbbbbbbbbbbbbbbbbbbb".into()
                ),
                crate::player::RootlistEntry::FolderEnd,
            ]
        );
        assert_eq!(
            list.editable.into_iter().collect::<Vec<_>>(),
            vec!["spotify:playlist:aaaaaaaaaaaaaaaaaaaaaa".to_string()]
        );
        assert!(super::rootlist(&serde_json::json!({})).is_err());
    }
    use super::*;
    use crate::api::models::{PlayableItem, Track};

    const ROWS: &str = include_str!("testdata/free/playlist-rows.json");
    const ID: &str = "5cr4tchPl4yl1stF1xtur3";
    const A: &str = "spotify:track:3GWeTr5MQe85ybRi9nmCIc";
    const B: &str = "spotify:track:10EpXLXKHmNSVKvX7A5hg8";
    const C: &str = "spotify:track:0HKo7Vc6oePilkVcHcFr4v";
    const REVISION: &str = "AAAAB3NjcmF0Y2hyZXZpc2lvbg==";

    /// Runs `request` against a helper that answers `answers` in turn, and
    /// returns the response and every query the page was asked to send.
    fn run(answers: &[(u16, &str)], request: ApiRequest) -> (Option<ApiResponse>, Vec<Value>) {
        scripted(answers, |runtime, reader| {
            runtime.block_on(handle(reader, Some("owner"), &request))
        })
    }

    fn scripted<T>(
        answers: &[(u16, &str)],
        test: impl FnOnce(&Runtime, &Reader) -> T,
    ) -> (T, Vec<Value>) {
        let dir = std::env::temp_dir().join(format!(
            "spotifast-free-edits-{}-{}",
            std::process::id(),
            rand_suffix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("queries.jsonl");
        let answers: Vec<(u16, String)> = answers
            .iter()
            .map(|(status, body)| (*status, (*body).to_owned()))
            .collect();
        let player = crate::web_player::scripted(&answers, &log);
        let reader = player.reader();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = test(&runtime, &reader);
        player.shutdown();
        let sent = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        (response, sent)
    }

    fn rand_suffix() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    #[test]
    fn playlist_copy_pages_in_order_and_rechecks_revision_before_returning() {
        let first = include_str!("testdata/free/copy-first.json");
        let more = include_str!("testdata/free/copy-more.json");
        let request = ApiRequest::CopyPlaylist {
            id: "playlist00000000000001".into(),
            generation: 3,
        };
        let (result, sent) = run(&[(200, first), (200, more), (200, first)], request.clone());
        let Some(ApiResponse::CopyPlaylist {
            result: Ok(items), ..
        }) = result
        else {
            panic!()
        };
        assert_eq!(
            items.iter().map(PlayableItem::uri).collect::<Vec<_>>(),
            (1..=4)
                .map(|i| format!("spotify:track:track{i:017}"))
                .collect::<Vec<_>>()
        );
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0]["variables"]["limit"], 25);
        assert_eq!(sent[1]["operationName"], "fetchPlaylistContents");
        assert_eq!(
            sent[1]["variables"],
            json!({"uri":"spotify:playlist:playlist00000000000001","offset":2,"limit":50,"includeEpisodeContentRatingsV2":true})
        );
        assert_eq!(sent[2]["operationName"], "fetchPlaylist");
        let changed = first.replace("r1", "r2");
        for answers in [
            vec![(200, first), (200, more), (200, &changed)],
            vec![(200, first), (403, "{}")],
        ] {
            let (result, _) = run(&answers, request.clone());
            assert!(matches!(
                result,
                Some(ApiResponse::CopyPlaylist { result: Err(_), .. })
            ));
        }
    }

    #[test]
    fn playlist_access_invitations_require_a_grant_and_never_debug_the_token() {
        let request = ApiRequest::PlaylistAccess {
            id: ID.into(),
            generation: 1,
            change: crate::free_access::Change::Invite,
        };
        let denied = include_str!("testdata/free/playlist-roles.json");
        let allowed = include_str!("testdata/free/playlist-access.json");
        let (response, sent) = run(&[(200, denied)], request.clone());
        assert_eq!(sent.len(), 1);
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistAccess { result: Err(_), .. })
        ));
        let (response, sent) = run(
            &[(200, allowed), (200, r#"{"token":"opaque+token"}"#)],
            request.clone(),
        );
        assert_eq!(
            sent[1]["playlistPermission"],
            json!({"id":ID,"action":"invite"})
        );
        assert!(!format!("{response:?}").contains("opaque"));
        let Some(ApiResponse::PlaylistAccess {
            result: Ok((_, Some(link))),
            ..
        }) = response
        else {
            panic!()
        };
        assert_eq!(
            link.0,
            format!("https://open.spotify.com/playlist/{ID}?pt=opaque%2Btoken")
        );
        let (response, _) = run(&[(200, allowed), (200, "{}")], request);
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistAccess { result: Err(_), .. })
        ));
    }

    #[test]
    fn playlist_access_confirms_permissions_and_uses_the_base_revision() {
        use crate::free_access::{Change, Level};
        let access = include_str!("testdata/free/playlist-access.json");
        let base = include_str!("testdata/free/playlist-base.json");
        let new = access.replacen("VIEWER", "BLOCKED", 1);
        let request = ApiRequest::PlaylistAccess {
            id: ID.into(),
            generation: 1,
            change: Change::Base(Level::Blocked),
        };
        let (response, sent) = run(
            &[
                (200, access),
                (200, base),
                (200, "{}"),
                (200, "{}"),
                (200, &new),
            ],
            request.clone(),
        );
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistAccess { result: Ok(_), .. })
        ));
        assert_eq!(sent[0]["operationName"], "playlistPermissions");
        assert_eq!(sent[1]["playlistPermission"]["action"], "base");
        assert_eq!(sent[2], published_query("owner", &playlist_uri(ID), false));
        assert_eq!(
            sent[3]["playlistPermission"],
            json!({"id":ID,"action":"setBase","level":"BLOCKED","revision":"revision1"})
        );
        assert_eq!(sent[4], sent[0]);
        let (response, sent) = run(&[(200, access), (403, "{}")], request);
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistAccess { result: Err(_), .. })
        ));
        assert_eq!(sent.len(), 2);
    }

    fn read(offset: u32, limit: u32) -> Value {
        free::playlist_query(&playlist_uri(ID), offset, limit)
    }

    const OK: &str = r#"{"data":{"playlistMutation":{"__typename":"PlaylistMutationResponse"}}}"#;

    fn changed_with(response: Option<ApiResponse>) -> Result<Option<String>, ApiError> {
        match response {
            Some(ApiResponse::PlaylistItemsChanged { id, result, .. }) => {
                assert_eq!(id, ID);
                result
            }
            other => panic!("not a playlist change: {other:?}"),
        }
    }

    /// The rows and revision come from the playlist's own answer.
    #[test]
    fn a_page_names_each_row_by_its_uid() {
        let rows = page_rows(&serde_json::from_str(ROWS).unwrap()).unwrap();
        assert_eq!(rows.revision.as_deref(), Some(REVISION));
        assert_eq!(rows.total, 3);
        assert_eq!(
            rows.rows
                .iter()
                .map(|row| row.uri.as_str())
                .collect::<Vec<_>>(),
            [A, B, C]
        );
        assert_eq!(rows.rows[1].uid, "aa73ce749d66b5a67e2e");
    }

    /// Adding at the end sends `addToPlaylist` as the web player does, then
    /// reports the playlist's new revision as its snapshot.
    #[test]
    fn songs_are_added_at_the_end_with_the_new_snapshot() {
        let uris = vec![A.to_owned(), B.to_owned()];
        let (response, sent) = run(
            &[(200, OK), (200, ROWS)],
            ApiRequest::AddToPlaylist {
                playlist_id: ID.into(),
                playlist_name: "Scratch".into(),
                uris: uris.clone(),
                position: None,
            },
        );
        assert_eq!(
            sent,
            [
                json!({
                    "operationName": "addToPlaylist",
                    "variables": {
                        "playlistUri": playlist_uri(ID), "playlistItemUris": uris,
                        "newPosition": {"moveType": "BOTTOM_OF_PLAYLIST", "fromUid": null},
                        "interactionId": null,
                    },
                    "extensions": {"persistedQuery": {"version": 1, "sha256Hash": MUTATION}},
                }),
                read(0, 1),
            ]
        );
        let Some(ApiResponse::PlaylistItemsChanged { message, .. }) = &response else {
            panic!("{response:?}");
        };
        assert_eq!(message, "Added to Scratch");
        assert_eq!(changed_with(response).unwrap().as_deref(), Some(REVISION));
    }

    /// A position goes before the row there now, named by its uid; the top
    /// needs no row.
    #[test]
    fn songs_are_added_before_the_row_at_the_position() {
        let (response, sent) = run(
            &[(200, ROWS), (200, OK), (200, ROWS)],
            ApiRequest::AddToPlaylist {
                playlist_id: ID.into(),
                playlist_name: "Scratch".into(),
                uris: vec![C.to_owned()],
                position: Some(1),
            },
        );
        changed_with(response).unwrap();
        assert_eq!(sent[0], read(0, PAGE));
        assert_eq!(
            sent[1]["variables"]["newPosition"],
            json!({"moveType": "BEFORE_UID", "fromUid": "aa73ce749d66b5a67e2e"})
        );
        let (_, sent) = run(
            &[(200, OK), (200, ROWS)],
            ApiRequest::AddToPlaylist {
                playlist_id: ID.into(),
                playlist_name: "Scratch".into(),
                uris: vec![C.to_owned()],
                position: Some(0),
            },
        );
        assert_eq!(
            sent[0]["variables"]["newPosition"],
            json!({"moveType": "TOP_OF_PLAYLIST", "fromUid": null})
        );
    }

    /// Removing by song removes every row of it, as the Web API does.
    #[test]
    fn removing_a_song_removes_its_rows_by_uid() {
        let (response, sent) = run(
            &[(200, ROWS), (200, OK), (200, ROWS)],
            ApiRequest::RemoveFromPlaylist {
                playlist_id: ID.into(),
                uris: vec![C.to_owned()],
                snapshot_id: None,
            },
        );
        assert_eq!(changed_with(response).unwrap().as_deref(), Some(REVISION));
        assert_eq!(
            sent[1],
            json!({
                "operationName": "removeFromPlaylist",
                "variables": {"playlistUri": playlist_uri(ID), "uids": ["917b0d1eb385902afabd"]},
                "extensions": {"persistedQuery": {"version": 1, "sha256Hash": MUTATION}},
            })
        );
    }

    /// A move names the moved row and the row it goes before; moving past
    /// the last row goes to the bottom.
    #[test]
    fn a_move_names_the_row_and_where_it_goes() {
        let (response, sent) = run(
            &[(200, ROWS), (200, OK), (200, ROWS)],
            ApiRequest::ReorderPlaylist {
                playlist_id: ID.into(),
                moves: vec![RangeMove {
                    start: 2,
                    length: 1,
                    before: 0,
                }],
                snapshot_id: None,
            },
        );
        changed_with(response).unwrap();
        assert_eq!(
            sent[1],
            json!({
                "operationName": "moveItemsInPlaylist",
                "variables": {
                    "playlistUri": playlist_uri(ID), "uids": ["917b0d1eb385902afabd"],
                    "newPosition": {"moveType": "BEFORE_UID", "fromUid": "672589e2ee75cc997d41"},
                },
                "extensions": {"persistedQuery": {"version": 1, "sha256Hash": MUTATION}},
            })
        );
        let (_, sent) = run(
            &[(200, ROWS), (200, OK), (200, ROWS)],
            ApiRequest::ReorderPlaylist {
                playlist_id: ID.into(),
                moves: vec![RangeMove {
                    start: 0,
                    length: 1,
                    before: 3,
                }],
                snapshot_id: None,
            },
        );
        assert_eq!(
            sent[1]["variables"]["newPosition"],
            json!({"moveType": "BOTTOM_OF_PLAYLIST", "fromUid": null})
        );
    }

    /// Several picked rows move together, and a later step counts the list
    /// as the step before left it.
    #[test]
    fn several_rows_move_together_in_order() {
        let step = |start, length, before| RangeMove {
            start,
            length,
            before,
        };
        let request = |moves| ApiRequest::ReorderPlaylist {
            playlist_id: ID.into(),
            moves,
            snapshot_id: None,
        };
        let (response, sent) = run(
            &[(200, ROWS), (200, OK), (200, OK), (200, ROWS)],
            request(vec![step(1, 2, 0), step(0, 1, 3)]),
        );
        changed_with(response).unwrap();
        let uids = |sent: &Value| sent["variables"]["uids"].clone();
        let first = uids(&sent[1]);
        assert_eq!(first.as_array().unwrap().len(), 2);
        assert_eq!(first[1], "917b0d1eb385902afabd");
        assert_eq!(uids(&sent[2]), json!([first[0]]), "the row now on top");
        assert_eq!(
            sent[2]["variables"]["newPosition"]["moveType"],
            "BOTTOM_OF_PLAYLIST"
        );

        let (response, sent) = run(&[(200, ROWS)], request(vec![step(0, 2, 1)]));
        changed_with(response).unwrap();
        assert_eq!(sent.len(), 1, "a drop on its own rows changes nothing");
    }

    /// A refused mutation is the app's usual failed change.
    #[test]
    fn a_refused_change_fails() {
        let (response, _) = run(
            &[(200, ROWS), (403, "nope")],
            ApiRequest::RemoveFromPlaylist {
                playlist_id: ID.into(),
                uris: vec![A.to_owned()],
                snapshot_id: None,
            },
        );
        assert!(matches!(
            changed_with(response),
            Err(ApiError::Status { status: 403, .. })
        ));
    }

    /// The duplicates check names the songs already in the list.
    #[test]
    fn duplicates_are_the_songs_already_listed() {
        let song = |uri: &str| {
            PlayableItem::Track(Track {
                uri: uri.into(),
                ..Track::default()
            })
        };
        let (response, sent) = run(
            &[(200, ROWS)],
            ApiRequest::CheckPlaylistDuplicates {
                playlist_id: ID.into(),
                playlist_name: "Scratch".into(),
                items: vec![song("spotify:track:new"), song(B)],
                position: Some(2),
            },
        );
        assert_eq!(sent, [read(0, PAGE)]);
        let Some(ApiResponse::PlaylistDuplicatesChecked {
            result, position, ..
        }) = response
        else {
            panic!("{response:?}");
        };
        assert_eq!(position, Some(2));
        assert_eq!(result.unwrap(), [B]);
    }

    #[test]
    fn playlist_membership_matches_the_requested_song() {
        for (uri, held) in [(B, true), ("spotify:track:new", false)] {
            let (response, sent) = run(
                &[(200, ROWS)],
                ApiRequest::PlaylistHolds {
                    id: ID.into(),
                    uri: uri.into(),
                },
            );
            assert_eq!(sent, [read(0, PAGE)]);
            let Some(ApiResponse::PlaylistHolds { result, .. }) = response else {
                panic!("{response:?}");
            };
            assert_eq!(result.unwrap(), held, "{uri}");
        }
    }

    #[test]
    fn a_new_playlist_shows_its_cover_when_ready() {
        // The recorded playlist has no cover yet, as a new one does not.
        let bare = include_str!("testdata/free/playlist.json");
        let mut covered: Value = serde_json::from_str(bare).unwrap();
        covered["data"]["playlistV2"]["images"] = json!({"items": [{"sources": [
            {"url": "https://mosaic.scdn.co/300/cover", "width": 300, "height": 300}
        ]}]});
        for (body, covers) in [(bare.to_owned(), 0), (covered.to_string(), 1)] {
            let (response, sent) = run(
                &[(200, body.as_str())],
                ApiRequest::PlaylistCover {
                    id: ID.into(),
                    from_library: true,
                },
            );
            assert_eq!(sent, [read(0, 1)]);
            let Some(ApiResponse::PlaylistCover { result, .. }) = response else {
                panic!("{response:?}");
            };
            assert_eq!(result.unwrap().len(), covers);
        }
    }

    /// A new playlist is made on the playlist service and put at the top
    /// of the library, then answered as the Web API's new playlist.
    #[test]
    fn a_new_playlist_is_made_and_listed() {
        let made = r#"{"uri":"spotify:playlist:5cr4tchPl4yl1stF1xtur3","revision":"AAAA"}"#;
        let (response, mut sent) = run(
            &[(200, made), (200, r#"{"revision":"AAAB"}"#)],
            ApiRequest::CreatePlaylist {
                name: "Scratch".into(),
                public: false,
                description: String::new(),
            },
        );
        assert_eq!(sent[0], create_query("Scratch", ""));
        assert_eq!(
            sent[0]["playlistChanges"]["body"]["ops"][0]["updateListAttributes"]["newAttributes"]["values"],
            json!({"name": "Scratch"})
        );
        let item =
            &mut sent[1]["playlistChanges"]["body"]["deltas"][0]["ops"][0]["add"]["items"][0];
        assert!(
            item["attributes"]["timestamp"]
                .as_str()
                .unwrap()
                .parse::<i64>()
                .is_ok()
        );
        item["attributes"]["timestamp"] = json!("0");
        assert_eq!(
            sent[1],
            library_add_query("owner", &playlist_uri(ID), false, 0)
        );
        assert_eq!(sent[1]["playlistChanges"]["rootlist"], "owner");
        let Some(ApiResponse::PlaylistCreated(Ok(playlist))) = response else {
            panic!("{response:?}");
        };
        assert_eq!(playlist.id, ID);
        assert_eq!(playlist.uri, playlist_uri(ID));
        assert_eq!(playlist.name, "Scratch");
        assert_eq!(playlist.owner.id.as_deref(), Some("owner"));
        assert_eq!(playlist.public, Some(false));
    }

    /// A cover goes up as the web player sends one: the JPEG to the image
    /// service, then the picture it registers set as the list's own.
    #[test]
    fn a_cover_is_uploaded_and_set_as_the_list_picture() {
        let cover = crate::playlist_cover::Cover {
            jpeg: vec![0xff, 0xd8].into(),
            encoded: "/9g=".into(),
            uri: "file:///cover.jpg".into(),
        };
        let (response, sent) = run(
            &[
                (200, r#"{"picture":"cGlj"}"#),
                (200, r#"{"revision":"AAAB"}"#),
            ],
            ApiRequest::UploadPlaylistCover {
                id: ID.into(),
                request: 7,
                previous_urls: vec!["https://i.scdn.co/image/old".into()],
                cover: cover.clone(),
            },
        );
        assert_eq!(
            sent,
            [
                json!({"playlistImage": {"playlist": ID, "jpeg": "/9g="}}),
                json!({"playlistChanges": {"playlist": ID, "body": {
                    "deltas": [{
                        "ops": [{"kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": {
                            "newAttributes": {"values": {"picture": "cGlj"}}}}],
                        "info": {"source": {"client": "WEBPLAYER"}},
                    }],
                }}}),
            ]
        );
        let Some(ApiResponse::PlaylistCoverUploaded {
            id,
            request,
            previous_urls,
            result,
            ..
        }) = response
        else {
            panic!("{response:?}");
        };
        assert_eq!((id.as_str(), request), (ID, 7));
        assert_eq!(previous_urls, ["https://i.scdn.co/image/old"]);
        result.unwrap();
    }

    /// A refused upload is reported and the list is left alone.
    #[test]
    fn a_refused_cover_upload_changes_nothing() {
        let (response, sent) = run(
            &[(413, "too large")],
            ApiRequest::UploadPlaylistCover {
                id: ID.into(),
                request: 1,
                previous_urls: vec![],
                cover: crate::playlist_cover::Cover {
                    jpeg: vec![0xff].into(),
                    encoded: "/w==".into(),
                    uri: String::new(),
                },
            },
        );
        assert_eq!(sent.len(), 1);
        let Some(ApiResponse::PlaylistCoverUploaded { result, .. }) = response else {
            panic!("{response:?}");
        };
        assert!(result.is_err());
    }

    /// A rename and a new description go as one list change; `public`
    /// shows or hides the list on the profile.
    #[test]
    fn a_playlist_is_renamed_described_and_published() {
        let (response, sent) = run(
            &[
                (200, r#"{"revision":"AAAB"}"#),
                (200, r#"{"revision":"AAAC"}"#),
            ],
            ApiRequest::UpdatePlaylist {
                id: ID.into(),
                name: Some("Renamed".into()),
                description: Some(String::new()),
                public: Some(true),
            },
        );
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistUpdated { ref id, result: Ok(()) }) if id == ID
        ));
        assert_eq!(
            sent[0],
            json!({"playlistChanges": {"playlist": ID, "body": {
                "deltas": [{"ops": [{"kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": {
                    "newAttributes": {
                        "values": {"name": "Renamed"},
                        "noValue": ["LIST_DESCRIPTION"],
                    }}}], "info": {"source": {"client": "WEBPLAYER"}}}],
            }}})
        );
        assert_eq!(
            sent[1]["playlistChanges"]["body"]["deltas"][0]["ops"][0],
            json!({"kind": "UPDATE_ITEM_ATTRIBUTES", "updateItemAttributes": {
                "item": {"uri": playlist_uri(ID)},
                "newAttributes": {"values": {"public": true}}}})
        );
    }

    /// Only the public flag changes the library alone.
    #[test]
    fn only_publishing_sends_no_list_change() {
        let (response, sent) = run(
            &[(200, r#"{"revision":"AAAC"}"#)],
            ApiRequest::UpdatePlaylist {
                id: ID.into(),
                name: None,
                description: None,
                public: Some(false),
            },
        );
        assert!(matches!(
            response,
            Some(ApiResponse::PlaylistUpdated { result: Ok(()), .. })
        ));
        assert_eq!(sent, [published_query("owner", &playlist_uri(ID), false)]);
    }

    type Check = Result<(), &'static str>;

    // Keep diagnostics static and continue with cleanup on unwind.
    fn attempt(step: impl FnOnce() -> Check) -> Check {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(step))
            .unwrap_or(Err("scratch playlist step panicked"))
    }

    fn library(runtime: &Runtime, reader: &Reader) -> Result<Vec<(String, String)>, &'static str> {
        let mut all = Vec::new();
        let mut offset = 0;
        loop {
            let page = runtime
                .block_on(ask(reader, free::library_query(offset, 50)))
                .and_then(|body| free::library_playlists(&body, offset))
                .map_err(|_| "could not read the library")?;
            let next = page.next_offset();
            all.extend(page.items.into_iter().map(|p| (p.id, p.name)));
            match next {
                Some(n) if n > offset => offset = n,
                None if offset + page.limit == page.total => return Ok(all),
                _ => return Err("incomplete library read"),
            }
        }
    }

    fn with_scratch(
        runtime: &Runtime,
        reader: &Reader,
        account: &str,
        before: &[(String, String)],
        name: &str,
        steps: impl FnOnce(&str) -> Check,
    ) -> Check {
        // Create and list are separate production requests. Do not even add to the
        // rootlist (or arm cleanup) until an independent read proves this is ours.
        let uri = runtime
            .block_on(create_unlisted(reader, name, ""))
            .map_err(|_| "could not create scratch playlist")?;
        let id = uri
            .strip_prefix("spotify:playlist:")
            .filter(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .ok_or("invalid scratch playlist URI")?;
        if before.iter().any(|(existing, _)| existing == id) {
            return Err("create returned an existing playlist");
        }
        let body = runtime
            .block_on(ask(reader, free::playlist_query(&uri, 0, 1)))
            .map_err(|_| "could not verify scratch playlist")?;
        let fresh = free::playlist(&body).map_err(|_| "missing scratch playlist header")?;
        let page = page_rows(&body).map_err(|_| "missing scratch playlist rows")?;
        if fresh.uri != uri
            || fresh.name != name
            || fresh.owner.id.as_deref() != Some(account)
            || fresh.tracks.map(|tracks| tracks.total) != Some(0)
            || !page.rows.is_empty()
        {
            return Err("scratch playlist identity or contents did not match");
        }

        let outcome = attempt(|| {
            let now = jiff::Timestamp::now().as_millisecond();
            runtime
                .block_on(ask(reader, library_add_query(account, &uri, false, now)))
                .map_err(|_| "could not list scratch playlist")?;
            steps(id)
        });
        // Each cleanup step must run even if the preceding one panicked or failed.
        let emptied = attempt(|| {
            let list = runtime
                .block_on(rows(reader, id))
                .map_err(|_| "cleanup read failed")?;
            let uids: Vec<_> = list.rows.into_iter().map(|row| row.uid).collect();
            if !uids.is_empty() {
                runtime
                    .block_on(ask(reader, remove_query(id, &uids)))
                    .map_err(|_| "could not empty scratch playlist")?;
            }
            Ok(())
        });
        let deleted = attempt(|| {
            runtime
                .block_on(delete_own(reader, account, id))
                .map_err(|_| "could not delete scratch playlist")
        });
        deleted.and(emptied).and(outcome)
    }

    const MADE: &str = r#"{"uri":"spotify:playlist:5cr4tchPl4yl1stF1xtur3"}"#;
    const EMPTY: &str = r#"{"data":{"playlistV2":{
        "uri":"spotify:playlist:5cr4tchPl4yl1stF1xtur3","name":"Scratch",
        "ownerV2":{"data":{"username":"owner"}},"content":{"totalCount":0,"items":[]}
    }}}"#;

    #[test]
    fn scratch_refuses_unverified_targets_even_for_cleanup() {
        let existing = [(ID.to_owned(), "Other".to_owned())];
        let none: &[(String, String)] = &[];
        for (made, header, before) in [
            (MADE.replace(ID, ""), EMPTY.to_owned(), none),
            (
                MADE.replace(ID, &format!("bad:{ID}")),
                EMPTY.to_owned(),
                none,
            ),
            (MADE.to_owned(), EMPTY.to_owned(), existing.as_slice()),
            (MADE.to_owned(), EMPTY.replace(ID, "other"), none),
            (MADE.to_owned(), EMPTY.replace("Scratch", "Other"), none),
            (
                MADE.to_owned(),
                EMPTY.replace("\"owner\"", "\"other\""),
                none,
            ),
            (MADE.to_owned(), ROWS.to_owned(), none),
        ] {
            let (outcome, sent) = scripted(&[(200, &made), (200, &header)], |rt, reader| {
                with_scratch(rt, reader, "owner", before, "Scratch", |_| Ok(()))
            });
            assert!(outcome.is_err());
            assert!(
                sent == [create_query("Scratch", "")]
                    || sent == [create_query("Scratch", ""), read(0, 1)]
            );
        }
    }

    #[test]
    fn scratch_deletes_after_a_failed_listing_or_panic_even_if_emptying_fails() {
        for status in [200, 500] {
            let (outcome, sent) = scripted(
                &[
                    (200, MADE),
                    (200, EMPTY),
                    (status, "{}"),
                    (200, ROWS),
                    (500, "{}"),
                    (200, "{}"),
                ],
                |rt, reader| {
                    with_scratch(rt, reader, "owner", &[], "Scratch", |_| {
                        panic!("test failure")
                    })
                },
            );
            assert!(outcome.is_err());
            assert_eq!(sent.len(), 6);
            assert_eq!(sent[3], read(0, PAGE));
            assert_eq!(sent[4]["operationName"], "removeFromPlaylist");
            assert_eq!(sent[5], library_remove_query("owner", &playlist_uri(ID)));
        }
    }

    fn ensure_private(runtime: &Runtime, reader: &Reader, account: &str, id: &str) -> Check {
        use crate::free_access::{Change, Level};

        let access = |change| {
            let request = ApiRequest::PlaylistAccess {
                id: id.into(),
                generation: 1,
                change,
            };
            match runtime.block_on(handle(reader, Some(account), &request)) {
                Some(ApiResponse::PlaylistAccess {
                    id: target,
                    generation: 1,
                    result: Ok((access, None)),
                }) if target == id
                    && access.admin
                    && matches!(access.members.as_slice(), [owner] if owner.owner && owner.username == account) =>
                {
                    Ok(access.base)
                }
                _ => Err("could not verify sole ownership of scratch playlist"),
            }
        };
        // The library flag only hides the playlist from the profile. A successful
        // permission write may be optimistic, so require a fresh read before edits.
        if access(Change::Read)? != Level::Blocked {
            access(Change::Base(Level::Blocked))?;
            if access(Change::Read)? != Level::Blocked {
                return Err("scratch playlist is not private");
            }
        }
        Ok(())
    }

    #[test]
    fn scratch_requires_a_private_readback_before_adding_songs() {
        let public = include_str!("testdata/free/playlist-access.json");
        let base = include_str!("testdata/free/playlist-base.json");
        let private = public.replacen("VIEWER", "BLOCKED", 1);
        for (last, confirmed) in [(public, false), (private.as_str(), true)] {
            let (result, sent) = scripted(
                &[
                    (200, public),
                    (200, public),
                    (200, base),
                    (200, "{}"),
                    (200, "{}"),
                    (200, &private),
                    (200, last),
                ],
                |rt, reader| ensure_private(rt, reader, "owner", ID),
            );
            assert_eq!(result.is_ok(), confirmed);
            assert_eq!(sent[3], published_query("owner", &playlist_uri(ID), false));
            assert_eq!(sent[4]["playlistPermission"]["level"], "BLOCKED");
            assert_eq!(sent[6], sent[0]);
        }
    }

    /// Live, signed in: edit only the new throwaway playlist and restore the library.
    #[test]
    #[ignore = "needs the helper signed in to Spotify; writes a scratch playlist"]
    fn live_scratch_playlist_round_trip() -> Check {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "could not start runtime")?;
        let player = crate::web_player::WebPlayer::start(
            std::sync::Arc::new(|_| {}),
            std::sync::Arc::new(|_| {}),
            None,
        )
        .map_err(|_| "could not start signed-in helper")?;
        let reader = player.reader();
        let outcome = attempt(|| {
            let user = runtime
                .block_on(async {
                    let profile = ask(&reader, free::profile_query()).await?;
                    let plan = ask(&reader, free::account_query()).await?;
                    free::user(&profile, &plan)
                })
                .map_err(|_| "could not read signed-in account")?;
            if !matches!(user.product.as_deref(), Some("free" | "open")) {
                return Err("requires a signed-in Free account");
            }
            let before = library(&runtime, &reader)?;
            if before
                .iter()
                .any(|(_, name)| name.starts_with("Spotifast Free test"))
            {
                return Err("a previous scratch playlist is still present");
            }
            let name = format!(
                "Spotifast Free test (safe to delete) {:032x}",
                rand::random::<u128>()
            );
            let result = with_scratch(&runtime, &reader, &user.id, &before, &name, |id| {
                ensure_private(&runtime, &reader, &user.id, id)?;
                edit_scratch(&runtime, &reader, &user.id, id, &name)
            });
            if library(&runtime, &reader)? != before {
                return Err("the library was not restored");
            }
            result
        });
        player.shutdown();
        outcome
    }

    fn check_album_and_recommendation(
        runtime: &Runtime,
        reader: &Reader,
        account: &str,
        id: &str,
        name: &str,
    ) -> Check {
        let read =
            |request| runtime.block_on(crate::free_player::handle(reader, Some(account), &request));
        let edit = |request| runtime.block_on(handle(reader, Some(account), &request));
        let membership = |uri: &str, expected| match edit(ApiRequest::PlaylistHolds {
            id: id.into(),
            uri: uri.into(),
        }) {
            Some(ApiResponse::PlaylistHolds {
                id: target,
                uri: song,
                result: Ok(held),
            }) if target == id && song == uri && held == expected => Ok(()),
            _ => Err("unexpected scratch playlist membership"),
        };
        let append = |tracks: Vec<Track>, expected: &mut Vec<String>| -> Check {
            let uris: Vec<_> = tracks.iter().map(|track| track.uri.clone()).collect();
            match edit(ApiRequest::CheckPlaylistDuplicates {
                playlist_id: id.into(),
                playlist_name: name.into(),
                items: tracks.into_iter().map(PlayableItem::Track).collect(),
                position: None,
            }) {
                Some(ApiResponse::PlaylistDuplicatesChecked {
                    playlist_id,
                    result: Ok(found),
                    ..
                }) if playlist_id == id && found.is_empty() => {}
                _ => return Err("could not confirm scratch additions are new"),
            }
            match edit(ApiRequest::AddToPlaylist {
                playlist_id: id.into(),
                playlist_name: name.into(),
                uris: uris.clone(),
                position: None,
            }) {
                Some(ApiResponse::PlaylistItemsChanged {
                    id: target,
                    added: true,
                    result: Ok(Some(_)),
                    ..
                }) if target == id => {}
                _ => return Err("could not append scratch additions"),
            }
            expected.extend(uris);
            let list = runtime
                .block_on(rows(reader, id))
                .map_err(|_| "could not reload scratch additions")?;
            if list.total as usize != expected.len()
                || !list.rows.iter().map(|row| &row.uri).eq(expected.iter())
            {
                return Err("scratch additions were missing, extra or out of order");
            }
            Ok(())
        };

        // The same catalogue album as the signed-in read check. It fits on one page:
        // refuse a partial or unexpected result rather than appending a subset.
        const ALBUM: &str = "4m2880jivSbbyEGAKfITCa";
        let Some(ApiResponse::AlbumPlaylistTracks {
            offset: 0,
            request: 1,
            result: Ok(page),
        }) = read(ApiRequest::AlbumPlaylistTracks {
            id: ALBUM.into(),
            offset: 0,
            request: 1,
        })
        else {
            return Err("could not load album for playlist");
        };
        if page.offset != 0
            || page.next.is_some()
            || !(2..=50).contains(&page.total)
            || page.items.len() != page.total as usize
            || page.items.iter().any(|track| {
                track.album.as_ref().is_none_or(|album| album.id != ALBUM)
                    || !track.uri.strip_prefix("spotify:track:").is_some_and(|s| {
                        s.len() == 22 && s.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
            })
        {
            return Err("incomplete or unexpected album for playlist");
        }
        let mut expected = Vec::new();
        let first = page.items[0].uri.clone();
        membership(&first, false)?;
        append(page.items, &mut expected)?;
        membership(&first, true)?;

        let Some(ApiResponse::RecommendedSongs {
            id: target,
            generation: 1,
            result: Ok(songs),
        }) = read(ApiRequest::RecommendedSongs {
            id: id.into(),
            generation: 1,
            skip: Vec::new(),
        })
        else {
            return Err("could not load recommended songs");
        };
        if target != id {
            return Err("recommendations were for the wrong playlist");
        }
        let song = songs
            .into_iter()
            .find(|song| !expected.contains(&song.uri))
            .ok_or("no new recommended song to add")?;
        let uri = song.uri.clone();
        membership(&uri, false)?;
        append(vec![song], &mut expected)?;
        membership(&uri, true)?;
        match edit(ApiRequest::RemoveFromPlaylist {
            playlist_id: id.into(),
            uris: expected,
            snapshot_id: None,
        }) {
            Some(ApiResponse::PlaylistItemsChanged {
                id: target,
                added: false,
                result: Ok(_),
                ..
            }) if target == id => membership(&uri, false),
            _ => Err("could not remove scratch additions"),
        }
    }

    fn edit_scratch(
        runtime: &Runtime,
        reader: &Reader,
        account: &str,
        id: &str,
        name: &str,
    ) -> Check {
        let change =
            |request: ApiRequest| match runtime.block_on(handle(reader, Some(account), &request)) {
                Some(ApiResponse::PlaylistItemsChanged {
                    id: target,
                    result: Ok(snapshot),
                    ..
                }) if target == id => Ok(snapshot),
                _ => Err("could not change scratch playlist items"),
            };
        let check = |want: &[&str]| -> Check {
            let list = runtime
                .block_on(rows(reader, id))
                .map_err(|_| "could not read scratch rows")?;
            (list.total as usize == want.len()
                && list
                    .rows
                    .iter()
                    .map(|row| row.uri.as_str())
                    .eq(want.iter().copied()))
            .then_some(())
            .ok_or("unexpected scratch playlist order")
        };
        check_album_and_recommendation(runtime, reader, account, id, name)?;
        check(&[])?;
        let (a, b, c, d) = (A, B, C, "spotify:track:0DiWol3AO6WpXZgp0goxAV");
        let snapshot = change(ApiRequest::AddToPlaylist {
            playlist_id: id.to_owned(),
            playlist_name: name.into(),
            uris: vec![a.into(), b.into(), c.into()],
            position: None,
        })?;
        if snapshot.is_none() {
            return Err("no snapshot after adding");
        }
        check(&[a, b, c])?;
        change(ApiRequest::AddToPlaylist {
            playlist_id: id.to_owned(),
            playlist_name: name.into(),
            uris: vec![d.into()],
            position: Some(1),
        })?;
        check(&[a, d, b, c])?;
        match runtime.block_on(handle(
            reader,
            Some(account),
            &ApiRequest::CheckPlaylistDuplicates {
                playlist_id: id.to_owned(),
                playlist_name: name.into(),
                items: vec![PlayableItem::Track(Track {
                    uri: b.into(),
                    ..Track::default()
                })],
                position: None,
            },
        )) {
            Some(ApiResponse::PlaylistDuplicatesChecked {
                result: Ok(found), ..
            }) if found == [b] => {}
            _ => return Err("scratch duplicates failed"),
        }
        change(ApiRequest::ReorderPlaylist {
            playlist_id: id.to_owned(),
            moves: vec![RangeMove {
                start: 3,
                length: 1,
                before: 0,
            }],
            snapshot_id: None,
        })?;
        check(&[c, a, d, b])?;
        change(ApiRequest::RemoveFromPlaylist {
            playlist_id: id.to_owned(),
            uris: vec![d.into()],
            snapshot_id: None,
        })?;
        check(&[c, a, b])?;
        runtime
            .block_on(remove_rows(
                reader,
                id,
                &[RemovedRow {
                    uri: a.into(),
                    position: Some(1),
                    copy: Some(0),
                }],
            ))
            .map_err(|_| "could not remove selected row")?;
        check(&[c, b])?;
        match runtime.block_on(handle(
            reader,
            Some(account),
            &ApiRequest::UpdatePlaylist {
                id: id.to_owned(),
                name: Some(format!("{name} renamed")),
                description: Some("Made by a Spotifast test.".into()),
                public: None,
            },
        )) {
            Some(ApiResponse::PlaylistUpdated { result: Ok(()), .. }) => {}
            _ => return Err("scratch update failed"),
        }
        let body = runtime
            .block_on(ask(reader, free::playlist_query(&playlist_uri(id), 0, 1)))
            .map_err(|_| "could not read renamed playlist")?;
        let renamed = free::playlist(&body).map_err(|_| "invalid renamed playlist")?;
        if renamed.name != format!("{name} renamed")
            || renamed.description.as_deref() != Some("Made by a Spotifast test.")
        {
            return Err("scratch name or description did not change");
        }
        // A plain blue square as the scratch list's cover.
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            300,
            300,
            image::Rgb([40, 110, 230]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|_| "could not encode cover")?;
        let cover = crate::playlist_cover::prepare(&png).map_err(|_| "could not prepare cover")?;
        match runtime.block_on(handle(
            reader,
            Some(account),
            &ApiRequest::UploadPlaylistCover {
                id: id.to_owned(),
                request: 1,
                previous_urls: vec![],
                cover,
            },
        )) {
            Some(ApiResponse::PlaylistCoverUploaded { result: Ok(()), .. }) => {}
            _ => return Err("scratch cover failed"),
        }
        let body = runtime
            .block_on(ask(reader, free::playlist_query(&playlist_uri(id), 0, 1)))
            .map_err(|_| "could not read covered playlist")?;
        let covered = free::playlist(&body).map_err(|_| "invalid covered playlist")?;
        let first = covered.images.first().map(|i| i.url.clone());
        // Two songs: the list showed Spotify's mosaic of their art; an
        // uploaded cover replaces it with one image of its own.
        if first.is_none()
            || first == renamed.images.first().map(|i| i.url.clone())
            || first.as_deref().is_some_and(|url| url.contains("mosaic"))
        {
            return Err("scratch cover did not change");
        }
        Ok(())
    }

    /// Picked rows are removed by their own uid, leaving the song's other
    /// copies, and a row no longer there removes nothing.
    #[test]
    fn picked_rows_are_removed_by_uid() {
        let dir = std::env::temp_dir().join(format!(
            "spotifast-free-rows-{}-{}",
            std::process::id(),
            rand_suffix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("queries.jsonl");
        let player = crate::web_player::scripted(
            &[
                (200, ROWS.into()),
                (200, OK.into()),
                (200, ROWS.into()),
                (200, ROWS.into()),
            ],
            &log,
        );
        let reader = player.reader();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let picked = [RemovedRow {
            uri: B.into(),
            position: Some(1),
            copy: Some(0),
        }];
        let result = runtime.block_on(remove_rows(&reader, ID, &picked));
        assert_eq!(result.unwrap().as_deref(), Some(REVISION));
        let gone = [RemovedRow {
            uri: "spotify:track:gone".into(),
            position: Some(1),
            copy: Some(0),
        }];
        let refused = runtime.block_on(remove_rows(&reader, ID, &gone));
        assert!(matches!(refused, Err(ApiError::Status { status: 409, .. })));
        player.shutdown();
        let sent: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(sent.len(), 4, "the refused removal only read the list");
        assert_eq!(sent[1], remove_query(ID, &["aa73ce749d66b5a67e2e".into()]));
    }
}
