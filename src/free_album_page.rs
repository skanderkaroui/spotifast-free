//! The album header supplies both release shelves. Merchandise is a separate
//! read and may be empty even for artists who have a store.
use crate::api::models::Album;

#[derive(Debug, Default, PartialEq)]
pub struct ReleaseLinks {
    pub editions: Vec<Album>,
    pub more: Vec<Album>,
}

#[cfg(free_helper)]
mod reads {
    use super::*;
    use crate::api::ApiError;
    use crate::backend::ApiResult;
    use crate::free_details::{Row, Sheet};
    use crate::free_reads::{album_header, persisted};
    use serde_json::{Value, json};

    pub fn links(data: &Value) -> ReleaseLinks {
        let list = |v: &Value| {
            v.as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["uri"] != data["uri"])
                .filter_map(album_header)
                .collect::<Vec<_>>()
        };
        let editions = list(&data["releases"]["items"]);
        let mut more = Vec::new();
        for artist in data["moreAlbumsByArtist"]["items"]
            .as_array()
            .into_iter()
            .flatten()
        {
            for album in list(&artist["discography"]["popularReleasesAlbums"]["items"]) {
                if !more.iter().any(|a: &Album| a.uri == album.uri) {
                    more.push(album);
                }
            }
        }
        ReleaseLinks { editions, more }
    }
    pub fn merch_query(uri: &str) -> Value {
        persisted(
            "queryAlbumMerch",
            "3ef44ed6f17be67299538fe77faffab4075aeaf9e1085f10fc835592266711b5",
            json!({"uri":uri}),
        )
    }
    pub fn merch(body: &Value) -> ApiResult<Sheet> {
        let items = body
            .pointer("/data/albumUnion/merch/items")
            .and_then(Value::as_array)
            .ok_or_else(|| ApiError::Decode("Missing album merchandise".into()))?;
        let rows = items
            .iter()
            .filter_map(|item| {
                let url = item["url"]
                    .as_str()?
                    .strip_prefix("https://shop.spotify.com/")?;
                let title = item["nameV2"].as_str()?.trim();
                if title.is_empty() || url.is_empty() {
                    return None;
                }
                Some(Row::Product {
                    title: title.into(),
                    price: item["price"].as_str().unwrap_or_default().into(),
                    image: item
                        .pointer("/image/sources/0/url")
                        .and_then(Value::as_str)
                        .map(String::from),
                    url: format!("https://shop.spotify.com/{url}"),
                })
            })
            .collect();
        Ok(Sheet {
            rows,
            ..Sheet::default()
        })
    }
}
#[cfg(free_helper)]
pub use reads::*;

#[cfg(all(free_helper, test))]
mod tests {
    use super::*;
    use crate::free_details::Row;
    use serde_json::{Value, json};
    #[test]
    fn artist_releases_and_other_editions_are_not_the_same_shelf() {
        let body: Value =
            serde_json::from_str(include_str!("testdata/free/album-detail.json")).unwrap();
        let album = crate::free_reads::album(&body, 0).unwrap();
        let links = album.web_releases.unwrap();
        assert_eq!(links.editions[0].name, "Edition 2");
        assert_eq!(links.more[0].name, "Album 2");
        assert_eq!(
            merch_query(&album.uri)["variables"],
            json!({"uri":album.uri})
        );
        let shop = merch(&body).unwrap();
        assert!(
            matches!(&shop.rows[0],Row::Product{url,..} if url=="https://shop.spotify.com/product/1")
        );
        for items in [
            json!([]),
            json!([{"nameV2":"Bad","url":"https://shop.spotify.com.example.org/fake"}]),
        ] {
            assert!(
                merch(&json!({"data":{"albumUnion":{"merch":{"items":items}}}}))
                    .unwrap()
                    .rows
                    .is_empty()
            );
        }
        assert!(merch(&json!({})).is_err());
    }
}
