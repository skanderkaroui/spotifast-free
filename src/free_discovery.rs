//! Metadata behind the discovery pages. Never issues a playback or account mutation.
use crate::api::ApiError;
use crate::discovery::{Card, Kind, Section, Sheet, View};
use crate::free_reads::{answer, persisted};
use serde_json::{Value, json};
fn bad() -> ApiError {
    ApiError::Decode("Spotify sent no discovery page".into())
}
fn text<'a>(v: &'a Value, paths: &[&str]) -> Option<&'a str> {
    paths
        .iter()
        .find_map(|p| v.pointer(p)?.as_str().filter(|s| !s.is_empty()))
}
fn card(d: &Value) -> Option<Card> {
    let uri = text(d, &["/uri", "/featureUri"])?;
    let title = text(
        d,
        &[
            "/name",
            "/profile/name",
            "/displayName",
            "/title/transformedLabel",
            "/data/cardRepresentation/title/transformedLabel",
        ],
    )?;
    let kind = text(d, &["/__typename"])?;
    if !uri.starts_with("spotify:") {
        return None;
    }
    let image = text(
        d,
        &[
            "/coverArt/sources/0/url",
            "/visuals/avatarImage/sources/0/url",
            "/avatar/sources/0/url",
            "/images/items/0/sources/0/url",
            "/image/sources/0/url",
            "/image/url",
            "/albumOfTrack/coverArt/sources/0/url",
            "/data/cardRepresentation/artwork/sources/0/url",
            "/artwork/sources/0/url",
            "/iconOverlay/sources/0/url",
            "/visualIdentity/squareCoverImage/sources/0/url",
        ],
    )
    .filter(|url| url.starts_with("https://"))
    .map(str::to_owned);
    Some(Card {
        history: None,
        uri: uri.into(),
        title: title.into(),
        image,
        tile_color: text(
            d,
            &[
                "/data/cardRepresentation/backgroundColor/hex",
                "/backgroundColor/hex",
            ],
        )
        .map(str::to_owned),
        kind: kind.into(),
        item: match kind {
            "Track" => {
                crate::free_reads::track(d, None).map(crate::api::models::PlayableItem::Track)
            }
            "Episode" => {
                crate::free_podcasts::episode_data(d).map(crate::api::models::PlayableItem::Episode)
            }
            _ => None,
        }
        .map(Box::new),
        subtitle: text(
            d,
            &[
                "/publisher/name",
                "/artists/items/0/profile/name",
                "/ownerV2/data/name",
                "/podcastV2/data/name",
                "/authorsV2/0/name",
            ],
        )
        .unwrap_or_default()
        .into(),
    })
}
fn chip(s: &str) -> Option<Kind> {
    use Kind::*;
    Some(match s {
        "TRACKS" => Songs,
        "ARTISTS" => Artists,
        "ALBUMS" => Albums,
        "PLAYLISTS" => Playlists,
        "USERS" => People,
        "GENRES" => Genres,
        "PODCASTS" | "EPISODES" => Spoken,
        "AUDIOBOOKS" => Books,
        "AUTHORS" => Authors,
        _ => return None,
    })
}
fn list<'a>(body: &'a Value, p: &str) -> Result<&'a [Value], ApiError> {
    body.pointer(p)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(bad)
}
fn spec(k: Kind) -> Option<(&'static str, &'static str, &'static str, u32)> {
    use Kind::*;
    Some(match k {
        Songs => (
            "searchTracks",
            "b02683192a98dde7966b5e6655a79eeb62713eab703eda9902c932818dd52751",
            "tracksV2",
            20,
        ),
        Artists => (
            "searchArtists",
            "7bf95d754fdbe32c8b161fbbe54d1ae50974900df4dce4c8f1afcbcad153224d",
            "artists",
            30,
        ),
        Albums => (
            "searchAlbums",
            "202cb3305e31e5a0767ba7925f28bd728cf8f8b0217e6da43909056071cd70e9",
            "albumsV2",
            30,
        ),
        Playlists => (
            "searchPlaylists",
            "d520014e748f9ea44f7707d8df1819867ac1205e8b7f3e28f22fe5fc858921b1",
            "playlists",
            30,
        ),
        People => (
            "searchUsers",
            "8f358dd82e62f61dd4ceaa9f8cd0889e644c9b707f1b724fbfb356a757cb7e5a",
            "users",
            30,
        ),
        Genres => (
            "searchGenres",
            "9e1c0e056c46239dd1956ea915b988913c87c04ce3dadccdb537774490266f46",
            "genres",
            30,
        ),
        Shows => (
            "searchPodcasts",
            "0195d9f61b43606d490bca64c3456e3593528cea6cc05c7e822c7c42beed0f4e",
            "podcasts",
            30,
        ),
        Episodes => (
            "searchFullEpisodes",
            "397a4e93a21d140d088cfd26641133c5146a2f5f08e420654868153e720f5571",
            "episodes",
            30,
        ),
        Books => (
            "searchAudiobooks",
            "746e53ae535715e82f62e7c9d45a40b7eba3f42e458d9b50b839c5b177e079af",
            "audiobooks",
            30,
        ),
        Authors => (
            "searchAuthors",
            "4a9d403a7cbc7e19da5520d619a865472b35382b043bfa458154e73a5c6f46bd",
            "authors",
            30,
        ),
        All | Spoken => return None,
    })
}
const HOME_HASH: &str = "b15801631eddd11480e2ffff75f2e7e68678c3f2fa4e9893829ee6b7dff1ff0b";
fn zone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .into()
}
fn query(view: &View, offset: u32) -> Option<Value> {
    Some(match view {
        View::Genre(uri) => persisted(
            "browsePage",
            "b59fec47e2f28e739e0932e3213132c4feea2d7b0c931872d7d636e83f9d4796",
            json!({"uri":uri,"pagePagination":{"offset":offset,"limit":10},"sectionPagination":{"offset":0,"limit":10},"browseEndUserIntegration":"INTEGRATION_WEB_PLAYER","includeEpisodeContentRatingsV2":true}),
        ),
        View::GenreSection(uri) => persisted(
            "browseSection",
            "aedbffb7d84e1d6cad0f77800c8d5d1e489044dc269e9ffe445a55ee2a9b1247",
            json!({"uri":uri,"pagination":{"offset":offset,"limit":20},"browseEndUserIntegration":"INTEGRATION_WEB_PLAYER","includeEpisodeContentRatingsV2":true}),
        ),
        View::Home(facet) => persisted(
            "home",
            HOME_HASH,
            json!({"timeZone":zone(),"sp_t":"","facet":facet,"sectionItemsLimit":10,"includeHomeChapterVideoCards":false,"homeEndUserIntegration":"INTEGRATION_WEB_PLAYER","includeEpisodeContentRatingsV2":true}),
        ),
        View::HomeSection(uri) => persisted(
            "homeSection",
            HOME_HASH,
            json!({"timeZone":zone(),"sp_t":"","uri":uri,"sectionItemsOffset":offset,"sectionItemsLimit":20,"includeHomeChapterVideoCards":false,"homeEndUserIntegration":"INTEGRATION_WEB_PLAYER","includeEpisodeContentRatingsV2":true}),
        ),
        View::Timeline => persisted(
            "recents",
            "94be830be40f0f3759ef83a4ea6e4dd1bef1f6108f7502c11ee1fa7fb1bb1658",
            json!({"uris":["spotify:list:recents:page"],"limit":100,"offset":offset}),
        ),
        View::Feed(filter) => {
            use crate::discovery::FeedFilter::*;
            let kinds: &[&str] = match filter {
                All => &[],
                Music => &["ALBUM"],
                Episodes => &["EPISODE"],
            };
            persisted(
                "queryWhatsNewFeed",
                "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e",
                json!({"offset":offset,"limit":50,"onlyUnPlayedItems":false,"includedContentTypes":kinds,"includeEpisodeContentRatingsV2":true}),
            )
        }
        View::Browse => persisted(
            "browseAll",
            "dbd8b55e09a58afc52eab438bc228ba28fd72ac2f2148c6c26354980e4579001",
            json!({"pagePagination":{"offset":offset,"limit":10},"sectionPagination":{"offset":0,"limit":99},"browseEndUserIntegration":"INTEGRATION_WEB_PLAYER"}),
        ),
        View::RecentSearches => persisted(
            "recentSearches",
            "167ce429fb79589360d2f75a6f63eb71a08a68c8cf833f70ec291742e01cb4cc",
            json!({"limit":50,"includeAuthors":true,"includeEpisodeContentRatingsV2":true}),
        ),
        View::Search(term, Kind::All) => persisted(
            "searchTopResultsList",
            "9b9c72708a3011ad2d446250be050e7bb195e92feb7dd31a33852b4ecfdeebbd",
            json!({"query":term,"offset":offset,"limit":50,"numberOfTopResults":50,"includeArtistHasConcertsField":false,"includeAudiobooks":true,"includeAuthors":true,"includePreReleases":true,"includeAlbumPreReleases":false,"includeEpisodeContentRatingsV2":true,"isPrefix":null,"sectionFilters":["GENERIC","VIDEO_CONTENT"]}),
        ),
        View::Search(term, kind) => {
            let (op, hash, _, limit) = spec(*kind)?;
            let vars = if *kind == Kind::Episodes {
                json!({"searchTerm":term,"offset":offset,"limit":limit,"includeEpisodeContentRatingsV2":true})
            } else {
                json!({"searchTerm":term,"offset":offset,"limit":limit,"numberOfTopResults":20,"includeAudiobooks":true,"includeAuthors":true,"includePreReleases":*kind==Kind::Books,"includeAlbumPreReleases":false,"includeEpisodeContentRatingsV2":true})
            };
            persisted(op, hash, vars)
        }
    })
}
fn next_page(block: &Value, offset: u32) -> Option<u32> {
    u32::try_from(block.pointer("/pagingInfo/nextOffset")?.as_u64()?)
        .ok()
        .filter(|n| *n > offset)
}
fn genre_section(s: &Value, allow_more: bool) -> Result<Section, ApiError> {
    let rows = list(s, "/sectionItems/items")?;
    let cards = rows
        .iter()
        .filter_map(|r| {
            let d = &r["content"]["data"];
            if d["__typename"] == "BrowseSectionContainer" {
                let mut data = d.clone();
                data["uri"] = r["uri"].clone();
                card(&data)
            } else {
                card(d)
            }
        })
        .collect();
    Ok(Section {
        title: text(s, &["/data/title/transformedLabel"])
            .unwrap_or_default()
            .into(),
        cards,
        more: allow_more
            .then(|| s["uri"].as_str())
            .flatten()
            .filter(|u| {
                u.starts_with("spotify:section:")
                    && s["sectionItems"]["totalCount"].as_u64().unwrap_or(0) > rows.len() as u64
            })
            .map(|u| View::GenreSection(u.into())),
    })
}
fn parse(view: &View, b: &Value, offset: u32) -> Result<Sheet, ApiError> {
    let mut sheet = Sheet::default();
    let mut section = Section::default();
    match view {
        View::Home(_) => {
            let home = &b["data"]["home"];
            sheet.title = text(home, &["/greeting/transformedLabel"])
                .unwrap_or_default()
                .into();
            for c in home["homeChips"].as_array().into_iter().flatten() {
                if let (Some(id), Some(label)) =
                    (c["id"].as_str(), text(c, &["/label/transformedLabel"]))
                {
                    sheet.facets.push((id.into(), label.into()));
                    if matches!(view,View::Home(active) if active==id) {
                        for sub in c["subChips"].as_array().into_iter().flatten() {
                            if let (Some(id), Some(label)) =
                                (sub["id"].as_str(), text(sub, &["/label/transformedLabel"]))
                            {
                                sheet.facets.push((id.into(), label.into()))
                            }
                        }
                    }
                }
            }
            for s in list(home, "/sectionContainer/sections/items")? {
                if !s["sectionItems"]["items"].is_array() {
                    continue;
                }
                let mut section = genre_section(s, false)?;
                if next_page(&s["sectionItems"], 0).is_some()
                    && let Some(uri) = s["uri"].as_str()
                {
                    section.more = Some(View::HomeSection(uri.into()));
                }
                sheet.sections.push(section);
            }
        }
        View::HomeSection(_) => {
            let s = list(b, "/data/homeSections/sections")?
                .first()
                .ok_or_else(bad)?;
            section = genre_section(s, false)?;
            sheet.next = next_page(&s["sectionItems"], offset);
        }
        View::Timeline => {
            let block = b.pointer("/data/lists/0/items").ok_or_else(bad)?;
            for r in list(block, "/items")? {
                let entity = &r["entity"]["data"];
                let Some(uri) = entity["uri"].as_str() else {
                    continue;
                };
                let attrs = r["formatListAttributes"].as_array().into_iter().flatten();
                let history = attrs
                    .clone()
                    .find_map(|a| {
                        a["key"]
                            .as_str()?
                            .strip_prefix("group_id_")
                            .filter(|g| !g.is_empty() && *g != "0")
                            .map(|g| crate::discovery::HistoryGroup::Child(g.into()))
                    })
                    .or_else(|| {
                        attrs
                            .clone()
                            .find(|a| a["key"] == "children_group_id")
                            .and_then(|a| a["value"].as_str())
                            .map(|g| crate::discovery::HistoryGroup::Parent(g.into()))
                    });
                let title = text(entity, &["/identityTrait/name"]).unwrap_or_default();
                if title.is_empty() && history.is_none() {
                    continue;
                }
                let date = &r["addedAt"];
                let day = match (
                    date["year"].as_i64(),
                    date["month"].as_i64(),
                    date["day"].as_i64(),
                ) {
                    (Some(y), Some(m), Some(d))
                        if (1..=12).contains(&m) && (1..=31).contains(&d) =>
                    {
                        format!("{y:04}-{m:02}-{d:02}")
                    }
                    _ => String::new(),
                };
                if sheet.sections.last().is_none_or(|s| s.title != day) {
                    sheet.sections.push(Section {
                        title: day,
                        ..Default::default()
                    });
                }
                let kind = uri.split(':').nth(1).unwrap_or_default();
                let c = Card {
                    history,
                    uri: uri.into(),
                    title: title.into(),
                    kind: match kind {
                        "album" => "Album",
                        "artist" => "Artist",
                        "playlist" => "Playlist",
                        "track" => "Track",
                        "episode" => "Episode",
                        "show" => "Podcast",
                        _ => "Entity",
                    }
                    .into(),
                    subtitle: text(entity, &["/identityTrait/contributors/items/0/name"])
                        .unwrap_or_default()
                        .into(),
                    image: text(
                        entity,
                        &["/visualIdentityTrait/squareCoverImage/image/data/sources/0/url"],
                    )
                    .filter(|u| u.starts_with("https://"))
                    .map(str::to_owned),
                    tile_color: None,
                    item: None,
                };
                if let Some(s) = sheet.sections.last_mut() {
                    s.cards.push(c)
                }
            }
            sheet.next = next_page(block, offset);
        }
        View::Feed(_) => {
            let feed = &b["data"]["whatsNewFeedItems"];
            for row in list(feed, "/items")? {
                let d = &row["content"]["data"];
                if matches!(d["__typename"].as_str(), Some("Episode" | "Album"))
                    && let Some(c) = card(d)
                {
                    section.cards.push(c)
                }
            }
            sheet.next = next_page(feed, offset);
        }
        View::Search(_, Kind::All) => {
            sheet.chips.push(Kind::All);
            for c in list(b, "/data/searchV2/chipOrder/items")? {
                if let Some(k) = c["typeName"].as_str().and_then(chip)
                    && !sheet.chips.contains(&k)
                {
                    sheet.chips.push(k)
                }
            }
            for row in list(b, "/data/searchV2/topResultsV2/itemsV2")? {
                let d = &row["item"]["data"];
                if let Some(c) = card(d) {
                    section.cards.push(c)
                } else if let Some(items) = d["items"].as_array() {
                    if !section.cards.is_empty() {
                        sheet.sections.push(std::mem::take(&mut section));
                    }
                    sheet.sections.push(Section {
                        title: text(d, &["/title", "/title/transformedLabel"])
                            .unwrap_or_default()
                            .into(),
                        cards: items.iter().filter_map(|i| card(&i["data"])).collect(),
                        more: None,
                    });
                }
            }
        }
        View::Search(_, kind) => {
            let (_, _, bucket, _) = spec(*kind).ok_or_else(bad)?;
            let bucket = &b["data"]["searchV2"][bucket];
            let rows = list(bucket, "/items")?;
            section.cards = rows
                .iter()
                .filter_map(|r| card(r.pointer("/item/data").unwrap_or(&r["data"])))
                .collect();
            let consumed = offset.saturating_add(rows.len() as u32);
            sheet.next = (!rows.is_empty()
                && u64::from(consumed) < bucket["totalCount"].as_u64().unwrap_or(0))
            .then_some(consumed);
        }
        View::RecentSearches => {
            section.cards = list(b, "/data/recentSearches/recentSearchesItems/items")?
                .iter()
                .filter_map(|r| card(&r["data"]))
                .collect();
        }
        View::Browse | View::Genre(_) => {
            let is_genre = matches!(view, View::Genre(_));
            let container = &b["data"][if is_genre { "browse" } else { "browseStart" }];
            sheet.title = text(container, &["/header/title/transformedLabel"])
                .unwrap_or_default()
                .into();
            let sections = list(container, "/sections/items")?;
            for s in sections {
                sheet.sections.push(genre_section(s, is_genre)?)
            }
            sheet.next = next_page(&container["sections"], offset);
        }
        View::GenreSection(_) => {
            let s = &b["data"]["browseSection"];
            section = genre_section(s, false)?;
            sheet.next = next_page(&s["sectionItems"], offset);
        }
    }
    if !section.cards.is_empty() {
        sheet.sections.push(section)
    }
    Ok(sheet)
}
async fn one(
    reader: &crate::web_player::Reader,
    view: &View,
    offset: u32,
) -> Result<Sheet, ApiError> {
    let q = query(view, offset).ok_or_else(bad)?;
    parse(view, &answer(reader.query(&q).await)?, offset)
}
pub async fn read(
    reader: &crate::web_player::Reader,
    view: &View,
    offset: u32,
) -> Result<Sheet, ApiError> {
    if let View::Search(term, Kind::Spoken) = view {
        let shows = View::Search(term.clone(), Kind::Shows);
        let eps = View::Search(term.clone(), Kind::Episodes);
        let (a, b) = tokio::join!(one(reader, &shows, 0), one(reader, &eps, 0));
        let mut sheet = Sheet::default();
        for (result, more) in [(a, shows), (b, eps)] {
            let mut data = result?;
            for section in &mut data.sections {
                section.more = Some(more.clone());
                section.cards.truncate(8)
            }
            sheet.sections.extend(data.sections)
        }
        Ok(sheet)
    } else {
        one(reader, view, offset).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &str = include_str!("testdata/free/discovery-search.json");
    #[test]
    fn browse_all_uses_page_uris_and_the_concerts_shortcut() {
        let f: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-browse.json")).unwrap();
        let s = parse(&View::Browse, &f, 0).unwrap();
        let cards = &s.sections[0].cards;
        assert_eq!(cards.len(), 4);
        assert!(cards[..3].iter().all(|c| c.uri.starts_with("spotify:page:")
            && c.image.is_some()
            && c.tile_color.is_some()));
        assert_eq!(cards[3].uri, "spotify:concerts");
        assert_eq!(
            query(&View::Browse, 0).unwrap()["variables"]["sectionPagination"]["limit"],
            99
        );
        assert!(
            parse(
                &View::Browse,
                &json!({"data":{"browseStart":{"sections":{"items":[]}}}}),
                0
            )
            .unwrap()
            .sections
            .is_empty()
        );
        assert!(parse(&View::Browse, &json!({"errors":[{}]}), 0).is_err());
    }
    #[test]
    fn every_search_tab_matches_the_browsed_request_and_answer() {
        let fixture: Value = serde_json::from_str(DATA).unwrap();
        let expected: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-requests.json")).unwrap();
        for kind in [
            Kind::All,
            Kind::Songs,
            Kind::Artists,
            Kind::Albums,
            Kind::Playlists,
            Kind::People,
            Kind::Genres,
            Kind::Shows,
            Kind::Episodes,
            Kind::Books,
            Kind::Authors,
        ] {
            let view = View::Search("example".into(), kind);
            let q = query(&view, 0).unwrap();
            let op = q["operationName"].as_str().unwrap();
            assert_eq!(q, expected[op], "{op}");
            let sheet = parse(&view, &fixture[op], 0).unwrap();
            assert!(sheet.sections.iter().any(|s| !s.cards.is_empty()), "{op}");
            if kind == Kind::All {
                assert_eq!(
                    &sheet.chips[..3],
                    &[Kind::All, Kind::Playlists, Kind::Genres]
                );
                assert_eq!(
                    sheet.chips.iter().filter(|k| **k == Kind::Spoken).count(),
                    1
                );
            }
        }
        assert!(
            !parse(&View::RecentSearches, &fixture["recentSearches"], 0)
                .unwrap()
                .sections
                .is_empty()
        );
    }
    #[test]
    fn paging_consumes_withheld_results_and_stops_at_end() {
        let view = View::Search("example".into(), Kind::People);
        let b = json!({"data":{"searchV2":{"users":{"items":[null,{"data":{"__typename":"User","displayName":"Example","uri":"spotify:user:example"}}],"totalCount":32}}}});
        assert_eq!(query(&view, 30).unwrap()["variables"]["offset"], 30);
        let sheet = parse(&view, &b, 30).unwrap();
        assert!(sheet.next.is_none());
        assert_eq!(sheet.sections[0].cards.len(), 1);
        assert_eq!(parse(&view, &b, 0).unwrap().next, Some(2));
        let empty = json!({"data":{"searchV2":{"users":{"items":[],"totalCount":32}}}});
        assert!(parse(&view, &empty, 10).unwrap().next.is_none());
        assert!(parse(&view, &json!({"errors":[{}]}), 0).is_err());
    }
    #[test]
    fn stale_read_never_replaces_a_new_tab() {
        let a = View::Search("one".into(), Kind::All);
        let b = View::Search("two".into(), Kind::Genres);
        let mut state = crate::discovery::State::default();
        let first = state.begin(&a, 0).unwrap();
        let next = state.begin(&b, 0).unwrap();
        state.finish(&a, first, 0, Ok(Sheet::default()));
        assert!(state.sheet.is_none());
        state.finish(&b, next, 0, Err(ApiError::RateLimited));
        assert!(state.error.is_some());
        assert!(state.begin(&b, 0).is_some());
    }
}
#[cfg(feature = "demo")]
pub fn demo_page(app: &mut crate::app::App, surface: &str) {
    use crate::model::Page;
    let (view, fixture, part) = match surface {
        "free-discovery-home" => (
            View::Home(String::new()),
            include_str!("testdata/free/discovery-home.json"),
            Some("all"),
        ),
        "free-discovery-genre" => (
            View::Genre("spotify:page:example".into()),
            include_str!("testdata/free/discovery-genre.json"),
            Some("genre"),
        ),
        "free-discovery-recents" => (
            View::Timeline,
            include_str!("testdata/free/discovery-timeline.json"),
            None,
        ),
        "free-discovery-feed" => (
            View::Feed(crate::discovery::FeedFilter::All),
            include_str!("testdata/free/discovery-feed.json"),
            None,
        ),
        "free-discovery-browse" => (
            View::Browse,
            include_str!("testdata/free/discovery-browse.json"),
            None,
        ),
        _ => (
            View::Search("Example".into(), Kind::All),
            include_str!("testdata/free/discovery-search.json"),
            Some("searchTopResultsList"),
        ),
    };
    let body: Value = serde_json::from_str(fixture).expect("scrubbed discovery fixture");
    let mut page =
        parse(&view, part.map_or(&body, |key| &body[key]), 0).expect("demo discovery page");
    page.next = None;
    let dest = match &view {
        View::Search(term, _) => {
            app.search.query = term.clone();
            app.search.committed = term.clone();
            Page::Search
        }
        View::Browse => {
            app.search.committed.clear();
            app.search.query.clear();
            Page::Search
        }
        View::Home(_) => {
            page.title = "Good morning".into();
            page.facets = ["Music", "Podcasts", "Audiobooks"]
                .iter()
                .map(|s| (s.to_string(), s.to_string()))
                .collect();
            Page::Home
        }
        View::Feed(_) => Page::NewReleases,
        _ => Page::Discover(view.clone()),
    };
    for (n, section) in page.sections.iter_mut().enumerate() {
        if section.title == "Example" {
            section.title = format!("Sample shelf {}", n + 1);
        }
    }
    for (i, c) in page
        .sections
        .iter_mut()
        .flat_map(|s| s.cards.iter_mut())
        .enumerate()
    {
        if matches!(view, View::Browse) {
            c.title = ["Music", "Podcasts", "Audiobooks", "Live Events"][i % 4].into();
            c.tile_color = Some(["#146447", "#8b4167", "#66519b", "#3d6690"][i % 4].into());
        } else {
            c.title = format!("{} {}", c.kind, i + 1);
        }
        if c.uri != "spotify:concerts" {
            c.uri.push_str(&i.to_string());
        }
        c.image = None;
    }
    app.local_device_id = Some(crate::web_player::DEVICE_ID.into());
    app.open(dest);
    if let Some(serial) = app.discovery.begin(&view, 0) {
        app.discovery.finish(&view, serial, 0, Ok(page))
    }
}
#[cfg(test)]
mod genre_tests {
    use super::*;
    #[test]
    fn genre_and_show_all_follow_the_recorded_cursors() {
        let f: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-genre.json")).unwrap();
        let v = View::Genre("spotify:page:example".into());
        let g = parse(&v, &f["genre"], 0).unwrap();
        assert!(!g.title.is_empty());
        assert!(g.sections.iter().any(|s| !s.cards.is_empty()));
        assert_eq!(g.next, Some(10));
        let v = g.sections.iter().find_map(|s| s.more.clone()).unwrap();
        let s = parse(&v, &f["section"], 0).unwrap();
        assert_eq!(s.next, Some(20));
        assert_eq!(
            query(&v, 20).unwrap()["variables"]["pagination"],
            json!({"offset":20,"limit":20})
        );
        assert!(
            parse(
                &v,
                &json!({"data":{"browseSection":{"sectionItems":{"items":[]}}}}),
                0
            )
            .unwrap()
            .sections
            .is_empty()
        );
        assert!(parse(&v, &json!({"data":null}), 0).is_err());
    }
}
#[cfg(test)]
mod home_tests {
    use super::*;
    #[test]
    fn home_uses_server_chips_and_every_available_section() {
        let f: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-home.json")).unwrap();
        let v = View::Home(String::new());
        let h = parse(&v, &f["all"], 0).unwrap();
        assert_eq!(h.facets.len(), 3);
        assert_eq!(h.sections.len(), 3);
        let full = h.sections.iter().find_map(|s| s.more.clone()).unwrap();
        let s = parse(&full, &f["section"], 0).unwrap();
        assert!(!s.sections[0].cards.is_empty());
        let q = query(&full, 20).unwrap();
        assert_eq!(q["operationName"], "homeSection");
        assert_eq!(q["variables"]["sectionItemsOffset"], 20);
        assert_eq!(q["variables"]["sp_t"], "");
        assert!(parse(&v, &json!({"data":null}), 0).is_err());
    }
}
#[cfg(test)]
mod timeline_tests {
    use super::*;
    #[test]
    fn timeline_uses_spotifys_dates_and_keeps_repeat_listens() {
        let b: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-timeline.json")).unwrap();
        let v = View::Timeline;
        let first = parse(&v, &b, 0).unwrap();
        assert_eq!(first.sections.len(), 2);
        assert_eq!(first.next, Some(100));
        assert_eq!(
            crate::discovery::history_groups(&first.sections[0].cards),
            vec![(0, vec![1])]
        );
        assert_eq!(
            crate::discovery::history_groups(&first.sections[0].cards[1..]),
            vec![(0, vec![])]
        );
        let mut state = crate::discovery::State::default();
        let serial = state.begin(&v, 0).unwrap();
        state.finish(&v, serial, 0, Ok(first.clone()));
        let serial = state.begin(&v, 100).unwrap();
        state.finish(&v, serial, 100, Ok(first));
        assert_eq!(state.sheet.unwrap().sections[0].cards.len(), 4);
        assert_eq!(
            query(&v, 200).unwrap()["variables"],
            json!({"uris":["spotify:list:recents:page"],"offset":200,"limit":100})
        );
        assert!(parse(&v, &json!({"data":null}), 0).is_err());
        assert!(
            parse(&v, &json!({"data":{"lists":[{"items":{"items":[]}}]}}), 0)
                .unwrap()
                .sections
                .is_empty()
        );
    }
}
#[cfg(test)]
mod feed_tests {
    use super::*;
    use crate::discovery::FeedFilter;
    #[test]
    fn feed_filters_match_the_browsed_reads_and_empty_is_not_failure() {
        for (f, types) in [
            (FeedFilter::All, json!([])),
            (FeedFilter::Music, json!(["ALBUM"])),
            (FeedFilter::Episodes, json!(["EPISODE"])),
        ] {
            let v = View::Feed(f);
            assert_eq!(
                query(&v, 50).unwrap()["variables"],
                json!({"offset":50,"limit":50,"onlyUnPlayedItems":false,"includedContentTypes":types,"includeEpisodeContentRatingsV2":true})
            );
            let b =
                serde_json::from_str(include_str!("testdata/free/discovery-feed.json")).unwrap();
            assert!(parse(&v, &b, 0).unwrap().sections.is_empty());
            assert!(parse(&v, &json!({"errors":[{}]}), 0).is_err());
        }
    }
    #[test]
    fn album_and_episode_union_example_preserves_server_order() {
        let search: Value =
            serde_json::from_str(include_str!("testdata/free/discovery-search.json")).unwrap();
        let e = &search["searchFullEpisodes"]["data"]["searchV2"]["episodes"]["items"][0];
        let a = &search["searchAlbums"]["data"]["searchV2"]["albumsV2"]["items"][0];
        let b = json!({"data":{"whatsNewFeedItems":{"pagingInfo":{"nextOffset":50},"items":[{"content":e},{"content":a}]}}});
        let s = parse(&View::Feed(FeedFilter::All), &b, 0).unwrap();
        assert_eq!(s.next, Some(50));
        assert_eq!(
            s.sections[0]
                .cards
                .iter()
                .map(|c| c.kind.as_str())
                .collect::<Vec<_>>(),
            ["Episode", "Album"]
        );
    }
}
