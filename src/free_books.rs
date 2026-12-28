//! Audiobook metadata, chapter paging, and related titles. A chapter can
//! have an episode URI without being available to a Free listener.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub authors: Vec<String>,
    pub narrators: Vec<String>,
    pub upsell: bool,
    pub duration_ms: Option<u32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub name: String,
    pub duration_ms: Option<u32>,
    pub payment_required: bool,
}

#[cfg(free_helper)]
mod read {
    use super::{Book, Chapter};
    use crate::{
        api::{ApiError, models::Page},
        free_reads::persisted,
    };
    use serde_json::{Value, json};
    fn number(v: Option<&Value>) -> Option<u32> {
        u32::try_from(v?.as_u64()?).ok()
    }
    pub fn book(data: &Value) -> Option<Book> {
        if data["__typename"] != "Audiobook" {
            return None;
        }
        let names = |k: &str| {
            data[k]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    p["name"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                })
                .collect()
        };
        Some(Book {
            authors: names("authorsV2"),
            narrators: names("narrators"),
            upsell: data
                .pointer("/accessInfo/accessExplanation/__typename")
                .and_then(Value::as_str)
                == Some("UpsellAccessExplanation"),
            duration_ms: number(data.pointer("/duration/totalMilliseconds")),
        })
    }
    pub fn chapter_query(uri: &str, offset: u32) -> Value {
        persisted(
            "queryBookChapters",
            "8f342d1c624755901657fa65cbb80dd3bacbcca2f6d802f570ae3269d59a403e",
            json!({"uri":uri,"offset":offset,"limit":50}),
        )
    }
    pub fn chapters(v: &Value, offset: u32) -> Result<Page<Chapter>, ApiError> {
        let p = v
            .pointer("/data/podcastUnionV2/chaptersV2")
            .ok_or_else(|| ApiError::Decode("no audiobook chapters".into()))?;
        let rows = p["items"]
            .as_array()
            .ok_or_else(|| ApiError::Decode("no chapter list".into()))?;
        let next =
            number(p.pointer("/pagingInfo/nextOffset")).filter(|n| *n > offset && !rows.is_empty());
        Ok(Page {
            items: rows
                .iter()
                .filter_map(|row| {
                    let d = row.pointer("/entity/data")?;
                    Some(Chapter {
                        name: d["name"].as_str()?.into(),
                        payment_required: d.pointer("/playability/reason").and_then(Value::as_str)
                            == Some("PAYMENT_REQUIRED"),
                        duration_ms: number(d.pointer("/duration/totalMilliseconds")),
                    })
                })
                .collect(),
            offset,
            total: number(p.get("totalCount")).unwrap_or_default(),
            limit: next.map_or(rows.len() as u32, |n| n - offset),
            next: next.map(|n| format!("offset:{n}")),
        })
    }
    pub fn similar_query(uri: &str, book: bool) -> Value {
        let (name, hash) = if book {
            (
                "similarAudiobooks",
                "d62da1bbf5859e5a156da1f52ce21a73a642f925db717a179fd89626b27a80b8",
            )
        } else {
            (
                "internalLinkRecommenderShow",
                "6c369ff272a666b31fef1629c169925a1bd80f372195396c82304142cacd89e8",
            )
        };
        persisted(name, hash, json!({"uri":uri}))
    }
    pub fn similar(v: &Value, book: bool) -> Result<Vec<(String, String)>, ApiError> {
        let path = if book {
            "/data/seoRecommendedAudiobook/items"
        } else {
            "/data/seoRecommendedPodcast/items"
        };
        let rows = v
            .pointer(path)
            .and_then(Value::as_array)
            .ok_or_else(|| ApiError::Decode("no related shows".into()))?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let d = r.get("data")?;
                Some((
                    d["name"].as_str()?.into(),
                    d["uri"].as_str()?.strip_prefix("spotify:show:")?.into(),
                ))
            })
            .collect())
    }
}
#[cfg(free_helper)]
pub(crate) use read::*;

#[cfg(all(test, free_helper))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn recorded() -> Value {
        serde_json::from_str(include_str!("testdata/free/book-page.json")).unwrap()
    }
    #[test]
    fn a_playable_show_header_is_not_an_unlocked_audiobook() {
        let v = recorded();
        let show = crate::free_podcasts::show(&v["header"]).unwrap();
        let book = show.book.unwrap();
        assert!(book.upsell);
        assert_eq!(book.authors, ["Author 1"]);
        assert_eq!(book.narrators, ["Narrator 1"]);
        let rows = chapters(&v["chapters"], 0).unwrap();
        assert_eq!(rows.items[0].name, "Chapter 1");
        assert!(rows.items[0].payment_required);
        assert_eq!(rows.next_offset(), None);
    }
    #[test]
    fn chapter_pages_use_the_server_offset_and_stop_on_empty() {
        let mut v = recorded()["chapters"].clone();
        let p = &mut v["data"]["podcastUnionV2"]["chaptersV2"];
        p["pagingInfo"]["nextOffset"] = json!(50);
        assert_eq!(chapters(&v, 0).unwrap().next_offset(), Some(50));
        v["data"]["podcastUnionV2"]["chaptersV2"]["items"] = json!([]);
        assert_eq!(chapters(&v, 0).unwrap().next_offset(), None);
        assert!(chapters(&Value::Null, 0).is_err());
        let q = chapter_query("spotify:show:id", 50);
        assert_eq!(q["operationName"], "queryBookChapters");
        assert_eq!(
            q["variables"],
            json!({"uri":"spotify:show:id","offset":50,"limit":50})
        );
    }
    #[test]
    fn similar_titles_follow_the_type_spotify_returned() {
        let v = recorded();
        for (book, key, op) in [
            (true, "book_related", "similarAudiobooks"),
            (false, "podcast_related", "internalLinkRecommenderShow"),
        ] {
            assert_eq!(similar_query("spotify:show:id", book)["operationName"], op);
            assert_eq!(similar(&v[key], book).unwrap().len(), 1);
            assert!(similar(&v[key], !book).is_err());
        }
    }
}
