//! Recommended songs at the bottom of an editable playlist. Refresh excludes
//! the IDs Spotify supplied, including the tracks beyond the ten on screen.
use crate::api::ApiError;
use crate::api::models::{Album, ArtistRef, Image, Track};
use serde_json::{Value, json};

pub(crate) fn query(id: &str, skip: &[String]) -> Value {
    json!({"playlistExtender":{"playlistURI":format!("spotify:playlist:{id}"),"numResults":20,"trackSkipIDs":skip}})
}

pub(crate) fn parse(body: &Value) -> Result<Vec<Track>, ApiError> {
    let rows = body["recommendedTracks"]
        .as_array()
        .ok_or_else(|| ApiError::Decode("missing recommended tracks".into()))?;
    rows.iter()
        .map(|row| {
            let id = row["id"]
                .as_str()
                .filter(|s| s.len() == 22 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .ok_or_else(|| ApiError::Decode("invalid recommended track ID".into()))?;
            let name = row["name"]
                .as_str()
                .ok_or_else(|| ApiError::Decode("missing recommended track name".into()))?;
            let album = &row["album"];
            Ok(Track {
                id: Some(id.into()),
                uri: format!("spotify:track:{id}"),
                name: name.into(),
                duration_ms: row["duration"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or_default(),
                explicit: row["explicit"].as_bool().unwrap_or_default(),
                artists: row["artists"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| {
                        Some(ArtistRef {
                            id: a["id"].as_str().map(str::to_owned),
                            name: a["name"].as_str()?.into(),
                            uri: a["id"].as_str().map(|id| format!("spotify:artist:{id}")),
                        })
                    })
                    .collect(),
                album: album["id"].as_str().map(|id| Album {
                    id: id.into(),
                    uri: format!("spotify:album:{id}"),
                    name: album["name"].as_str().unwrap_or_default().into(),
                    images: album["imageUrl"]
                        .as_str()
                        .filter(|u| u.starts_with("https://i.scdn.co/image/"))
                        .map(|url| Image {
                            url: url.into(),
                            width: None,
                            height: None,
                        })
                        .into_iter()
                        .collect(),
                    ..Default::default()
                }),
                ..Default::default()
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recommendation_read_and_refresh_use_the_server_ids() {
        let rows = parse(
            &serde_json::from_str(include_str!("testdata/free/recommended-songs.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Song 1");
        assert_eq!(rows[0].artist_names(), "Artist 1");
        assert_eq!(rows[0].duration_ms, 130944);
        let skip = rows.iter().filter_map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            query("p", &skip)["playlistExtender"],
            json!({"playlistURI":"spotify:playlist:p","numResults":20,"trackSkipIDs":["track00000000000000001","track00000000000000002"]})
        );
    }
    #[test]
    fn empty_and_failed_recommendations_are_distinct() {
        assert!(parse(&json!({"recommendedTracks":[]})).unwrap().is_empty());
        assert!(parse(&json!({"recommendedTracks":[{}]})).is_err());
        assert!(parse(&json!({})).is_err());
    }
}
