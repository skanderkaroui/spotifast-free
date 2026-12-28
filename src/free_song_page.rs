//! Song info, recommended songs and releases. The web player's “more like
//! this” route returns albums, not the five tracks on the song itself.
use crate::api::ApiError;
use crate::api::models::{PlayableItem, Track, join_names, pick_image};
use crate::backend::ApiResult;
use crate::free_details::{Row, Sheet, View};
use crate::free_reads::{self as free, persisted};
use crate::model::Page;
use crate::web_player::Reader;
use serde_json::{Value, json};

pub fn song_query(uri: &str) -> Value {
    persisted(
        "getTrack",
        "e7b1bf4e95cb3d733d48b442f93006e9712fd504e8b88d7a82e6e3bac9306a6b",
        json!({"uri":uri,"includeVideoAssociationItems":true,"includeMusicVideoPreviews":false}),
    )
}
pub fn similar_query(uri: &str) -> Value {
    persisted(
        "internalLinkRecommenderTrack",
        "642923b2e705fceb9984697c1620fecd42615fd8b116b8a9faf2786b389d3e4a",
        json!({"uri":uri,"limit":5}),
    )
}
pub fn releases_query(uri: &str) -> Value {
    persisted(
        "similarAlbumsBasedOnThisTrack",
        "1d1f93a737498adca2c892c73af87fc0b052afe4e1a33c989540c32413dfae17",
        json!({"uri":uri,"limit":50,"albumsOnly":true}),
    )
}

pub fn album_row(data: &Value) -> Option<Row> {
    let album = free::album_header(data)?;
    Some(Row::Link {
        title: album.name,
        subtitle: join_names(album.artists.iter().map(|a| a.name.as_str())),
        image: pick_image(&album.images, 92).map(String::from),
        page: Page::Album(album.id),
    })
}
fn song_row(track: Track) -> Row {
    Row::Link {
        image: track.image(92).map(String::from),
        subtitle: track.artist_names(),
        title: track.name,
        page: Page::Details(View::Song(track.uri)),
    }
}

pub fn song(body: &Value) -> ApiResult<Sheet> {
    let track = free::single_track(body)?;
    let mut sheet = Sheet {
        title: track.name.clone(),
        description: crate::util::format_duration_ms(track.duration_ms),
        ..Sheet::default()
    };
    for artist in &track.artists {
        if let Some(id) = &artist.id {
            sheet.rows.push(Row::Link {
                title: artist.name.clone(),
                subtitle: String::new(),
                image: None,
                page: Page::Artist(id.clone()),
            });
        }
    }
    let album = &body["data"]["trackUnion"]["albumOfTrack"];
    let mut actions = Vec::new();
    if let Some(link) = album_row(album)
        && let Some(uri) = album["uri"].as_str()
    {
        sheet.rows.push(link);
        actions.push(View::Versions {
            album: uri.into(),
            track: track.uri.clone(),
        });
    }
    actions.push(View::SimilarSongs(track.uri.clone()));
    actions.push(View::Releases(track.uri.clone()));
    sheet.rows.push(Row::SongActions(actions));
    sheet
        .rows
        .push(Row::SongPlaylists(Box::new(PlayableItem::Track(track))));
    Ok(sheet)
}

pub fn recommendations(body: &Value, albums: bool) -> ApiResult<Sheet> {
    let key = if albums {
        "seoRecommendedTrackAlbum"
    } else {
        "seoRecommendedTrack"
    };
    let items = body["data"][key]["items"]
        .as_array()
        .ok_or_else(|| ApiError::Decode("Missing song recommendations".into()))?;
    let rows = items
        .iter()
        .filter_map(|item| {
            let data = &item["data"];
            if albums {
                album_row(data)
            } else {
                free::track(data, None).map(song_row)
            }
        })
        .collect();
    Ok(Sheet {
        rows,
        ..Sheet::default()
    })
}

// Spotify links alternative editions at album level. Only link directly to
// the song when its place, name and lead artist also agree on that edition.
fn counterpart(original: &Track, edition: &Value) -> Option<Row> {
    let artist = original.artists.first()?.uri.as_ref()?;
    let mut album = free::album(edition, 0).ok()?;
    let songs = album.tracks.take()?.items;
    let song = songs.into_iter().find(|other| {
        original.uri != other.uri
            && original.name == other.name
            && original.track_number.is_some()
            && original.track_number == other.track_number
            && original.disc_number == other.disc_number
            && other.artists.first().and_then(|a| a.uri.as_ref()) == Some(artist)
    })?;
    Some(Row::Link {
        title: song.name,
        subtitle: album.name,
        image: pick_image(&album.images, 92).map(String::from),
        page: Page::Details(View::Song(song.uri)),
    })
}

pub async fn versions(reader: &Reader, album: &str, uri: &str) -> ApiResult<Sheet> {
    let read = |id: &str| reader.query(&free::album_query(id, 0, 50));
    let body = free::answer(read(album).await)?;
    let source = free::album(&body, 0)?;
    let original = source
        .tracks
        .into_iter()
        .flat_map(|p| p.items)
        .find(|t| t.uri == uri);
    let mut sheet = Sheet::default();
    for edition in body
        .pointer("/data/albumUnion/releases/items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(link) = album_row(edition) else {
            continue;
        };
        let Some(id) = edition["uri"].as_str().filter(|id| *id != album) else {
            continue;
        };
        let matched = if let Some(song) = &original {
            counterpart(song, &free::answer(read(id).await)?)
        } else {
            None
        };
        sheet.rows.push(matched.unwrap_or(link));
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_actions_keep_the_track_and_only_offer_versions_with_an_album() {
        let mut data: Value =
            serde_json::from_str(include_str!("testdata/free/song-detail.json")).unwrap();
        let song_data = &data["data"]["trackUnion"];
        let track = song_data["uri"].as_str().unwrap().to_owned();
        let album = song_data["albumOfTrack"]["uri"]
            .as_str()
            .unwrap()
            .to_owned();
        let actions = |data: &Value| {
            let sheet = song(data).unwrap();
            let [.., Row::SongActions(views), Row::SongPlaylists(_)] = sheet.rows.as_slice() else {
                panic!("expected song actions immediately before playlists");
            };
            views.clone()
        };
        let expected = [
            View::Versions {
                album,
                track: track.clone(),
            },
            View::SimilarSongs(track.clone()),
            View::Releases(track),
        ];
        assert_eq!(actions(&data), expected);
        data["data"]["trackUnion"]["albumOfTrack"] = Value::Null;
        assert_eq!(actions(&data), &expected[1..]);
    }

    #[test]
    fn track_links_and_recommendations_remain_distinct() {
        let data: Value =
            serde_json::from_str(include_str!("testdata/free/song-detail.json")).unwrap();
        let page = song(&data).unwrap();
        assert_eq!(page.title, "Song 1");
        assert!(
            matches!(page.rows.last(), Some(Row::SongPlaylists(item)) if item.uri() == data["data"]["trackUnion"]["uri"])
        );
        assert!(matches!(
            page.rows[0],
            Row::Link {
                page: Page::Artist(_),
                ..
            }
        ));
        assert!(matches!(
            page.rows[1],
            Row::Link {
                page: Page::Album(_),
                ..
            }
        ));
        assert!(matches!(
            recommendations(&data, false).unwrap().rows[0],
            Row::Link {
                page: Page::Details(View::Song(_)),
                ..
            }
        ));
        assert!(matches!(
            recommendations(&data, true).unwrap().rows[0],
            Row::Link {
                page: Page::Album(_),
                ..
            }
        ));
        assert_eq!(
            song_query("t")["variables"],
            json!({"uri":"t","includeVideoAssociationItems":true,"includeMusicVideoPreviews":false})
        );
        assert_eq!(
            similar_query("t")["variables"],
            json!({"uri":"t","limit":5})
        );
        assert_eq!(
            releases_query("t")["variables"],
            json!({"uri":"t","limit":50,"albumsOnly":true})
        );
        assert!(
            recommendations(&json!({"data":{"seoRecommendedTrack":{"items":[]}}}), false)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(song(&json!({})).is_err());
        let mut original = free::album(&data["original"], 0)
            .unwrap()
            .tracks
            .unwrap()
            .items
            .remove(0);
        assert!(matches!(
            counterpart(&original, &data["alternative"]),
            Some(Row::Link {
                page: Page::Details(View::Song(_)),
                ..
            })
        ));
        original.name.push_str(" (live)");
        assert!(counterpart(&original, &data["alternative"]).is_none());
    }
}
