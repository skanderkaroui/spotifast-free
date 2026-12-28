//! The Free artist overview already carries these sections. Missing rows do
//! not trigger another request, and are not advertised on the page.
use crate::api::models::Playlist;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Overview {
    pub monthly_listeners: Option<u64>,
    pub biography: String,
    pub playlists: Vec<Playlist>,
    pub featuring: Vec<Playlist>,
    pub discovered: Vec<Playlist>,
    pub merch: Vec<(String, String)>,
    pub concerts: Vec<(String, String)>,
}

#[cfg(free_helper)]
pub(crate) fn overview(artist: &serde_json::Value) -> Overview {
    let playlists = |path: &str| {
        artist
            .pointer(path)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|row| row.get("data"))
            .filter(|data| {
                data["uri"]
                    .as_str()
                    .is_some_and(|uri| uri.starts_with("spotify:playlist:"))
            })
            .filter_map(crate::free_reads::playlist_header)
            .collect()
    };
    Overview {
        monthly_listeners: artist
            .pointer("/stats/monthlyListeners")
            .and_then(|v| v.as_u64()),
        biography: artist
            .pointer("/profile/biography/text")
            .and_then(|v| v.as_str())
            .map(crate::util::strip_html)
            .unwrap_or_default(),
        playlists: playlists("/profile/playlistsV2/items"),
        featuring: playlists("/relatedContent/featuringV2/items"),
        discovered: playlists("/relatedContent/discoveredOnV2/items"),
        concerts: artist
            .pointer("/goods/concerts/items")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let event = row.get("data")?;
                let id = event["uri"].as_str()?.strip_prefix("spotify:concert:")?;
                if id.len() != 22 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
                    return None;
                }
                let day = event["startDateIsoString"].as_str()?.split('T').next()?;
                let venue = event
                    .pointer("/location/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let city = event
                    .pointer("/location/city")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let label = [day, venue, city]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                Some((label, id.into()))
            })
            .collect(),
        merch: artist
            .pointer("/goods/merch/items")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let url = row["url"].as_str()?;
                let name = row["nameV2"].as_str()?;
                (url.starts_with("https://shop.spotify.com/") && !name.is_empty())
                    .then(|| (name.into(), url.into()))
            })
            .collect(),
    }
}

#[cfg(all(test, free_helper))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    #[test]
    fn overview_sections_keep_spotifys_distinctions() {
        let body: Value =
            serde_json::from_str(include_str!("testdata/free/artist-sections.json")).unwrap();
        let a = crate::free_reads::artist_overview(&body)
            .unwrap()
            .web_overview
            .unwrap();
        assert_eq!(a.biography, "A short biography.");
        assert_eq!(a.playlists[0].name, "Playlist 1");
        assert_eq!(a.featuring[0].name, "Playlist 2");
        assert_eq!(a.concerts[0].0, "2030-01-02 · Venue 1 · City 1");
        assert_eq!(a.concerts[0].1, "concert000000000000001");
        assert_eq!(a.merch[0].0, "Item 1");
    }
    #[test]
    fn empty_and_unsafe_links_are_not_offered() {
        let a =
            overview(&json!({"goods":{"merch":{"items":[{"nameV2":"No","url":"file:///test"}]}}}));
        assert_eq!(a, Overview::default());
    }
}
