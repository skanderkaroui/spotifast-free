//! The rest of what a Free sign-in asks for, answered without the Web API,
//! which refuses a Free account's token: related artists, an album's songs
//! for the queue and the searches, read through Spotify's web player, and
//! the player's own state, which the helper reports itself.

use serde_json::Value;

use crate::api::ApiError;
use crate::api::models::{Artist, Device, Page, Playlist, Track};
use crate::backend::{ApiRequest, ApiResponse};
use crate::free_reads::{self as free, SearchKind};

/// Answers `request` for a Free sign-in, or `None` when this module does
/// not cover it.
pub async fn handle(
    reader: &crate::web_player::Reader,
    _account: Option<&str>,
    request: &ApiRequest,
) -> Option<ApiResponse> {
    if let Some(response) = local_answer(request) {
        return Some(response);
    }
    let read = |query: Value| {
        let pending = reader.query(&query);
        async move { free::answer(pending.await) }
    };
    Some(match request {
        ApiRequest::RecommendedSongs {
            id,
            generation,
            skip,
        } => ApiResponse::RecommendedSongs {
            id: id.clone(),
            generation: *generation,
            result: read(crate::free_recommendations::query(id, skip))
                .await
                .and_then(|v| crate::free_recommendations::parse(&v)),
        },
        ApiRequest::PublicProfile { user, tab } => ApiResponse::PublicProfile {
            user: user.clone(),
            tab: *tab,
            result: read(serde_json::json!({"publicProfile":{"user":user,"tab":tab.key()}}))
                .await
                .and_then(|v| crate::free_profiles::parse(&v, user, *tab)),
        },
        ApiRequest::NowArtist { track, artist } => ApiResponse::NowArtist {
            track: track.clone(),
            result: read(free::artist_query(&format!("spotify:artist:{artist}")))
                .await
                .and_then(|body| free::artist_overview(&body)),
        },
        ApiRequest::TrackCredits { uri } => ApiResponse::TrackCredits {
            uri: uri.clone(),
            result: read(crate::free_credits::query(uri))
                .await
                .and_then(|body| crate::free_credits::parse(&body)),
        },
        ApiRequest::Devices => ApiResponse::Devices(
            read(serde_json::json!({ "devices": true }))
                .await
                .map(|body| devices(&body)),
        ),
        ApiRequest::RelatedArtists { id } => ApiResponse::RelatedArtists {
            id: id.clone(),
            result: read(free::artist_query(&format!("spotify:artist:{id}")))
                .await
                .and_then(|body| related_artists(&body)),
        },
        ApiRequest::AlbumQueueTracks {
            id,
            offset,
            request,
        } => ApiResponse::AlbumQueueTracks {
            offset: *offset,
            request: *request,
            result: album_page(reader, id, *offset).await,
        },
        ApiRequest::AlbumPlaylistTracks {
            id,
            offset,
            request,
        } => ApiResponse::AlbumPlaylistTracks {
            offset: *offset,
            request: *request,
            result: album_page(reader, id, *offset).await,
        },
        ApiRequest::SearchPlaylists { query, serial } => ApiResponse::SearchPlaylists {
            query: query.clone(),
            serial: *serial,
            result: read(free::search_query(SearchKind::Playlists, query, 20))
                .await
                .map(|body| playlists_found(&body)),
        },
        ApiRequest::PlaySearch {
            kind,
            query,
            serial,
        } => ApiResponse::PlaySearch {
            query: query.clone(),
            serial: *serial,
            result: read(free::search_query(search_kind(kind), query, 1))
                .await
                .map(|body| best_match(search_kind(kind), &body)),
        },
        _ => return None,
    })
}

/// One page of an album's songs, to queue it or add it to a playlist.
async fn album_page(
    reader: &crate::web_player::Reader,
    id: &str,
    offset: u32,
) -> Result<Page<Track>, ApiError> {
    let query = free::album_query(&format!("spotify:album:{id}"), offset, 50);
    free::answer(reader.query(&query).await)
        .and_then(|body| free::album(&body, offset))
        .map(|album| album.tracks.unwrap_or_default())
}

/// The helper reports playback through `LocalState` and handles device
/// requests itself. Never send Free playback commands to the Web API.
/// The first state read at sign-in can precede the helper becoming ready.
pub fn local_answer(request: &ApiRequest) -> Option<ApiResponse> {
    let refused = || ApiError::Status {
        status: 403,
        message: "Spotify Free uses the web player for playback controls.".into(),
    };
    Some(match request {
        ApiRequest::PlaybackState { seq } => ApiResponse::PlaybackState {
            seq: *seq,
            result: Ok(None),
        },
        ApiRequest::Queue { seq } => ApiResponse::Queue {
            seq: *seq,
            result: Err(refused()),
        },
        ApiRequest::Remote { action, .. } => ApiResponse::Remote {
            action: *action,
            result: Err(refused()),
        },
        _ => return None,
    })
}

/// The account's other devices, as the web player lists them. This computer
/// is left out: the picker adds it itself, under the name chosen here.
fn devices(body: &Value) -> Vec<Device> {
    let text = |device: &Value, key: &str| device[key].as_str().unwrap_or_default().to_owned();
    body["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|device| device["local"] != true)
        .filter(|device| device["id"].as_str().is_some_and(|id| !id.is_empty()))
        .filter(|device| device["refused"] != "unavailable" || device["active"] == true)
        .map(|device| {
            let refused = device["refused"].as_str();
            Device {
                id: Some(text(device, "id")),
                name: text(device, "name"),
                is_active: device["active"] == true,
                is_restricted: refused.is_some_and(|reason| reason != "unavailable"),
                needs_premium: refused == Some("premium"),
                volume_percent: device["volume"]
                    .as_u64()
                    .map(|volume| crate::app::volume_to_percent(volume.min(65535) as u16)),
                supports_volume: Some(device["volume"].is_u64()),
                kind: text(device, "type"),
            }
        })
        .collect()
}

/// The artists Spotify lists as related, from the artist's page.
pub fn related_artists(body: &Value) -> Result<Vec<Artist>, ApiError> {
    let artist = body
        .pointer("/data/artistUnion")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no artist".into()))?;
    let rows = artist
        .pointer("/relatedContent/relatedArtists/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Each row has the shape of an artist page's own header.
    Ok(rows
        .iter()
        .filter_map(|row| {
            free::artist_overview(&serde_json::json!({"data": {"artistUnion": row}})).ok()
        })
        .collect())
}

/// The playlists a playlist search found.
pub fn playlists_found(body: &Value) -> Page<Playlist> {
    free::search_results(&[(SearchKind::Playlists, body.clone())])
        .playlists
        .unwrap_or_default()
}

fn search_kind(kind: &str) -> SearchKind {
    match kind {
        "album" => SearchKind::Albums,
        "artist" => SearchKind::Artists,
        "playlist" => SearchKind::Playlists,
        _ => SearchKind::Tracks,
    }
}

/// The URI of the first thing a search found: what `play-search` plays.
pub fn best_match(kind: SearchKind, body: &Value) -> Option<String> {
    let found = free::search_results(&[(kind, body.clone())]);
    match kind {
        SearchKind::Tracks => first(found.tracks, |track: Track| track.uri),
        SearchKind::Albums => first(found.albums, |album| album.uri),
        SearchKind::Artists => first(found.artists, |artist| artist.uri),
        SearchKind::Playlists => first(found.playlists, |playlist| playlist.uri),
        SearchKind::Podcasts => first(found.shows, |show| show.uri),
    }
}

fn first<T>(page: Option<Page<T>>, uri: impl FnOnce(T) -> String) -> Option<String> {
    page?.items.into_iter().next().map(uri)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::RemoteAction;

    fn body(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    const RELATED: &str = include_str!("testdata/free/related-artists.json");
    const SEARCH_PLAYLISTS: &str = include_str!("testdata/free/search-playlists.json");
    const SEARCH_TRACKS: &str = include_str!("testdata/free/search-tracks.json");
    const ALBUM: &str = include_str!("testdata/free/album.json");

    /// An artist's page lists the artists Spotify relates to them.
    #[test]
    fn related_artists_come_from_the_artists_page() {
        let artists = related_artists(&body(RELATED)).unwrap();
        assert_eq!(artists.len(), 3);
        assert_eq!(artists[0].name, "Nile Rodgers");
        assert_eq!(artists[0].id, "3yDIp0kaq9EFKe07X1X2rz");
        assert_eq!(artists[0].uri, "spotify:artist:3yDIp0kaq9EFKe07X1X2rz");
        assert_eq!(artists[0].images.len(), 3);
    }

    /// A page with no related artists says so instead of failing.
    #[test]
    fn an_artist_without_related_artists_has_none() {
        let page = serde_json::json!({"data": {"artistUnion": {"uri": "spotify:artist:a"}}});
        assert_eq!(related_artists(&page).unwrap(), Vec::new());
        assert!(related_artists(&serde_json::json!({"data": null})).is_err());
    }

    /// A playlist search gives the playlists found and how many there are.
    #[test]
    fn a_playlist_search_lists_the_playlists_found() {
        let page = playlists_found(&body(SEARCH_PLAYLISTS));
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.total, 195);
        assert_eq!(page.items[0].name, "Daft Punk Greatest Hits");
        assert_eq!(page.items[0].uri, "spotify:playlist:2jTy5QwqWJ1ZUv2XeJPYbn");
        assert_eq!(page.items[0].owner.id.as_deref(), Some("owner1"));
    }

    /// `play-search` plays the first song, or playlist, found.
    #[test]
    fn play_search_plays_the_first_match() {
        assert_eq!(
            best_match(SearchKind::Tracks, &body(SEARCH_TRACKS)).as_deref(),
            Some("spotify:track:2cGxRwrMyEAp8dEbuZaVv6")
        );
        assert_eq!(
            best_match(SearchKind::Playlists, &body(SEARCH_PLAYLISTS)).as_deref(),
            Some("spotify:playlist:2jTy5QwqWJ1ZUv2XeJPYbn")
        );
        assert_eq!(
            best_match(SearchKind::Albums, &body(SEARCH_TRACKS)),
            None,
            "no albums in a song search"
        );
    }

    /// Queueing an album reads its songs from the album page.
    #[test]
    fn an_album_queues_the_songs_on_its_page() {
        let songs = free::album(&body(ALBUM), 0).unwrap().tracks.unwrap();
        assert!(!songs.items.is_empty());
        assert!(songs.items[0].uri.starts_with("spotify:track:"));
    }

    /// The helper lists devices, but the Web API never gets playback commands.
    #[test]
    fn a_free_sign_in_answers_player_requests_itself() {
        match local_answer(&ApiRequest::PlaybackState { seq: 7 }) {
            Some(ApiResponse::PlaybackState {
                seq: 7,
                result: Ok(None),
            }) => {}
            other => panic!("playback state: {other:?}"),
        }
        assert!(local_answer(&ApiRequest::Devices).is_none());
        match local_answer(&ApiRequest::Queue { seq: 3 }) {
            Some(ApiResponse::Queue { seq: 3, result }) => assert!(result.is_err()),
            other => panic!("queue: {other:?}"),
        }
        let remote = ApiRequest::Remote {
            action: RemoteAction::Next,
            device_id: None,
            play: None,
            position_ms: 0,
            percent: 0,
            flag: false,
            repeat: String::new(),
        };
        match local_answer(&remote) {
            Some(ApiResponse::Remote {
                action: RemoteAction::Next,
                result: Err(_),
            }) => {}
            other => panic!("remote: {other:?}"),
        }
        assert!(local_answer(&ApiRequest::Me).is_none());
    }

    #[test]
    fn free_device_rows_keep_restrictions_and_omit_missing_ids() {
        let listed = devices(&serde_json::json!({"devices": [
            {"id": null, "name": "Missing"},
            {"id": "", "name": "Empty"},
            {"id": "here", "name": "Web Player (Safari)", "type": "computer", "local": true, "active": true, "volume": 65535, "refused": "unavailable"},
            {"id": "laptop", "name": "Laptop", "type": "computer", "local": false, "active": false, "volume": 32768, "refused": null},
            {"id": "phone", "name": "Phone", "type": "smartphone", "local": false, "active": false, "volume": null, "refused": "premium"},
            {"id": "gone", "name": "Gone", "type": "speaker", "local": false, "active": false, "volume": 0, "refused": "unavailable"},
        ]}));
        let ids: Vec<_> = listed
            .iter()
            .filter_map(|device| device.id.as_deref())
            .collect();
        assert_eq!(ids, ["laptop", "phone"]);
        assert!(!listed[0].is_restricted && listed[0].volume_percent == Some(50));
        assert!(listed[1].is_restricted && listed[1].needs_premium);
        assert_eq!(listed[1].supports_volume, Some(false));
    }
}

#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore = "needs the helper signed in to Spotify"]
    fn the_remaining_reads_answer_through_the_helper() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let player = crate::web_player::WebPlayer::start(
            std::sync::Arc::new(|_| {}),
            std::sync::Arc::new(|_| {}),
            None,
        )
        .unwrap();
        let reader = player.reader();
        let ask = |request: ApiRequest| runtime.block_on(handle(&reader, None, &request)).unwrap();
        let ApiResponse::RelatedArtists { result, .. } = ask(ApiRequest::RelatedArtists {
            id: "4tZwfgrHOc3mvqYlEYSvVi".into(),
        }) else {
            panic!()
        };
        let related = result.unwrap();
        let ApiResponse::AlbumQueueTracks { result, .. } = ask(ApiRequest::AlbumQueueTracks {
            id: "4m2880jivSbbyEGAKfITCa".into(),
            offset: 0,
            request: 1,
        }) else {
            panic!()
        };
        let queued = result.unwrap();
        let ApiResponse::SearchPlaylists { result, .. } = ask(ApiRequest::SearchPlaylists {
            query: "daft punk".into(),
            serial: 1,
        }) else {
            panic!()
        };
        let playlists = result.unwrap();
        let mut matches = Vec::new();
        for kind in ["track", "album", "artist", "playlist"] {
            let ApiResponse::PlaySearch { result, .. } = ask(ApiRequest::PlaySearch {
                kind: kind.into(),
                query: "daft punk".into(),
                serial: 1,
            }) else {
                panic!()
            };
            matches.push(result.unwrap().expect("a match"));
        }
        eprintln!(
            "related artists: {}, album queue songs: {}/{}, playlists found: {}/{}, play-search: {matches:?}",
            related.len(),
            queued.items.len(),
            queued.total,
            playlists.items.len(),
            playlists.total,
        );
        assert!(!related.is_empty() && !queued.items.is_empty() && !playlists.items.is_empty());
    }
}
