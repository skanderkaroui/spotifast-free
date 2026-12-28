//! Your Updates in the account menu is separate from the What's New feed.
//! Only the forward cursor is used. The latest cursor acknowledges delivery
//! on the web, so we neither store nor send it.
use crate::api::ApiError;
use crate::backend::ApiResult;
use crate::free_details::{Row, Sheet, View};
use crate::model::Page;
use serde_json::{Value, json};

pub fn query(cursor: &str) -> Value {
    json!({"notifications":cursor})
}

// A track or episode action must open details, never initiate playback.
fn destination(raw: &str) -> Option<Page> {
    let uri = crate::link::parse(&raw.replace(":internal:podcast:", ":"))?;
    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
    Some(match kind {
        "album" => Page::Album(id.into()),
        "artist" => Page::Artist(id.into()),
        "playlist" => Page::Playlist(id.into()),
        "show" => Page::Show(id.into()),
        "episode" => Page::Details(View::Episode(uri)),
        "track" => Page::Details(View::Song(uri)),
        _ => return None,
    })
}

pub fn parse(body: &Value, cursor: &str) -> ApiResult<Sheet> {
    let items = body["notifications"]
        .as_array()
        .ok_or_else(|| ApiError::Decode("Missing notifications".into()))?;
    let mut rows = Vec::new();
    for item in items {
        let Some(title) = item["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let timestamp = item["createdTimestamp"].as_str().unwrap_or_default();
        rows.push(Row::Notice {
            title: title.into(),
            date: timestamp.split('T').next().unwrap_or_default().into(),
            unread: item["isNew"] == true,
            page: item["action"]["uri"].as_str().and_then(destination),
        });
    }
    if let Some(next) = body["forwardCursor"]
        .as_str()
        .filter(|v| !v.is_empty() && *v != cursor)
    {
        rows.push(Row::More(View::Notifications(next.into())));
    }
    Ok(Sheet {
        rows,
        ..Sheet::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn updates_are_read_only_even_when_paging_or_opening_a_song() {
        let empty: Value =
            serde_json::from_str(include_str!("testdata/free/notifications.json")).unwrap();
        assert!(parse(&empty, "").unwrap().rows.is_empty());
        assert!(parse(&json!({"error":{}}), "").is_err());
        assert_eq!(query(""), json!({"notifications":""}));
        // The recorded account was caught up. Exercise the player's populated
        // item fields and paging contract with synthetic data only.
        let body = json!({"notifications":[
            {"title":" Song ", "isNew":true, "createdTimestamp":"2030-01-01T14:00:00Z",
             "action":{"uri":"spotify:track:track00000000000000001"}},
            {"title":"Other", "action":{"uri":"https://example.org/"}}
        ],"forwardCursor":"next", "latestCursor":"never-send"});
        let page = parse(&body, "").unwrap();
        assert!(
            matches!(&page.rows[0], Row::Notice{title, date, unread:true, page:Some(Page::Details(View::Song(_)))} if title=="Song" && date=="2030-01-01")
        );
        assert!(matches!(
            &page.rows[1],
            Row::Notice {
                unread: false,
                page: None,
                ..
            }
        ));
        let Row::More(View::Notifications(next)) = &page.rows[2] else {
            panic!()
        };
        assert_eq!(query(next), json!({"notifications":"next"}));
        assert_eq!(parse(&body, next).unwrap().rows.len(), 2);
        assert_eq!(
            Page::Details(View::Notifications(next.clone())).encode(),
            "home"
        );
    }
}
