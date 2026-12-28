//! Live Events without an inferred location. Only the selected GeoNames city
//! ID goes back to Spotify, never coordinates, geohashes or a profile update.
use crate::api::ApiError;
use crate::backend::ApiResult;
use crate::free_details::{Events, Row, Sheet, View};
use crate::free_reads::persisted;
use crate::model::Page;
use serde_json::{Value, json};

pub fn query(view: &Events) -> Value {
    match view {
        Events::Cities(term) => persisted(
            "searchConcertLocations",
            "43ededefcba8b3f519fd0c2d6c025dfeec9f742cf47d04a3c3711d95b27deda3",
            json!({"query":term}),
        ),
        Events::Concerts { city, .. } => persisted(
            "concertFeed",
            "9cae2dbee3f47904c60bab45256260b3ddb9844d5ef25038c17112619d14ce9a",
            json!({"geoHash":null,"geonameId":city,"dateRange":null,"conceptUris":null,"radiusInKm":null,"paginationKey":null}),
        ),
        Events::Tour(id) => persisted(
            "ArtistConcerts",
            "ef53c43b865496b9890b7167eab1dc614a8949ef9451b3c41184ea888de8bd2b",
            json!({"artistUri":format!("spotify:artist:{id}"),"geoHash":null,"includeNearby":true}),
        ),
        Events::Concert(id) => persisted(
            "concert",
            "3bd57025db4f4b2ccd76f1d7b23b24d6929b5fecc8901983bb062e6b530e5872",
            json!({"uri":format!("spotify:concert:{id}"),"authenticated":true,"supportsPremiumUpsell":true}),
        ),
    }
}

fn when_where(event: &Value) -> String {
    let date = event["startDateIsoString"].as_str().unwrap_or_default();
    let time = date.get(..16).unwrap_or(date).replace('T', " ");
    [
        Some(time.as_str()),
        event["location"]["name"].as_str(),
        event["location"]["city"].as_str(),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}
fn event_row(item: &Value) -> Option<Row> {
    let e = &item["data"];
    let id = e["uri"].as_str()?.strip_prefix("spotify:concert:")?;
    if !valid_id(id) {
        return None;
    }
    Some(Row::Link {
        title: e["title"].as_str()?.into(),
        subtitle: when_where(e),
        image: e
            .pointer("/artists/items/0/data/visuals/avatarImage/sources/0/url")
            .and_then(Value::as_str)
            .map(String::from),
        page: Page::Details(View::Events(Events::Concert(id.into()))),
    })
}
fn valid_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn rows<'a>(value: &'a Value, path: &str) -> ApiResult<&'a [Value]> {
    value
        .pointer(path)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| ApiError::Decode("Missing concert rows".into()))
}
pub fn parse(view: &Events, body: &Value) -> ApiResult<Sheet> {
    let mut sheet = Sheet::default();
    match view {
        Events::Cities(_) => {
            sheet.rows = rows(body, "/data/concertLocations/items")?
                .iter()
                .filter_map(|c| {
                    let city = c["geonameId"].as_str()?;
                    if city.is_empty() || !city.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    let name = c["fullName"].as_str()?.to_owned();
                    Some(Row::Link {
                        title: name.clone(),
                        subtitle: String::new(),
                        image: None,
                        page: Page::Details(View::Events(Events::Concerts {
                            city: city.into(),
                            name,
                        })),
                    })
                })
                .collect()
        }
        Events::Concerts { name, .. } => {
            sheet.title = name.clone();
            for section in rows(body, "/data/liveEventsFeed/sections")? {
                let Some(items) = section["concerts"].as_array() else {
                    continue;
                };
                let mut events = items
                    .iter()
                    .flat_map(|item| {
                        item["concerts"]
                            .as_array()
                            .map_or(std::slice::from_ref(item), Vec::as_slice)
                    })
                    .filter_map(event_row)
                    .peekable();
                if events.peek().is_some()
                    && let Some(title) = section["key"].as_str()
                {
                    sheet.rows.push(Row::Heading(title.into()));
                }
                sheet.rows.extend(events);
            }
        }
        Events::Tour(_) => {
            sheet.title = body["data"]["artistUnion"]["profile"]["name"]
                .as_str()
                .unwrap_or_default()
                .into();
            sheet.rows = rows(body, "/data/concerts/concerts/items")?
                .iter()
                .filter_map(event_row)
                .collect();
        }
        Events::Concert(id) => {
            let e = &body["data"]["concert"];
            if !valid_id(id) || e["uri"] != format!("spotify:concert:{id}") {
                return Err(ApiError::Decode("Missing concert".into()));
            }
            sheet.title = e["title"].as_str().unwrap_or_default().into();
            sheet.description = when_where(e);
            // Keep sale terms and ticket providers on Spotify's official event page.
            if e.pointer("/offers/items")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
            {
                sheet.rows.push(Row::Tickets(format!(
                    "https://open.spotify.com/concert/{id}"
                )));
            }
            for item in rows(e, "/artists/items")? {
                let a = &item["data"];
                if let (Some(name), Some(uri)) = (a["profile"]["name"].as_str(), a["uri"].as_str())
                    && let Some(Page::Artist(id)) = Page::from_uri(uri)
                {
                    sheet.rows.push(Row::Link {
                        title: name.into(),
                        subtitle: String::new(),
                        image: a
                            .pointer("/visuals/avatarImage/sources/0/url")
                            .and_then(Value::as_str)
                            .map(String::from),
                        page: Page::Artist(id),
                    });
                }
            }
        }
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn city_feed_uses_only_the_selected_id_and_expands_grouped_dates() {
        let data = serde_json::from_str(include_str!("testdata/free/live-events.json")).unwrap();
        let search = Events::Cities("City".into());
        assert_eq!(query(&search)["variables"], json!({"query":"City"}));
        let matches = parse(&search, &data).unwrap();
        let Row::Link {
            page: Page::Details(View::Events(view)),
            ..
        } = &matches.rows[0]
        else {
            panic!()
        };
        assert_eq!(
            query(view)["variables"],
            json!({"geoHash":null,"geonameId":"1234","dateRange":null,"conceptUris":null,"radiusInKm":null,"paginationKey":null})
        );
        let feed = parse(view, &data).unwrap();
        assert_eq!(feed.rows.len(), 4);
        let Row::Link {
            page: Page::Details(View::Events(detail)),
            ..
        } = &feed.rows[1]
        else {
            panic!()
        };
        assert_eq!(query(detail)["operationName"], "concert");
        let page = parse(detail, &data).unwrap();
        assert_eq!(page.description, "2030-06-01 20:00 · Venue 1 · City 1");
        assert!(
            matches!(&page.rows[0],Row::Tickets(url) if url=="https://open.spotify.com/concert/0000000000000000000001")
        );
        let tour = Events::Tour("artist".into());
        assert!(query(&tour)["variables"]["geoHash"].is_null());
        assert_eq!(parse(&tour, &data).unwrap().rows.len(), 1);
        assert!(
            parse(view, &json!({"data":{"liveEventsFeed":{"sections":[]}}}))
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(parse(view, &json!({"errors":[{}]})).is_err());
    }
}
