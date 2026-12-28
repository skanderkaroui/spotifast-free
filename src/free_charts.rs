//! Spotify supplies navigation as well as rankings. Not every country has
//! categories. Follow only the destinations the selected chart hub returns.
use crate::api::ApiError;
use crate::backend::ApiResult;
use crate::free_details::{Row, Sheet, View};
use crate::model::Page;
use serde_json::{Value, json};

pub fn query(uri: &str) -> Value {
    json!({"podcastCharts":uri})
}

fn row(item: &Value) -> Option<Row> {
    let uri = item.pointer("/events/click/data/uri")?.as_str()?;
    let mut title = item["text"]["title"].as_str()?.to_owned();
    let page = if uri.starts_with("spotify:podcastcharts:") {
        Page::Details(View::Chart(uri.into()))
    } else {
        let id = uri.strip_prefix("spotify:show:")?;
        let rank = item["custom"]["rowIndex"].as_u64()?;
        title = format!("{rank}.  {title}");
        Page::Show(id.into())
    };
    let subtitle = ["subtitle", "description"]
        .iter()
        .filter_map(|key| item["text"][key].as_str())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    Some(Row::Link {
        title,
        subtitle,
        image: item
            .pointer("/images/main/uri")
            .and_then(Value::as_str)
            .map(String::from),
        page,
    })
}

pub fn parse(body: &Value) -> ApiResult<Sheet> {
    let items = body["body"]
        .as_array()
        .ok_or_else(|| ApiError::Decode("Missing podcast chart".into()))?;
    Ok(Sheet {
        title: [
            body["title"].as_str(),
            body.pointer("/header/text/subtitle")
                .and_then(Value::as_str),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
        rows: items.iter().filter_map(row).collect(),
        ..Sheet::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chart_links_follow_the_market_and_keep_spotify_ranks() {
        let data: Value =
            serde_json::from_str(include_str!("testdata/free/podcast-charts.json")).unwrap();
        for (key, path) in [
            ("regions", "region:ar"),
            ("region", "categories:us"),
            ("genre", "chart:category:us:arts"),
        ] {
            let page = parse(&data[key]).unwrap();
            let Row::Link {
                page: Page::Details(View::Chart(uri)),
                ..
            } = &page.rows[0]
            else {
                panic!()
            };
            assert_eq!(
                query(uri),
                json!({"podcastCharts":format!("spotify:podcastcharts:{path}")})
            );
        }
        let page = parse(&data["chart"]).unwrap();
        assert!(
            matches!(&page.rows[1],Row::Link{title,page:Page::Show(_),..} if title.starts_with("3."))
        );
        assert!(parse(&json!({"body":[]})).unwrap().rows.is_empty());
        assert!(parse(&json!({"error":{}})).is_err());
    }
}
