//! Reads for a Spotify Free account, through Spotify's own web player.
//!
//! Spotify closed the shared Web API app to new sign-ins, and lets only
//! Premium accounts make an app of their own. A Free account signs in on
//! Spotify's own page in the playback helper instead, and its reads go
//! through the web player's own API (`pathfinder`), which the page makes
//! with its own sign-in (`web_player::WebPlayer::query`). Spotify answers
//! the official Web API for that sign-in with "rate limit exceeded" from the
//! first request (tried 2026-10-26), so these are the web player's queries,
//! shaped here as the Web API answers them.
//!
//! The queries are the web player's persisted queries: an operation name
//! and the hash of its query text, recorded from open.spotify.com. Spotify
//! changes a hash when it changes the query; the answer is then an error,
//! never another account's data.

use serde_json::{Value, json};

use crate::api::ApiError;
use crate::api::models::{
    Album, Artist, ArtistRef, Context, CursorPage, Cursors, Image, Owner, Page, PlayHistory,
    PlayableItem, Playlist, PlaylistItem, SavedAlbum, SavedTrack, SearchResults, Track, TrackCount,
    User, UserRef,
};

pub(crate) fn persisted(operation: &str, hash: &str, variables: Value) -> Value {
    json!({
        "operationName": operation,
        "variables": variables,
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
    })
}

/// The signed-in account's name, username and avatar.
pub fn profile_query() -> Value {
    persisted(
        "profileAttributes",
        "08ffb4730af3746e04a8301396f20875dbbce10c75243803091a9274eacc8ac0",
        json!({}),
    )
}

/// The signed-in account's plan and country.
pub fn account_query() -> Value {
    persisted(
        "accountAttributes",
        "d48062d0df0a256ff78ed9e232b83d238dcd710b371efd304b0e178b62595582",
        json!({}),
    )
}

/// The account's saved songs and albums, newest first, as one page of the
/// collection service. The page sends it to `collection/v2/paging`.
pub fn collection_query(username: &str, limit: u32) -> Value {
    json!({"collection": {"username": username, "set": "collection", "limit": limit}})
}

/// The songs among the collection's rows, newest first, with when each was
/// saved (seconds since the epoch).
pub fn liked_uris(body: &Value) -> Vec<(String, Option<String>)> {
    body.get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let uri = str_at(row, "/uri")?;
            uri.starts_with("spotify:track:").then(|| {
                let added = str_at(row, "/added_at")
                    .and_then(|seconds| seconds.parse::<i64>().ok())
                    .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
                    .map(|at| at.to_string());
                (uri.to_owned(), added)
            })
        })
        .collect()
}

/// The details of up to 50 songs, by URI.
pub fn tracks_query(uris: &[String]) -> Value {
    persisted(
        "decorateContextTracks",
        "383de00240775c39a6afe0b1055dc562b2a3930894201f9762f3fc32a74971c7",
        json!({"uris": uris}),
    )
}

/// A page of Liked Songs: the saved songs at `offset`, with their details.
pub fn saved_page(
    saved: &[(String, Option<String>)],
    details: &Value,
    offset: u32,
) -> Page<SavedTrack> {
    let songs: std::collections::HashMap<String, Track> = details
        .pointer("/data/tracks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|song| track(song, None))
        .map(|song| (song.uri.clone(), song))
        .collect();
    let total = u32::try_from(saved.len()).unwrap_or(u32::MAX);
    let start = (offset as usize).min(saved.len());
    let rows = &saved[start..(start + 50).min(saved.len())];
    let items = rows
        .iter()
        .filter_map(|(uri, added)| {
            Some(SavedTrack {
                added_at: added.clone(),
                track: songs.get(uri)?.clone(),
            })
        })
        .collect();
    Page {
        items,
        total,
        limit: 50,
        offset,
        next: next(offset, rows.len(), total),
    }
}

/// One page of the account's library: playlists, albums and the Liked Songs
/// collection, newest first, as the web player's sidebar lists them.
pub fn library_query(offset: u32, limit: u32) -> Value {
    persisted(
        "libraryV3",
        "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455",
        json!({
            "filters": [], "order": null, "textFilter": "",
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "PRERELEASES_V2", "CLIPS", "EVENTS"],
            "limit": limit, "offset": offset, "flatten": true, "expandedFolders": [],
            "folderUri": null, "includeFoldersWhenFlattening": false,
        }),
    )
}

/// One song.
pub fn track_query(uri: &str) -> Value {
    persisted(
        "getTrack",
        "fe16b8083eec2305854db612ca75589bcb71e009dc7a4d014f29bd534a4c01f5",
        json!({"uri": uri, "includeVideoAssociationItems": false}),
    )
}

/// A song from its own answer. The web player names its first artist apart
/// from the others.
pub fn single_track(body: &Value) -> Result<Track, ApiError> {
    let data = body
        .pointer("/data/trackUnion")
        .filter(|value| value.get("uri").is_some())
        .ok_or_else(|| ApiError::Decode("Spotify sent no song".into()))?;
    let mut song =
        track(data, None).ok_or_else(|| ApiError::Decode("Spotify sent no song".into()))?;
    song.artists = artists(data.get("firstArtist"));
    song.artists.extend(artists(data.get("otherArtists")));
    Ok(song)
}

/// The account's saved albums, newest first, from the library.
pub fn saved_albums_query(offset: u32, limit: u32) -> Value {
    persisted(
        "libraryV3",
        "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455",
        json!({
            "filters": ["Albums"], "order": null, "textFilter": "",
            "features": [], "limit": limit, "offset": offset, "flatten": true,
            "expandedFolders": [], "folderUri": null, "includeFoldersWhenFlattening": false,
        }),
    )
}

/// An artist's page: profile, avatar and top songs.
pub fn artist_query(uri: &str) -> Value {
    persisted(
        "queryArtistOverview",
        "eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7",
        json!({"uri": uri, "locale": "", "preReleaseV2": true, "includeMusicVideoPreviews":false}),
    )
}

/// One page of an artist's releases, newest first.
pub fn discography_query(uri: &str, offset: u32, limit: u32) -> Value {
    persisted(
        "queryArtistDiscographyAll",
        "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
        json!({"uri": uri, "offset": offset, "limit": limit, "order": "DATE_DESC"}),
    )
}

/// One kind of search: `searchTracks`, `searchAlbums`, `searchArtists`,
/// `searchPlaylists` or `searchPodcasts`.
pub fn search_query(kind: SearchKind, term: &str, limit: u32) -> Value {
    let (operation, hash) = match kind {
        SearchKind::Tracks => (
            "searchTracks",
            "b02683192a98dde7966b5e6655a79eeb62713eab703eda9902c932818dd52751",
        ),
        SearchKind::Albums => (
            "searchAlbums",
            "202cb3305e31e5a0767ba7925f28bd728cf8f8b0217e6da43909056071cd70e9",
        ),
        SearchKind::Artists => (
            "searchArtists",
            "7bf95d754fdbe32c8b161fbbe54d1ae50974900df4dce4c8f1afcbcad153224d",
        ),
        SearchKind::Playlists => (
            "searchPlaylists",
            "d520014e748f9ea44f7707d8df1819867ac1205e8b7f3e28f22fe5fc858921b1",
        ),
        SearchKind::Podcasts => (
            "searchPodcasts",
            "0195d9f61b43606d490bca64c3456e3593528cea6cc05c7e822c7c42beed0f4e",
        ),
    };
    persisted(
        operation,
        hash,
        json!({
            "searchTerm": term, "offset": 0, "limit": limit, "numberOfTopResults": limit,
            "includeAudiobooks": false, "includeAuthors": false, "includePreReleases": false,
            "includeAlbumPreReleases": false, "includeEpisodeContentRatingsV2": false,
        }),
    )
}

/// What a search asks Spotify's web player for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    Tracks,
    Albums,
    Artists,
    Playlists,
    Podcasts,
}

/// An album header from a list row (library, search, discography).
pub(crate) fn album_header(data: &Value) -> Option<Album> {
    let uri = str_at(data, "/uri")?;
    if !uri.starts_with("spotify:album:") {
        return None;
    }
    Some(Album {
        id: uri_id(uri)?,
        uri: uri.to_owned(),
        name: str_at(data, "/name").unwrap_or_default().to_owned(),
        album_type: str_at(data, "/type").map(str::to_ascii_lowercase),
        images: images(data.get("coverArt")),
        artists: artists(data.get("artists")),
        release_date: str_at(data, "/date/isoString")
            .map(|date| date.chars().take(10).collect())
            .or_else(|| u32_at(data, "/date/year").map(|year| year.to_string())),
        total_tracks: u32_at(data, "/tracks/totalCount"),
        ..Album::default()
    })
}

/// An artist from a list row or the artist's own page.
pub(crate) fn artist(data: &Value) -> Option<Artist> {
    let uri = str_at(data, "/uri")?;
    Some(Artist {
        id: uri_id(uri)?,
        uri: uri.to_owned(),
        name: str_at(data, "/profile/name").unwrap_or_default().to_owned(),
        images: images(data.pointer("/visuals/avatarImage")),
        ..Artist::default()
    })
}

pub(crate) fn page<T>(items: Vec<T>, offset: u32, rows: usize, total: u32) -> Page<T> {
    Page {
        items,
        total,
        limit: u32::try_from(rows).unwrap_or(u32::MAX),
        offset,
        next: next(offset, rows, total),
    }
}

/// A page of the account's saved albums.
pub fn saved_albums(body: &Value, offset: u32) -> Result<Page<SavedAlbum>, ApiError> {
    let library = body
        .pointer("/data/me/libraryV3")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no library".into()))?;
    let rows = library
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let items = rows
        .iter()
        .filter_map(|row| {
            Some(SavedAlbum {
                added_at: str_at(row, "/addedAt/isoString").map(str::to_owned),
                album: album_header(row.pointer("/item/data")?)?,
            })
        })
        .collect();
    Ok(page(
        items,
        offset,
        rows.len(),
        u32_at(library, "/totalCount").unwrap_or_default(),
    ))
}

/// An artist from their page. The overview carries the follower count the
/// web player's artist page shows (`artistUnion.stats.followers`), which
/// the shared artist parser leaves out.
pub fn artist_overview(body: &Value) -> Result<Artist, ApiError> {
    let data = body.pointer("/data/artistUnion");
    let mut artist = data
        .and_then(artist)
        .ok_or_else(|| ApiError::Decode("Spotify sent no artist".into()))?;
    artist.followers = data
        .and_then(|data| data.pointer("/stats/followers"))
        .and_then(Value::as_u64)
        .map(|total| crate::api::models::Followers { total });
    if let Some(data) =
        data.filter(|d| d.get("goods").is_some() || d.pointer("/profile/biography").is_some())
    {
        artist.web_overview = Some(Box::new(crate::free_artist::overview(data)));
    }
    Ok(artist)
}

/// An artist's top songs from their page.
pub fn artist_top_tracks(body: &Value) -> Result<Vec<Track>, ApiError> {
    let rows = body
        .pointer("/data/artistUnion/discography/topTracks/items")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::Decode("Spotify sent no top songs".into()))?;
    Ok(rows
        .iter()
        .filter_map(|row| track(row.get("track")?, None))
        .collect())
}

/// A page of an artist's releases.
pub fn discography(body: &Value, offset: u32) -> Result<Page<Album>, ApiError> {
    let all = body
        .pointer("/data/artistUnion/discography/all")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no releases".into()))?;
    let rows = all
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let items = rows
        .iter()
        .filter_map(|row| album_header(row.pointer("/releases/items/0")?))
        .collect();
    Ok(page(
        items,
        offset,
        rows.len(),
        u32_at(all, "/totalCount").unwrap_or_default(),
    ))
}

/// Search answers, folded into the Web API's search results.
pub fn search_results(answers: &[(SearchKind, Value)]) -> SearchResults {
    let mut results = SearchResults::default();
    for (kind, body) in answers {
        let (key, rows_at) = match kind {
            SearchKind::Tracks => ("tracksV2", "/item/data"),
            SearchKind::Albums => ("albumsV2", "/data"),
            SearchKind::Artists => ("artists", "/data"),
            SearchKind::Playlists => ("playlists", "/data"),
            SearchKind::Podcasts => ("podcasts", "/data"),
        };
        let Some(section) = body.pointer(&format!("/data/searchV2/{key}")) else {
            continue;
        };
        let rows = section
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let total = u32_at(section, "/totalCount").unwrap_or_default();
        let data = rows.iter().filter_map(|row| row.pointer(rows_at));
        match kind {
            SearchKind::Tracks => {
                let items = data.filter_map(|data| track(data, None)).collect();
                results.tracks = Some(page(items, 0, rows.len(), total));
            }
            SearchKind::Albums => {
                let items = data.filter_map(album_header).collect();
                results.albums = Some(page(items, 0, rows.len(), total));
            }
            SearchKind::Artists => {
                let items = data.filter_map(artist).collect();
                results.artists = Some(page(items, 0, rows.len(), total));
            }
            SearchKind::Playlists => {
                let items = data.filter_map(playlist_header).collect();
                results.playlists = Some(page(items, 0, rows.len(), total));
            }
            SearchKind::Podcasts => {
                let items = data
                    .filter(|data| str_at(data, "/__typename") == Some("Podcast"))
                    .filter_map(crate::free_podcasts::search_show)
                    .collect();
                results.shows = Some(page(items, 0, rows.len(), total));
            }
        }
    }
    results
}

/// Whether each of these songs, albums or artists is in the library.
pub fn contains_query(uris: &[String]) -> Value {
    persisted(
        "areEntitiesInLibrary",
        "134337999233cc6fdd6b1e6dbf94841409f04a946c5c7b744b09ba0dfe5a85ed",
        json!({"uris": uris}),
    )
}

/// The answer to `contains_query`, in the order asked.
pub fn contains(body: &Value, asked: usize) -> Result<Vec<bool>, ApiError> {
    let rows = body
        .pointer("/data/lookup")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() == asked)
        .ok_or_else(|| ApiError::Decode("Spotify sent no library answer".into()))?;
    Ok(rows
        .iter()
        .map(|row| {
            row.pointer("/data/saved")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .collect())
}

/// The artists the account follows, from the library.
pub fn followed_artists_query(offset: u32, limit: u32) -> Value {
    persisted(
        "libraryV3",
        "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455",
        json!({
            "filters": ["Artists"], "order": null, "textFilter": "",
            "features": [], "limit": limit, "offset": offset, "flatten": true,
            "expandedFolders": [], "folderUri": null, "includeFoldersWhenFlattening": false,
        }),
    )
}

/// A page of followed artists, with the next offset as the cursor.
pub fn followed_artists(body: &Value, offset: u32) -> Result<CursorPage<Artist>, ApiError> {
    let library = body
        .pointer("/data/me/libraryV3")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no library".into()))?;
    let rows = library
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let total = u32_at(library, "/totalCount").unwrap_or_default();
    let items = rows
        .iter()
        .filter_map(|row| artist(row.pointer("/item/data")?))
        .collect();
    let fetched = offset.saturating_add(u32::try_from(rows.len()).unwrap_or(u32::MAX));
    let after = (fetched < total && !rows.is_empty()).then(|| fetched.to_string());
    Ok(CursorPage {
        items,
        total: Some(total),
        next: after.clone(),
        cursors: Some(Cursors {
            after,
            before: None,
        }),
    })
}

/// The account's recently played lists, newest first. The page sends it to
/// `recently-played/v3`.
pub fn recently_played_query(username: &str, limit: u32) -> Value {
    json!({"recentlyPlayed": {"username": username, "limit": limit}})
}

/// The last song played in each recently played list, newest first, with
/// the list it was played from.
pub fn recent_contexts(body: &Value) -> Vec<(String, String, Option<String>)> {
    body.get("playContexts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let track = str_at(row, "/lastPlayedTrackUri")?;
            track.starts_with("spotify:track:").then(|| {
                let played = row
                    .get("lastPlayedTime")
                    .and_then(Value::as_i64)
                    .and_then(|millis| jiff::Timestamp::from_millisecond(millis).ok())
                    .map(|at| at.to_string());
                (
                    track.to_owned(),
                    str_at(row, "/uri").unwrap_or_default().to_owned(),
                    played,
                )
            })
        })
        .collect()
}

/// Recently played, as the Web API's play history: each list's last song
/// with its details.
pub fn recently_played(
    contexts: &[(String, String, Option<String>)],
    details: &Value,
) -> CursorPage<PlayHistory> {
    let songs: std::collections::HashMap<String, Track> = details
        .pointer("/data/tracks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|song| track(song, None))
        .map(|song| (song.uri.clone(), song))
        .collect();
    let items = contexts
        .iter()
        .filter_map(|(track, context, played)| {
            Some(PlayHistory {
                track: songs.get(track)?.clone(),
                played_at: played.clone(),
                context: (!context.is_empty()).then(|| Context {
                    kind: context.split(':').nth(1).unwrap_or_default().to_owned(),
                    uri: context.clone(),
                }),
            })
        })
        .collect();
    CursorPage {
        items,
        ..CursorPage::default()
    }
}

/// The web player's Home: its shelves, in order.
pub fn home_query(timezone: &str) -> Value {
    persisted(
        "home",
        "5fb7da7a03ee2776c0670856609cb85a189a3cecc36cc160b91cde79063b9cf1",
        json!({
            "timeZone": timezone, "sp_t": "", "facet": "", "sectionItemsLimit": 20,
            "includeHomeChapterVideoCards": false,
            "homeEndUserIntegration": "INTEGRATION_WEB_PLAYER",
            "includeEpisodeContentRatingsV2": false,
        }),
    )
}

/// Home's first two playlist shelves: the account's Made For mixes and its
/// top mixes, in the order Spotify's own Home shows them.
pub fn home_shelves(body: &Value) -> Result<(Vec<Playlist>, Vec<Playlist>), ApiError> {
    let sections = body
        .pointer("/data/home/sectionContainer/sections/items")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::Decode("Spotify sent no Home".into()))?;
    let mut shelves = sections.iter().filter_map(|section| {
        if section.pointer("/data/__typename").and_then(Value::as_str)
            != Some("HomeGenericSectionData")
        {
            return None;
        }
        let playlists: Vec<Playlist> = section
            .pointer("/sectionItems/items")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|item| {
                let data = item.pointer("/content/data")?;
                (data.get("__typename").and_then(Value::as_str) == Some("Playlist"))
                    .then(|| playlist_header(data))
                    .flatten()
            })
            .collect();
        (!playlists.is_empty()).then_some(playlists)
    });
    let made_for_you = shelves.next().unwrap_or_default();
    let top_mixes = shelves.next().unwrap_or_default();
    Ok((made_for_you, top_mixes))
}

/// One page of a playlist.
pub fn playlist_query(uri: &str, offset: u32, limit: u32) -> Value {
    persisted(
        "fetchPlaylist",
        "21ea11a6ac75a5f3e01fd365d29c18e0a4a8b7dc09f89bbb5d73910190c6acaf",
        json!({
            "uri": uri, "offset": offset, "limit": limit,
            "enableWatchFeedEntrypoint": false, "includeEpisodeContentRatingsV2": true,
        }),
    )
}

/// An album and one page of its songs.
pub fn album_query(uri: &str, offset: u32, limit: u32) -> Value {
    persisted(
        "getAlbum",
        "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f",
        json!({"uri": uri, "locale": "", "offset": offset, "limit": limit}),
    )
}

fn str_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

pub(crate) fn u32_at(value: &Value, pointer: &str) -> Option<u32> {
    value
        .pointer(pointer)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

/// The id at the end of a `spotify:kind:id` URI.
fn uri_id(uri: &str) -> Option<String> {
    uri.rsplit(':')
        .next()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Images from the web player's `{sources: [{url, width, height}]}`.
fn images(value: Option<&Value>) -> Vec<Image> {
    value
        .and_then(|value| value.get("sources"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|source| {
            Some(Image {
                url: str_at(source, "/url")?.to_owned(),
                width: u32_at(source, "/width"),
                height: u32_at(source, "/height"),
            })
        })
        .collect()
}

fn artists(value: Option<&Value>) -> Vec<ArtistRef> {
    value
        .and_then(|value| value.get("items"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|artist| {
            let uri = str_at(artist, "/uri")?;
            Some(ArtistRef {
                id: uri_id(uri),
                name: str_at(artist, "/profile/name")
                    .unwrap_or_default()
                    .to_owned(),
                uri: Some(uri.to_owned()),
            })
        })
        .collect()
}

/// A song as the web player gives it, in a playlist or an album.
pub(crate) fn track(data: &Value, album: Option<&Album>) -> Option<Track> {
    let uri = str_at(data, "/uri")?;
    if !uri.starts_with("spotify:track:") {
        return None;
    }
    let album = album.cloned().or_else(|| {
        let album = data.get("albumOfTrack")?;
        let uri = str_at(album, "/uri")?;
        Some(Album {
            id: uri_id(uri).unwrap_or_default(),
            uri: uri.to_owned(),
            name: str_at(album, "/name").unwrap_or_default().to_owned(),
            images: images(album.get("coverArt")),
            artists: artists(album.get("artists")),
            ..Album::default()
        })
    });
    Some(Track {
        id: uri_id(uri),
        name: str_at(data, "/name").unwrap_or_default().to_owned(),
        uri: uri.to_owned(),
        duration_ms: u32_at(data, "/trackDuration/totalMilliseconds")
            .or_else(|| u32_at(data, "/duration/totalMilliseconds"))
            .unwrap_or_default(),
        explicit: str_at(data, "/contentRating/label") == Some("EXPLICIT"),
        artists: artists(data.get("artists")),
        album,
        track_number: u32_at(data, "/trackNumber"),
        disc_number: u32_at(data, "/discNumber"),
        is_playable: data
            .pointer("/playability/playable")
            .and_then(Value::as_bool),
        ..Track::default()
    })
}

/// A playlist's header, from a library row or the playlist's own answer.
pub(crate) fn playlist_header(data: &Value) -> Option<Playlist> {
    let uri = str_at(data, "/uri")?;
    let owner = data.pointer("/ownerV2/data");
    Some(Playlist {
        id: uri_id(uri)?,
        uri: uri.to_owned(),
        name: str_at(data, "/name").unwrap_or_default().to_owned(),
        description: str_at(data, "/description").map(str::to_owned),
        images: data
            .pointer("/images/items/0")
            .map(|image| images(Some(image)))
            .unwrap_or_default(),
        owner: Owner {
            id: owner
                .and_then(|owner| str_at(owner, "/username"))
                .map(str::to_owned),
            display_name: owner
                .and_then(|owner| str_at(owner, "/name"))
                .map(str::to_owned),
            uri: owner
                .and_then(|owner| str_at(owner, "/uri"))
                .map(str::to_owned),
        },
        web_members: crate::free_profiles::members(data),
        tracks: u32_at(data, "/content/totalCount").map(|total| TrackCount { total }),
        ..Playlist::default()
    })
}

/// A page of the account's playlists, from a page of its library. Albums,
/// folders and Liked Songs are left out: the app lists those elsewhere.
pub fn library_playlists(body: &Value, offset: u32) -> Result<Page<Playlist>, ApiError> {
    let library = body
        .pointer("/data/me/libraryV3")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no library".into()))?;
    let rows = library
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let items: Vec<Playlist> = rows
        .iter()
        .filter(|row| {
            row.pointer("/item/data/__typename").and_then(Value::as_str) == Some("Playlist")
        })
        .filter_map(|row| playlist_header(row.pointer("/item/data")?))
        .collect();
    let total = u32_at(library, "/totalCount").unwrap_or_default();
    let fetched = offset.saturating_add(u32::try_from(rows.len()).unwrap_or(u32::MAX));
    Ok(Page {
        total,
        limit: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        offset,
        next: (fetched < total && !rows.is_empty()).then(|| format!("libraryV3:{fetched}")),
        items,
    })
}

/// A playlist's header from its own answer.
pub fn playlist(body: &Value) -> Result<Playlist, ApiError> {
    body.pointer("/data/playlistV2")
        .filter(|value| value.get("uri").is_some())
        .and_then(playlist_header)
        .ok_or_else(|| ApiError::Decode("Spotify sent no playlist".into()))
}

/// The rows of a page of a playlist or of Liked Songs.
fn rows(body: &Value) -> Result<(&[Value], u32), ApiError> {
    let content = body
        .pointer("/data/playlistV2/content")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no songs".into()))?;
    let items = content
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok((items, u32_at(content, "/totalCount").unwrap_or_default()))
}

fn next(offset: u32, count: usize, total: u32) -> Option<String> {
    let fetched = offset.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
    (fetched < total && count > 0).then(|| format!("offset:{fetched}"))
}

/// The same playable rows for the playlist page and an ordered copy. The
/// page skips unsupported items, but a copy must reject an incomplete list.
pub(crate) fn playlist_playable(row: &Value) -> Option<PlayableItem> {
    let data = row.pointer("/itemV2/data")?;
    track(data, None)
        .map(PlayableItem::Track)
        .or_else(|| crate::free_podcasts::episode_data(data).map(PlayableItem::Episode))
}

/// A page of playlist songs and episodes, including who added each row.
pub fn playlist_items(body: &Value, offset: u32) -> Result<Page<PlaylistItem>, ApiError> {
    let (rows, total) = rows(body)?;
    let items = rows
        .iter()
        .filter_map(|row| {
            Some(PlaylistItem {
                added_at: str_at(row, "/addedAt/isoString").map(str::to_owned),
                added_by: str_at(row, "/addedBy/data/username")
                    .filter(|name| !name.is_empty())
                    .map(|name| UserRef {
                        id: Some(name.to_owned()),
                    }),
                item: Some(playlist_playable(row)?),
                ..PlaylistItem::default()
            })
        })
        .collect();
    Ok(Page {
        items,
        total,
        limit: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        offset,
        next: next(offset, rows.len(), total),
    })
}

/// An album with the page of its songs the query asked for.
pub fn album(body: &Value, offset: u32) -> Result<Album, ApiError> {
    let data = body
        .pointer("/data/albumUnion")
        .filter(|value| value.get("uri").is_some())
        .ok_or_else(|| ApiError::Decode("Spotify sent no album".into()))?;
    let uri = str_at(data, "/uri").unwrap_or_default();
    let mut album = Album {
        id: uri_id(uri).unwrap_or_default(),
        uri: uri.to_owned(),
        name: str_at(data, "/name").unwrap_or_default().to_owned(),
        album_type: str_at(data, "/type").map(str::to_ascii_lowercase),
        images: images(data.get("coverArt")),
        artists: artists(data.get("artists")),
        release_date: str_at(data, "/date/isoString").map(|date| date.chars().take(10).collect()),
        label: str_at(data, "/label").map(str::to_owned),
        ..Album::default()
    };
    let rows = data
        .pointer("/tracksV2/items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let total = u32_at(data, "/tracksV2/totalCount").unwrap_or_default();
    let header = Album {
        tracks: None,
        ..album.clone()
    };
    let songs: Vec<Track> = rows
        .iter()
        .filter_map(|row| track(row.get("track")?, Some(&header)))
        .collect();
    if offset == 0 {
        album.web_releases = Some(std::sync::Arc::new(crate::free_album_page::links(data)));
    }
    album.total_tracks = Some(total);
    album.tracks = Some(Page {
        items: songs,
        total,
        limit: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        offset,
        next: next(offset, rows.len(), total),
    });
    Ok(album)
}

/// The body of a successful answer, or why there is none.
pub fn answer(reply: crate::web_player::QueryReply) -> Result<Value, ApiError> {
    use crate::web_player::QueryReply;
    match reply {
        QueryReply::Answered { status, body } if (200..300).contains(&status) => {
            let value: Value =
                serde_json::from_str(&body).map_err(|error| ApiError::Decode(error.to_string()))?;
            if value.get("data").is_none_or(Value::is_null)
                && let Some(message) = value.pointer("/errors/0/message").and_then(Value::as_str)
            {
                return Err(ApiError::Decode(message.to_owned()));
            }
            Ok(value)
        }
        QueryReply::Answered { status: 401, .. } | QueryReply::SignedOut => {
            Err(ApiError::NotSignedIn)
        }
        QueryReply::Answered { status: 429, .. } => Err(ApiError::RateLimited),
        QueryReply::Answered { status, body } => Err(ApiError::Status {
            status,
            message: body.chars().take(200).collect(),
        }),
        QueryReply::Unavailable => Err(ApiError::Network(
            "Spotify's web player did not answer".into(),
        )),
    }
}

/// The account, as the Web API's `/me` gives it, from the web player's
/// profile and account answers.
pub fn user(profile: &Value, account: &Value) -> Result<User, ApiError> {
    let profile = profile
        .pointer("/data/me/profile")
        .filter(|value| value.is_object())
        .ok_or_else(|| ApiError::Decode("Spotify sent no profile".into()))?;
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let id = text(profile, "username")
        .ok_or_else(|| ApiError::Decode("Spotify sent no username".into()))?;
    let images = profile
        .pointer("/avatar/sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|source| {
            Some(Image {
                url: text(source, "url")?,
                width: source
                    .get("width")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                height: source
                    .get("height")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
            })
        })
        .collect();
    let account = account.pointer("/data/me/account");
    Ok(User {
        uri: text(profile, "uri").or_else(|| Some(format!("spotify:user:{id}"))),
        display_name: text(profile, "name"),
        images,
        // The Web API's own words for the plan.
        product: account
            .and_then(|account| text(account, "product"))
            .map(|product| product.to_ascii_lowercase()),
        country: account.and_then(|account| text(account, "country")),
        id,
    })
}

/// Album pages of play counts, as Spotify's album page reads them.
const PLAY_COUNT_PAGE: u32 = 50;
/// No album runs longer; a page that never ends stops here.
const MAX_PLAY_COUNT_ROWS: u32 = 1000;

/// The play counts in one answer to `queryArtistOverview` (its popular
/// songs) or `getAlbum` (one page of songs), with the rows it held and the
/// album's song total. The web player's own artist and album pages show
/// these, so a Free sign-in reads them through its page, as Premium reads
/// the same queries through librespot's session.
pub fn play_count_page(
    body: &Value,
    counts: &mut std::collections::HashMap<String, u64>,
) -> Result<(u32, u32), ApiError> {
    if let Some(top) = body.pointer("/data/artistUnion/discography/topTracks") {
        let rows = crate::session_reads::play_counts_from(top, counts);
        return Ok((u32::try_from(rows).unwrap_or(u32::MAX), 0));
    }
    let page = body
        .pointer("/data/albumUnion/tracksV2")
        .ok_or_else(|| ApiError::Decode("Spotify sent no play counts".into()))?;
    let rows = crate::session_reads::play_counts_from(page, counts);
    Ok((
        u32::try_from(rows).unwrap_or(u32::MAX),
        u32_at(page, "/totalCount").unwrap_or_default(),
    ))
}

/// Spotify's play count for each song of the album or artist `uri`, read
/// through the Free web player's page.
#[cfg(free_helper)]
pub async fn play_counts(
    reader: &crate::web_player::Reader,
    uri: &str,
) -> Result<crate::session_reads::PageMetadata, String> {
    let read = |query: Value| {
        let pending = reader.query(&query);
        async move { answer(pending.await) }
    };
    let mut counts = std::collections::HashMap::new();
    let mut unplayable = std::collections::HashSet::new();
    match crate::util::uri_kind(uri) {
        Some("artist") => {
            let body = read(artist_query(uri))
                .await
                .map_err(|error| error.to_string())?;
            play_count_page(&body, &mut counts).map_err(|error| error.to_string())?;
            if let Some(listeners) = crate::session_reads::monthly_listeners(&body) {
                counts.insert(uri.to_string(), listeners);
            }
        }
        Some("album") => {
            let mut offset = 0;
            loop {
                let body = read(album_query(uri, offset, PLAY_COUNT_PAGE))
                    .await
                    .map_err(|error| error.to_string())?;
                let (rows, total) =
                    play_count_page(&body, &mut counts).map_err(|error| error.to_string())?;
                if let Some(page) = body.pointer("/data/albumUnion/tracksV2") {
                    crate::session_reads::unplayable_from(page, &mut unplayable);
                }
                offset += rows;
                if rows == 0 || offset >= total || offset >= MAX_PLAY_COUNT_ROWS {
                    break;
                }
            }
        }
        _ => return Err("Spotify counts plays only for album and artist songs".into()),
    }
    // The Free query leaves out the prerelease, so no upcoming album here.
    Ok(crate::session_reads::PageMetadata {
        play_counts: counts,
        unplayable,
        upcoming: None,
    })
}

/// Whether an album answer is an EP, which the Web API files under singles.
/// The web player's `getAlbum` names the type (`albumUnion.type`: ALBUM,
/// SINGLE, COMPILATION or EP); `None` when it does not say.
pub fn album_is_ep(body: &Value) -> Option<bool> {
    body.pointer("/data/albumUnion/type")
        .and_then(Value::as_str)
        .map(|kind| kind == "EP")
}

/// A song's lyrics as the web player reads them: by song id and its cover's
/// own `i.scdn.co` URL (REA: the lyrics view passes the cover image's URL,
/// encoded, as `color-lyrics/v2/track/<id>/image/<url>`; a `spotify:image:`
/// id there answers 400). `None` for anything that is not a Spotify song with
/// an `i.scdn.co` cover.
pub fn lyrics_query(uri: &str, cover: Option<&str>) -> Option<Value> {
    let track = uri.strip_prefix("spotify:track:")?;
    let cover = cover?;
    let id = cover.strip_prefix("https://i.scdn.co/image/")?;
    if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(json!({"lyrics": {"track": track, "image": cover}}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_podcast_search_finds_podcasts_and_skips_audiobooks() {
        let body = json!({"data": {"searchV2": {"podcasts": {
            "totalCount": 2,
            "items": [
                {"data": {"__typename": "Podcast", "uri": "spotify:show:abc", "name": "Lex Fridman Podcast",
                    "publisher": {"name": "Lex Fridman"},
                    "coverArt": {"sources": [{"url": "https://i.scdn.co/image/x", "width": 64, "height": 64}]}}},
                {"data": {"__typename": "Audiobook", "uri": "spotify:show:book", "name": "A Book"}},
            ],
        }}}});
        let shows = search_results(&[(SearchKind::Podcasts, body)])
            .shows
            .unwrap();
        assert_eq!(shows.items.len(), 1);
        assert_eq!(shows.items[0].id, "abc");
        assert_eq!(shows.items[0].publisher, "Lex Fridman");
        assert_eq!(shows.items[0].images.len(), 1);
        assert_eq!(
            search_query(SearchKind::Podcasts, "lex", 20)["operationName"],
            "searchPodcasts"
        );
    }

    #[test]
    fn lyrics_are_asked_by_song_and_cover_as_the_web_player_asks() {
        let cover = "https://i.scdn.co/image/ab67616d0000b273c8b444df094279e70d0ed856";
        assert_eq!(
            lyrics_query("spotify:track:0DiWol3AO6WpXZgp0goxAV", Some(cover)),
            Some(json!({"lyrics": {
                "track": "0DiWol3AO6WpXZgp0goxAV",
                "image": "https://i.scdn.co/image/ab67616d0000b273c8b444df094279e70d0ed856",
            }}))
        );
        assert!(lyrics_query("spotify:episode:0DiWol3AO6WpXZgp0goxAV", Some(cover)).is_none());
        assert!(lyrics_query("spotify:track:0DiWol3AO6WpXZgp0goxAV", None).is_none());
        assert!(lyrics_query("spotify:track:x", Some("https://example.com/a.png")).is_none());
    }

    #[test]
    fn play_counts_come_from_the_artist_and_album_pages() {
        let mut counts = std::collections::HashMap::new();
        let artist = json!({"data": {"artistUnion": {"discography": {"topTracks": {"items": [
            {"track": {"uri": "spotify:track:a", "playcount": "10808862"}},
            {"track": {"uri": "spotify:track:b", "playcount": "7"}},
        ]}}}}});
        assert_eq!(play_count_page(&artist, &mut counts).unwrap(), (2, 0));
        let album = json!({"data": {"albumUnion": {"tracksV2": {"totalCount": 12, "items": [
            {"track": {"uri": "spotify:track:c", "playcount": "42"}},
        ]}}}});
        assert_eq!(play_count_page(&album, &mut counts).unwrap(), (1, 12));
        assert_eq!(counts.get("spotify:track:a"), Some(&10_808_862));
        assert_eq!(counts.get("spotify:track:c"), Some(&42));
        assert!(play_count_page(&json!({"data": {}}), &mut counts).is_err());

        // The web player's own album answer, recorded on a Free sign-in.
        let recorded: Value =
            serde_json::from_str(include_str!("testdata/free/album.json")).unwrap();
        let mut counts = std::collections::HashMap::new();
        assert_eq!(play_count_page(&recorded, &mut counts).unwrap(), (2, 13));
        assert_eq!(
            counts.get("spotify:track:0dEIca2nhcxDUV8C5QkPYb"),
            Some(&165_635_846)
        );
    }

    #[test]
    fn artist_overview_reads_the_follower_count() {
        let body = json!({"data": {"artistUnion": {
            "uri": "spotify:artist:4tZwfgrHOc3mvqYlEYSvVi",
            "profile": {"name": "Daft Punk"},
            "stats": {"followers": 10_204_311, "monthlyListeners": 31_000_000},
        }}});
        let artist = artist_overview(&body).unwrap();
        assert_eq!(artist.name, "Daft Punk");
        assert_eq!(artist.followers.map(|f| f.total), Some(10_204_311));
        let bare = json!({"data": {"artistUnion": {"uri": "spotify:artist:x"}}});
        assert!(artist_overview(&bare).unwrap().followers.is_none());
    }

    #[test]
    fn the_album_answer_says_whether_it_is_an_ep() {
        let recorded: Value =
            serde_json::from_str(include_str!("testdata/free/album.json")).unwrap();
        assert_eq!(
            album_is_ep(&recorded),
            Some(false),
            "the recorded album is an ALBUM"
        );
        let ep = json!({"data": {"albumUnion": {"type": "EP"}}});
        assert_eq!(album_is_ep(&ep), Some(true));
        assert_eq!(album_is_ep(&json!({"data": {}})), None);
    }
    use crate::web_player::QueryReply;

    /// The web player's answers, as recorded from open.spotify.com for a
    /// Free account, with the account's own values replaced.
    const PROFILE: &str = include_str!("testdata/free/profile-attributes.json");
    const ACCOUNT: &str = include_str!("testdata/free/account-attributes.json");

    #[test]
    fn a_free_account_reads_as_the_web_api_shapes_it() {
        let user = user(
            &serde_json::from_str(PROFILE).unwrap(),
            &serde_json::from_str(ACCOUNT).unwrap(),
        )
        .unwrap();
        assert_eq!(user.id, "listener1");
        assert_eq!(user.name(), "Listener One");
        assert_eq!(user.product.as_deref(), Some("free"));
        assert_eq!(user.country.as_deref(), Some("SE"));
        assert_eq!(user.uri.as_deref(), Some("spotify:user:listener1"));
        assert_eq!(user.images.len(), 2);
        assert_eq!(user.images[1].width, Some(300));
    }

    const LIBRARY: &str = include_str!("testdata/free/library.json");
    const PLAYLIST: &str = include_str!("testdata/free/playlist.json");
    const ALBUM: &str = include_str!("testdata/free/album.json");

    fn body(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    /// The library lists the account's playlists, without Liked Songs or
    /// albums, and says there is more past this page.
    #[test]
    fn the_library_lists_the_accounts_playlists() {
        let page = library_playlists(&body(LIBRARY), 0).unwrap();
        assert_eq!(page.items.len(), 5, "Liked Songs is not a playlist row");
        assert_eq!(page.total, 54);
        assert!(page.next.is_some(), "54 rows, 6 read");
        let first = &page.items[0];
        assert!(first.uri.starts_with("spotify:playlist:"));
        assert_eq!(first.id, first.uri.rsplit(':').next().unwrap());
        assert_eq!(first.owner.id.as_deref(), Some("listener1"));
        assert_eq!(first.owner.display_name.as_deref(), Some("Listener One"));
        assert_eq!(first.images.len(), 1);
    }

    /// A playlist page gives its songs with their album, artists and
    /// length, and where the next page starts.
    #[test]
    fn a_playlist_page_gives_its_songs() {
        let page = playlist_items(&body(PLAYLIST), 0).unwrap();
        assert_eq!(page.items.len(), 3);
        assert_eq!(page.total, 463);
        assert_eq!(page.next.as_deref(), Some("offset:3"));
        let Some(PlayableItem::Track(song)) = &page.items[0].item else {
            panic!("a song");
        };
        assert_eq!(song.uri, "spotify:track:3GWeTr5MQe85ybRi9nmCIc");
        assert_eq!(song.id.as_deref(), Some("3GWeTr5MQe85ybRi9nmCIc"));
        assert_eq!(song.duration_ms, 94_513);
        assert_eq!(song.track_number, Some(2));
        assert_eq!(song.artists[0].name, "Artist 1");
        let album = song.album.as_ref().unwrap();
        assert_eq!(album.name, "Album 1");
        assert_eq!(album.images.len(), 1);
        assert!(page.items[0].added_at.is_some());
        let header = playlist(&body(PLAYLIST)).unwrap();
        assert_eq!(header.name, "Playlist 1");
        assert_eq!(header.tracks.map(|count| count.total), Some(463));
    }

    /// Liked Songs: the saved songs in the order saved, each with its
    /// details, and a page past the end empty.
    #[test]
    fn liked_songs_page_through_the_saved_songs() {
        let collection = json!({"items": [
            {"uri": "spotify:track:a", "added_at": "1700000000"},
            {"uri": "spotify:album:x", "added_at": "1700000001"},
            {"uri": "spotify:track:b", "added_at": "1600000000"},
        ]});
        let saved = liked_uris(&collection);
        assert_eq!(saved.len(), 2, "albums are not songs");
        assert_eq!(saved[0].1.as_deref(), Some("2023-11-14T22:13:20Z"));
        let details = json!({"data": {"tracks": [
            {"uri": "spotify:track:b", "name": "B", "duration": {"totalMilliseconds": 2000}},
            {"uri": "spotify:track:a", "name": "A", "duration": {"totalMilliseconds": 1000}},
        ]}});
        let page = saved_page(&saved, &details, 0);
        assert_eq!(page.total, 2);
        assert_eq!(page.next, None);
        let names: Vec<_> = page
            .items
            .iter()
            .map(|item| item.track.name.as_str())
            .collect();
        assert_eq!(names, ["A", "B"], "in the order saved");
        assert_eq!(page.items[1].track.duration_ms, 2000);
        assert!(saved_page(&saved, &json!(null), 50).items.is_empty());
    }

    /// One song, with its first artist, album and length.
    #[test]
    fn a_song_reads_with_its_artist_and_album() {
        let song = single_track(&body(include_str!("testdata/free/track.json"))).unwrap();
        assert_eq!(song.name, "One More Time");
        assert_eq!(song.id.as_deref(), Some("0DiWol3AO6WpXZgp0goxAV"));
        assert_eq!(song.duration_ms, 320_357);
        assert_eq!(song.artists[0].name, "Daft Punk");
        assert_eq!(song.album.as_ref().map(|album| album.images.len()), Some(1));
    }

    /// An album gives its header and its songs, each pointing back at it.
    #[test]
    fn an_album_gives_its_songs() {
        let album = album(&body(ALBUM), 0).unwrap();
        assert_eq!(album.name, "Random Access Memories");
        assert_eq!(album.album_type.as_deref(), Some("album"));
        assert_eq!(album.release_date.as_deref(), Some("2013-05-20"));
        assert_eq!(album.total_tracks, Some(13));
        let songs = album.tracks.as_ref().unwrap();
        assert_eq!(songs.items.len(), 2);
        assert_eq!(songs.next.as_deref(), Some("offset:2"));
        assert_eq!(songs.items[0].name, "Give Life Back to Music");
        assert_eq!(songs.items[0].track_number, Some(1));
        assert_eq!(
            songs.items[0]
                .album
                .as_ref()
                .map(|album| album.uri.as_str()),
            Some(album.uri.as_str())
        );
    }

    #[test]
    fn a_profile_without_a_username_is_not_an_account() {
        let profile = json!({"data": {"me": {"profile": {"name": "Nobody"}}}});
        assert!(user(&profile, &json!({})).is_err());
        assert!(user(&json!({"data": null}), &json!({})).is_err());
    }

    #[test]
    fn spotify_refusals_keep_their_meaning() {
        let answered = |status: u16, body: &str| QueryReply::Answered {
            status,
            body: body.into(),
        };
        assert!(answer(answered(200, PROFILE)).is_ok());
        assert!(matches!(
            answer(answered(401, "")),
            Err(ApiError::NotSignedIn)
        ));
        assert!(matches!(
            answer(QueryReply::SignedOut),
            Err(ApiError::NotSignedIn)
        ));
        assert!(matches!(
            answer(answered(429, "")),
            Err(ApiError::RateLimited)
        ));
        assert!(matches!(
            answer(answered(403, "Client/request not allowed")),
            Err(ApiError::Status { status: 403, .. })
        ));
        assert!(matches!(
            answer(QueryReply::Unavailable),
            Err(ApiError::Network(_))
        ));
        // A query Spotify no longer knows answers 200 with only errors.
        assert!(matches!(
            answer(answered(
                200,
                r#"{"errors":[{"message":"PersistedQueryNotFound"}]}"#
            )),
            Err(ApiError::Decode(message)) if message == "PersistedQueryNotFound"
        ));
    }
}

/// Live, against Spotify, through the real helper and its saved sign-in:
/// `SPOTIFAST_PLAYBACK_HELPER=... cargo test --lib free_reads::live -- --ignored`.
/// It only reads the account; nothing plays.
#[cfg(all(test, free_helper))]
mod live {
    use super::*;

    #[test]
    #[ignore = "needs the helper signed in to Spotify"]
    fn the_signed_in_account_reads_through_the_helper() {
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
        let profile = player.query(&profile_query());
        let account = player.query(&account_query());
        let (profile, account) = runtime.block_on(async { tokio::join!(profile, account) });
        let user = user(&answer(profile).unwrap(), &answer(account).unwrap()).unwrap();
        let read = |query: Value| runtime.block_on(player.query(&query));
        let library = library_playlists(&answer(read(library_query(0, 50))).unwrap(), 0).unwrap();
        let saved = liked_uris(&answer(read(collection_query(&user.id, 10_000))).unwrap());
        let first_fifty: Vec<String> = saved.iter().take(50).map(|(uri, _)| uri.clone()).collect();
        let liked = saved_page(
            &saved,
            &answer(read(tracks_query(&first_fifty))).unwrap(),
            0,
        );
        // The first rows can be podcast lists (Your Episodes); take the
        // first that holds songs.
        let (first, songs) = library
            .items
            .iter()
            .take(6)
            .find_map(|playlist| {
                let songs = playlist_items(
                    &answer(read(playlist_query(&playlist.uri, 0, 100))).ok()?,
                    0,
                )
                .ok()?;
                (!songs.items.is_empty()).then_some((playlist, songs))
            })
            .expect("a playlist with songs among the first six");
        eprintln!("first playlist with songs: {}", first.id.len());
        let album = album(
            &answer(read(album_query(
                "spotify:album:4m2880jivSbbyEGAKfITCa",
                0,
                50,
            )))
            .unwrap(),
            0,
        )
        .unwrap();
        let daft = "spotify:artist:4tZwfgrHOc3mvqYlEYSvVi";
        let artist = artist_overview(&answer(read(artist_query(daft))).unwrap()).unwrap();
        assert!(
            artist.followers.as_ref().is_some_and(|f| f.total > 0),
            "the Free artist page carries a follower count"
        );
        let top = artist_top_tracks(&answer(read(artist_query(daft))).unwrap()).unwrap();
        let releases =
            discography(&answer(read(discography_query(daft, 0, 20))).unwrap(), 0).unwrap();
        let saved_albums =
            saved_albums(&answer(read(saved_albums_query(0, 50))).unwrap(), 0).unwrap();
        let song = single_track(
            &answer(read(track_query("spotify:track:0DiWol3AO6WpXZgp0goxAV"))).unwrap(),
        )
        .unwrap();
        let kinds = [
            SearchKind::Tracks,
            SearchKind::Artists,
            SearchKind::Albums,
            SearchKind::Playlists,
            SearchKind::Podcasts,
        ];
        let found: Vec<_> = kinds
            .iter()
            .map(|kind| {
                (
                    *kind,
                    answer(read(search_query(*kind, "daft punk", 20))).unwrap(),
                )
            })
            .collect();
        let search = search_results(&found);
        let podcasts = search_results(&[(
            SearchKind::Podcasts,
            answer(read(search_query(SearchKind::Podcasts, "lex fridman", 20))).unwrap(),
        )])
        .shows
        .unwrap();
        assert!(
            podcasts
                .items
                .iter()
                .any(|show| !show.name.is_empty() && show.uri.starts_with("spotify:show:")),
            "podcast search found no podcasts"
        );
        eprintln!(
            "podcasts found: {:?}",
            podcasts
                .items
                .iter()
                .take(3)
                .map(|s| &s.name)
                .collect::<Vec<_>>()
        );
        let (made_for_you, top_mixes) =
            home_shelves(&answer(read(home_query("UTC"))).unwrap()).unwrap();
        let contexts = recent_contexts(&answer(read(recently_played_query(&user.id, 50))).unwrap());
        let recent_uris: Vec<String> = contexts
            .iter()
            .take(50)
            .map(|(track, _, _)| track.clone())
            .collect();
        let recent = recently_played(
            &contexts,
            &answer(read(tracks_query(&recent_uris))).unwrap(),
        );
        let liked_first = vec![
            first_fifty[0].clone(),
            "spotify:track:4uLU6hMCjMI75M1A2tKUQC".into(),
        ];
        let saved_flags =
            contains(&answer(read(contains_query(&liked_first))).unwrap(), 2).unwrap();
        let followed =
            followed_artists(&answer(read(followed_artists_query(0, 50))).unwrap(), 0).unwrap();
        // The reads the Free gap PRs added, against the live web player.
        // Play counts (#22): Daft Punk's popular songs carry counts.
        let mut counts = std::collections::HashMap::new();
        play_count_page(&answer(read(artist_query(daft))).unwrap(), &mut counts).unwrap();
        // EP type (#28): the album answer names its type.
        let ep = album_is_ep(
            &answer(read(album_query(
                "spotify:album:4m2880jivSbbyEGAKfITCa",
                0,
                1,
            )))
            .unwrap(),
        );
        // Folders (#26): the account's own rootlist.
        let rootlist = crate::free_playlist_edits::rootlist(
            &answer(read(json!({"rootlist": user.id}))).unwrap(),
        )
        .unwrap();
        // Lyrics (#27): the first song of the album read above, with the
        // album's real cover.
        let lyric_song = album
            .tracks
            .as_ref()
            .and_then(|songs| songs.items.first())
            .map(|song| song.uri.clone())
            .unwrap_or_default();
        let lyric_cover = album.images.first().map(|image| image.url.clone());
        let lyrics =
            lyrics_query(&lyric_song, lyric_cover.as_deref()).map(|query| answer(read(query)));
        // Contributor names (#29): the account's own profile, by its id.
        let profile = answer(read(json!({"profile": user.id})));
        // Audiobooks (#31): a show page names its kind. The Joe Rogan
        // Experience is a podcast; the check is that the kind is named.
        let show_kind = crate::free_podcasts::is_audiobook(
            &answer(read(crate::free_podcasts::show_query(
                "spotify:show:4rOoJ6Egrf8K2IrywzwOMk",
            )))
            .unwrap(),
        );
        player.shutdown();
        assert!(!made_for_you.is_empty(), "Made For shelf");
        assert!(!recent.items.is_empty(), "recently played");
        assert!(saved_flags[0], "a liked song reads as saved");
        eprintln!(
            "home: {} made for you, {} top mixes; {} recently played; saved {:?}; {} followed artists",
            made_for_you.len(),
            top_mixes.len(),
            recent.items.len(),
            saved_flags,
            followed.total.unwrap_or_default(),
        );
        assert_eq!(artist.name, "Daft Punk");
        assert!(!top.is_empty());
        assert!(!releases.items.is_empty());
        assert_eq!(song.name, "One More Time");
        assert!(
            search
                .tracks
                .as_ref()
                .is_some_and(|page| !page.items.is_empty())
        );
        assert!(
            search
                .artists
                .as_ref()
                .is_some_and(|page| page.items[0].name == "Daft Punk")
        );
        assert!(
            search
                .albums
                .as_ref()
                .is_some_and(|page| !page.items.is_empty())
        );
        assert!(
            search
                .playlists
                .as_ref()
                .is_some_and(|page| !page.items.is_empty())
        );
        eprintln!(
            "artist {} ({} top songs, {} releases); {} saved albums; search: {} songs, {} artists, {} albums, {} playlists",
            artist.name,
            top.len(),
            releases.total,
            saved_albums.total,
            search.tracks.as_ref().map_or(0, |page| page.items.len()),
            search.artists.as_ref().map_or(0, |page| page.items.len()),
            search.albums.as_ref().map_or(0, |page| page.items.len()),
            search.playlists.as_ref().map_or(0, |page| page.items.len()),
        );
        assert!(!user.id.is_empty());
        assert!(user.product.is_some());
        assert!(library.total > 0);
        assert_eq!(
            liked.items.len(),
            first_fifty.len(),
            "every liked song has its details"
        );
        assert!(!songs.items.is_empty());
        assert!(album.tracks.is_some_and(|songs| !songs.items.is_empty()));
        eprintln!(
            "web player reads: plan {:?}; {} library rows, {} playlists on page 1; \
             {} liked songs ({} read); first playlist {} songs ({} read); album {}",
            user.product,
            library.total,
            library.items.len(),
            liked.total,
            liked.items.len(),
            songs.total,
            songs.items.len(),
            album.name,
        );

        eprintln!(
            "LIVE free gaps: play counts {} (sample {:?}); followers {:?}; album EP {:?}; \
             rootlist {} rows, {} editable; lyrics {}",
            counts.len(),
            counts.values().next(),
            artist.followers.as_ref().map(|f| f.total),
            ep,
            rootlist.entries.len(),
            rootlist.editable.len(),
            match &lyrics {
                Some(Ok(body)) => format!(
                    "ok lines={} capped={}",
                    crate::lyrics::from_spotify(body).map_or(0, |found| found.lines.len()),
                    crate::lyrics::spotify_capped(body)
                ),
                Some(Err(error)) => format!("error {error:?}"),
                None => "no query".into(),
            },
        );
        assert!(!counts.is_empty(), "the artist page carries play counts");
        assert!(
            artist.followers.is_some(),
            "the artist page carries followers"
        );
        assert!(ep.is_some(), "the album answer names its type");
        assert!(
            !rootlist.entries.is_empty(),
            "the playlist list reads with its rows"
        );
        let lyrics = lyrics
            .expect("a song with a cover asks for lyrics")
            .expect("the web player's lyrics answer");
        assert!(
            crate::lyrics::spotify_capped(&lyrics)
                || crate::lyrics::from_spotify(&lyrics).is_some(),
            "lyrics, or Spotify's cap on them"
        );
        let profile = profile.expect("the profile view answers JSON to the web player");
        let named = crate::session_reads::profile_from_json(&profile);
        eprintln!(
            "LIVE names and shows: profile name {}, picture {}; show kind audiobook={:?}",
            named.name.is_some(),
            named.image_url.is_some(),
            show_kind,
        );
        assert!(named.name.is_some(), "the profile view names the account");
        assert_eq!(show_kind, Some(false), "the show page says Podcast");
    }
}
