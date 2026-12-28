//! Inline search on an editable Free playlist. Browsing an artist or album
//! never appends anything. Only the ordinary Add to playlist action writes.
use crate::api::models::PlayableItem;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum Query {
    Search(String),
    Artist(String, u32),
    Album(String, u32),
}

#[derive(Debug, Default)]
pub struct Results {
    pub items: Vec<PlayableItem>,
    pub links: Vec<(String, Query)>,
    pub more: Option<Query>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Edit(String),
    Load(Query),
    Back,
}

#[derive(Default)]
pub struct State {
    pub text: String,
    pub due: Option<Instant>,
    pub stack: Vec<Results>,
    pub pending: Option<(u64, Query)>,
    pub failed: Option<Query>,
}

impl State {
    pub fn start(&mut self, action: Action, generation: u64) -> Option<Query> {
        self.failed = None;
        self.pending = None;
        self.due = None;
        match action {
            Action::Edit(text) => {
                self.stack.clear();
                if !text.trim().is_empty() {
                    self.due = Some(Instant::now() + std::time::Duration::from_millis(300));
                }
                self.text = text;
            }
            Action::Load(query) => {
                self.pending = Some((generation, query.clone()));
                return Some(query);
            }
            Action::Back => {
                self.stack.pop();
            }
        }
        None
    }

    pub fn receive(&mut self, generation: u64, results: Option<Results>) {
        let Some((_, query)) = self.pending.take_if(|(g, _)| *g == generation) else {
            return;
        };
        let Some(mut results) = results else {
            self.failed = Some(query);
            return;
        };
        if matches!(query, Query::Artist(_, 1..) | Query::Album(_, 1..))
            && let Some(last) = self.stack.last_mut()
        {
            if matches!(query, Query::Album(..)) {
                last.items.append(&mut results.items);
            }
            last.links.append(&mut results.links);
            last.more = results.more;
        } else {
            self.stack.push(results);
        }
    }
}

#[cfg(free_helper)]
pub mod web {
    use super::*;
    use crate::{api::ApiError, free_reads as free};
    use serde_json::{Value, json};

    pub fn query(q: &Query) -> Value {
        let (op, hash, uri, offset) = match q {
            Query::Search(term) => {
                return free::persisted(
                    "queryInlineCurationSearchV2",
                    "926ab567cfd279f9b31164ea704701e2cc4228842268bbb96d73851bf57e5b35",
                    json!({"term":term,"offset":0,"limit":10,"numberOfTopResults":10,"includeEpisodeContentRatingsV2":true}),
                );
            }
            Query::Artist(uri, offset) => (
                "queryInlineCurationSearchArtist",
                "be42f25d92bdadac4082e6581d35b771c3b5e8bbdd1b76c279d0924a5975f12e",
                uri,
                offset,
            ),
            Query::Album(uri, offset) => (
                "queryInlineCurationSearchAlbum",
                "122fd4817f7e9cd7b944c3103d9c81a950668423ba9d2008413b5291f9d7e547",
                uri,
                offset,
            ),
        };
        free::persisted(op, hash, json!({"uris":[uri],"offset":offset,"limit":100}))
    }

    fn invalid() -> ApiError {
        ApiError::Decode("Missing inline playlist search results".into())
    }
    fn rows(value: &Value) -> Result<&[Value], ApiError> {
        value["items"]
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(invalid)
    }
    fn album(data: &Value) -> Option<(String, Query)> {
        let album = free::album_header(data)?;
        Some((album.name, Query::Album(album.uri, 0)))
    }

    pub fn parse(q: &Query, body: &Value) -> Result<Results, ApiError> {
        let data = &body["data"];
        let mut result = Results::default();
        let (page, offset, tracks) = match q {
            Query::Search(_) => {
                let search = &data["searchV2"];
                result
                    .items
                    .extend(rows(&search["tracksV2"])?.iter().filter_map(|r| {
                        free::track(&r["item"]["data"], None).map(PlayableItem::Track)
                    }));
                result
                    .items
                    .extend(rows(&search["episodes"])?.iter().filter_map(|r| {
                        crate::free_podcasts::episode_data(&r["data"]).map(PlayableItem::Episode)
                    }));
                result
                    .links
                    .extend(rows(&search["artists"])?.iter().filter_map(|r| {
                        let a = free::artist(&r["data"])?;
                        Some((a.name, Query::Artist(a.uri, 0)))
                    }));
                result.links.extend(
                    rows(&search["albumsV2"])?
                        .iter()
                        .filter_map(|r| album(&r["data"])),
                );
                return Ok(result);
            }
            Query::Artist(uri, offset) => {
                let a = &data["artists"][0];
                if a["uri"] != uri.as_str() {
                    return Err(invalid());
                }
                let discography = &a["discography"];
                let page = &discography["popularReleasesAlbums"];
                result.links.extend(rows(page)?.iter().filter_map(album));
                (page, offset, &discography["topTracks"])
            }
            Query::Album(uri, offset) => {
                let a = &data["albums"][0];
                if a["uri"] != uri.as_str() {
                    return Err(invalid());
                }
                (&a["tracks"], offset, &a["tracks"])
            }
        };
        result.items.extend(
            rows(tracks)?
                .iter()
                .filter_map(|r| free::track(&r["track"], None).map(PlayableItem::Track)),
        );
        let count = rows(page)?.len() as u32;
        let next = offset.saturating_add(count);
        if count > 0 && u64::from(next) < page["totalCount"].as_u64().unwrap_or_default() {
            result.more = match q {
                Query::Artist(uri, _) => Some(Query::Artist(uri.clone(), next)),
                Query::Album(uri, _) => Some(Query::Album(uri.clone(), next)),
                _ => None,
            };
        }
        Ok(result)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn recorded_search_and_drilldowns() {
            let body =
                serde_json::from_str(include_str!("testdata/free/curation-v2.json")).unwrap();
            let q = Query::Search("jazz".into());
            assert_eq!(
                query(&q)["variables"],
                json!({"term":"jazz","offset":0,"limit":10,"numberOfTopResults":10,"includeEpisodeContentRatingsV2":true})
            );
            let results = parse(&q, &body).unwrap();
            assert_eq!(results.items.len(), 2);
            assert!(matches!(results.items[1], PlayableItem::Episode(_)));
            assert_eq!(results.links.len(), 2);
            let artist =
                serde_json::from_str(include_str!("testdata/free/curation-artist.json")).unwrap();
            let artist = parse(&results.links[0].1, &artist).unwrap();
            assert_eq!((artist.items.len(), artist.links.len()), (1, 1));
            let album =
                serde_json::from_str(include_str!("testdata/free/curation-album.json")).unwrap();
            let album = parse(&results.links[1].1, &album).unwrap();
            assert_eq!(album.items.len(), 1);
            let next = query(&album.more.unwrap());
            assert_eq!(next["operationName"], "queryInlineCurationSearchAlbum");
            assert_eq!(next["variables"]["offset"], 1);
            assert_eq!(next["variables"]["limit"], 100);
            assert!(parse(&q, &json!({"errors":[{}]})).is_err());
            let empty = json!({"items":[]});
            assert!(parse(&q,&json!({"data":{"searchV2":{"tracksV2":empty,"episodes":empty,"artists":empty,"albumsV2":empty}}})).unwrap().items.is_empty());
        }
        #[test]
        fn editing_invalidates_pending_search_and_back_restores_rows() {
            let mut s = State::default();
            let query = Query::Search("a".into());
            s.start(Action::Load(query.clone()), 1);
            s.start(Action::Edit("b".into()), 2);
            s.receive(1, Some(Results::default()));
            assert!(s.stack.is_empty());
            s.start(Action::Load(query.clone()), 3);
            s.receive(3, None);
            assert_eq!(s.failed, Some(query.clone()));
            s.start(Action::Load(query), 4);
            s.receive(4, Some(Results::default()));
            s.start(Action::Load(Query::Artist("a".into(), 0)), 5);
            s.receive(5, Some(Results::default()));
            s.start(Action::Back, 6);
            assert_eq!(s.stack.len(), 1);
        }
    }
}
