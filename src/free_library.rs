//! The web player's combined library. Cursors count raw rows, not just the
//! entity kinds this version of the native client can open.
use crate::model::Page;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub filters: Vec<String>,
    pub order: Option<String>,
    pub text: String,
    pub folders: Vec<(String, String)>,
    pub offset: u32,
}

#[derive(Debug)]
pub struct Row {
    pub uri: String,
    pub name: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub page: Option<Page>,
    pub count: usize,
    pub pinnable: bool,
}

#[derive(Debug, Default)]
pub struct Results {
    pub filters: Vec<(String, String)>,
    pub orders: Vec<(String, String)>,
    pub selected: Option<String>,
    pub rows: Vec<Row>,
    pub next: Option<u32>,
}

#[derive(Default)]
pub struct Browser {
    pub query: Query,
    pub results: Results,
    pub loading: bool,
    pub failed: bool,
    pub loaded: bool,
}
impl Browser {
    pub fn begin(&mut self, q: &Query) -> bool {
        if self.loading && &self.query == q {
            return false;
        }
        if q.offset != 0 && !self.failed && self.results.next != Some(q.offset) {
            return false;
        }
        if q.offset == 0 {
            self.results.rows.clear();
            self.results.next = None;
        }
        self.query = q.clone();
        self.loading = true;
        self.failed = false;
        true
    }
    pub fn finish(&mut self, q: &Query, result: Option<Results>) {
        if &self.query != q || !self.loading {
            return;
        }
        self.loading = false;
        self.loaded = true;
        if let Some(mut page) = result {
            if q.offset != 0 {
                self.results.rows.append(&mut page.rows);
                page.rows = std::mem::take(&mut self.results.rows);
            }
            self.results = page;
        } else {
            self.failed = true;
        }
    }
}

#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::{api::ApiError, free_reads::persisted};
    use serde_json::{Value, json};
    pub fn query(q: &Query) -> Value {
        persisted(
            "libraryV3",
            "83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c",
            json!({
                "filters":q.filters,"order":q.order,"textFilter":q.text,"features":["LIKED_SONGS","YOUR_EPISODES_V2","PRERELEASES","PRERELEASES_V2","CLIPS","EVENTS"],
                "limit":50,"offset":q.offset,"flatten":!q.text.is_empty(),"expandedFolders":[],"folderUri":q.folders.last().map(|(uri,_)|uri),"includeFoldersWhenFlattening":true
            }),
        )
    }
    fn row(v: &Value) -> Option<Row> {
        let d = &v["item"]["data"];
        let uri = d["uri"].as_str()?;
        let (_, id) = uri.rsplit_once(':')?;
        let page = match uri {
            "spotify:collection:tracks" => Some(Page::LikedSongs),
            "spotify:collection:your-episodes" => Some(Page::Episodes),
            _ if uri.starts_with("spotify:playlist:") => Some(Page::Playlist(id.into())),
            _ if uri.starts_with("spotify:album:") => Some(Page::Album(id.into())),
            _ if uri.starts_with("spotify:artist:") => Some(Page::Artist(id.into())),
            _ if uri.starts_with("spotify:show:") => Some(Page::Show(id.into())),
            _ if uri.starts_with("spotify:folder:") => None,
            _ => return None,
        };
        let pick = |paths: &[&str]| {
            paths
                .iter()
                .find_map(|path| d.pointer(path)?.as_str().map(str::to_owned))
        };
        Some(Row {
            uri: uri.into(),
            page,
            name: pick(&["/name", "/profile/name"])?,
            subtitle: pick(&[
                "/ownerV2/data/name",
                "/artists/items/0/profile/name",
                "/publisher/name",
            ])
            .unwrap_or_default(),
            image: pick(&[
                "/images/items/0/sources/0/url",
                "/coverArt/sources/0/url",
                "/visuals/avatarImage/sources/0/url",
            ])
            .filter(|url| url.starts_with("https://")),
            count: d["playlistCount"].as_u64().unwrap_or_default() as usize,
            pinnable: v["pinnable"] == true,
        })
    }
    pub fn parse(v: &Value, q: &Query) -> Result<Results, ApiError> {
        let err = || ApiError::Decode("Missing library page".into());
        let l = v.pointer("/data/me/libraryV3").ok_or_else(err)?;
        let raw = l["items"].as_array().ok_or_else(err)?;
        let total = l["totalCount"].as_u64().ok_or_else(err)?;
        if l["pagingInfo"]["offset"] != q.offset {
            return Err(err());
        }
        let end = q.offset.saturating_add(raw.len() as u32);
        let choices = |field: &str| {
            l[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    Some((c["id"].as_str()?.to_owned(), c["name"].as_str()?.to_owned()))
                })
                .collect()
        };
        Ok(Results {
            filters: choices("availableFilters"),
            orders: choices("availableSortOrders"),
            selected: l["selectedSortOrder"]["name"].as_str().map(str::to_owned),
            rows: raw.iter().filter_map(row).collect(),
            next: (!raw.is_empty() && u64::from(end) < total).then_some(end),
        })
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn categories_and_orders_come_from_the_response() {
            let mut v: Value =
                serde_json::from_str(include_str!("testdata/free/account-library.json")).unwrap();
            let q = Query::default();
            let r = parse(&v, &q).unwrap();
            assert_eq!(r.rows.len(), 4);
            assert_eq!(r.filters[0].0, "Playlists");
            assert_eq!(r.orders[3].0, "Creator");
            assert_eq!(r.next, None);
            let l = &mut v["data"]["me"]["libraryV3"];
            l["items"][1] = json!({});
            l["totalCount"] = json!(100);
            let page = parse(&v, &q).unwrap();
            assert_eq!(page.next, Some(4));
            assert_eq!(page.rows.len(), 3);
            v["data"]["me"]["libraryV3"]["items"] = json!([]);
            assert_eq!(parse(&v, &q).unwrap().next, None);
            assert!(parse(&json!({}), &q).is_err());
        }
        #[test]
        fn text_flattens_and_a_late_previous_filter_is_ignored() {
            let q = Query {
                filters: vec!["Playlists".into(), "By you".into()],
                order: Some("Creator".into()),
                text: "test".into(),
                ..Default::default()
            };
            let vars = &query(&q)["variables"];
            assert_eq!(vars["filters"], json!(["Playlists", "By you"]));
            assert_eq!(vars["order"], "Creator");
            assert_eq!(vars["flatten"], true);
            let mut b = Browser::default();
            b.begin(&Query::default());
            b.begin(&q);
            b.finish(&Query::default(), None);
            assert!(b.loading);
            b.finish(&q, None);
            assert!(b.failed);
        }
    }
}
#[cfg(free_helper)]
pub use wire::{parse, query};
