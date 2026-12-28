//! Build one ordered selection before opening New playlist or checking the
//! destination for duplicates. The contents-only pages have no revision, so
//! bracket them with two header reads and reject any change, gap or bad row.
use crate::api::{ApiError, models::PlayableItem};
use crate::free_reads as free;
use crate::web_player::Reader;
use serde_json::{Value, json};

fn changed() -> ApiError {
    ApiError::Decode("Playlist changed or has an unsupported row".into())
}

fn page_query(uri: &str, offset: u32) -> Value {
    if offset == 0 {
        return free::playlist_query(uri, 0, 25);
    }
    free::persisted(
        "fetchPlaylistContents",
        "5c94045b048151be305a86df3e5c339309cbe07082e2f7975dbf14b055b06e6b",
        json!({"uri":uri,"offset":offset,"limit":50,"includeEpisodeContentRatingsV2":true}),
    )
}

fn header<'a>(body: &'a Value, uri: &str) -> Result<&'a str, ApiError> {
    let playlist = &body["data"]["playlistV2"];
    if playlist["uri"] != uri {
        return Err(changed());
    }
    playlist["revisionId"]
        .as_str()
        .filter(|r| !r.is_empty())
        .ok_or_else(changed)
}

fn append(items: &mut Vec<PlayableItem>, body: &Value, total: u32) -> Result<(), ApiError> {
    let content = &body["data"]["playlistV2"]["content"];
    let rows = content["items"].as_array().ok_or_else(changed)?;
    if content["totalCount"].as_u64() != Some(total.into())
        || rows.is_empty()
        || items.len() + rows.len() > total as usize
    {
        return Err(changed());
    }
    for row in rows {
        let item = free::playlist_playable(row)
            .filter(|item| {
                item.id().is_some_and(|id| {
                    id.len() == 22 && id.bytes().all(|c| c.is_ascii_alphanumeric())
                })
            })
            .ok_or_else(changed)?;
        items.push(item);
    }
    Ok(())
}

pub async fn read(reader: &Reader, id: &str) -> Result<Vec<PlayableItem>, ApiError> {
    let uri = format!("spotify:playlist:{id}");
    let first = free::answer(reader.query(&page_query(&uri, 0)).await)?;
    let revision = header(&first, &uri)?;
    let total = free::u32_at(&first, "/data/playlistV2/content/totalCount").ok_or_else(changed)?;
    let mut items = Vec::new();
    append(&mut items, &first, total)?;
    let paged = items.len() < total as usize;
    while items.len() < total as usize {
        let body = free::answer(reader.query(&page_query(&uri, items.len() as u32)).await)?;
        append(&mut items, &body, total)?;
    }
    if paged {
        let last = free::answer(reader.query(&free::playlist_query(&uri, 0, 1)).await)?;
        if header(&last, &uri)? != revision {
            return Err(changed());
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copies_keep_repeats_and_episodes_but_refuse_gaps_and_local_files() {
        let track = "spotify:track:track00000000000000001";
        let episode = "spotify:episode:episode000000000000001";
        let page = |uris: &[&str]| json!({"data":{"playlistV2":{"content":{"totalCount":3,"items":uris.iter().map(|uri|json!({"itemV2":{"data":{"uri":uri}}})).collect::<Vec<_>>()}}}});
        let mut items = Vec::new();
        let mut source = page(&[track, episode, track]);
        let row = &mut source["data"]["playlistV2"]["content"]["items"][1];
        row["itemV2"]["data"]["episodeDuration"] = json!({"totalMilliseconds":12345});
        row["addedBy"] = json!({"data":{"username":"contributor"}});
        append(&mut items, &source, 3).unwrap();
        let reloaded = free::playlist_items(&source, 0).unwrap();
        assert_eq!(reloaded.items.len(), 3);
        let middle = &reloaded.items[1];
        assert_eq!(middle.playable(), Some(&items[1]));
        assert!(
            matches!(middle.playable(), Some(PlayableItem::Episode(e)) if e.duration_ms == 12345)
        );
        assert_eq!(
            middle.added_by.as_ref().unwrap().id.as_deref(),
            Some("contributor")
        );
        assert_eq!(
            items.iter().map(PlayableItem::uri).collect::<Vec<_>>(),
            [track, episode, track]
        );
        assert!(append(&mut Vec::new(), &page(&[]), 3).is_err());
        assert!(append(&mut Vec::new(), &page(&["spotify:local:a"]), 3).is_err());
        assert!(append(&mut Vec::new(), &page(&[track]), 4).is_err());
    }
}
