//! Podcast timestamps are a Spotify playlist of podcast-chapter URIs, not
//! audiobook chapters. A missing list must not hide the episode description.
use crate::api::ApiError;
use crate::api::models::pick_image;
use crate::backend::ApiResult;
use crate::free_details::{Row, Sheet, View};
use crate::free_podcasts;
use crate::free_reads::{answer, persisted};
use crate::model::Page;
use crate::util::{format_duration_ms, strip_html};
use crate::web_player::Reader;
use serde_json::{Value, json};

pub fn related_query(uri: &str) -> Value {
    persisted(
        "internalLinkRecommenderEpisode",
        "122f5c777aae5c0918baec11cd646b7034b8f213f260097b4d229ad947ec7f93",
        json!({"uri":uri,"includeEpisodeContentRatingsV2":true}),
    )
}

pub fn related(body: &Value) -> ApiResult<Sheet> {
    let entries = body
        .pointer("/data/seoRecommendedEpisode/items")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::Decode("Missing related episodes".into()))?;
    let rows = entries
        .iter()
        .filter_map(|row| free_podcasts::episode_data(&row["data"]))
        .map(|ep| Row::Link {
            title: ep.name,
            subtitle: ep.show.map(|s| s.name).unwrap_or_default(),
            image: pick_image(&ep.images, 92).map(String::from),
            page: Page::Details(View::Episode(ep.uri)),
        })
        .collect();
    Ok(Sheet {
        rows,
        ..Sheet::default()
    })
}

fn start(item: &Value) -> Option<u32> {
    item["uri"]
        .as_str()?
        .strip_prefix("spotify:podcast-chapter:")?;
    item.pointer("/attributes/formatAttributes")?
        .as_array()?
        .iter()
        .find(|a| a["key"] == "chapter.start_position_in_milliseconds")?["value"]
        .as_str()?
        .parse()
        .ok()
}

// The list carries times, not titles. Use the creator's matching description
// lines when present, without assuming every timestamp is a chapter.
fn label(description: &str, ms: u32) -> String {
    let time = format_duration_ms(ms);
    let title = description.lines().find_map(|line| {
        let (at, title) = line.trim().strip_prefix('(')?.split_once(") - ")?;
        (at.trim_start_matches('0') == time.trim_start_matches('0')).then_some(title)
    });
    title.map_or_else(|| time.clone(), |title| format!("{time}  ·  {title}"))
}

pub fn parse(body: &Value, markers: Option<&Value>) -> ApiResult<Sheet> {
    let ep = free_podcasts::episode(body)?;
    let mut rows = Vec::new();
    if let Some(show) = ep.show {
        rows.push(Row::Link {
            title: show.name,
            subtitle: [ep.release_date, Some(format_duration_ms(ep.duration_ms))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            image: pick_image(&ep.images, 92).map(String::from),
            page: Page::Show(show.id),
        });
    }
    if ep.subscriber_only == Some(true) {
        rows.push(Row::SubscribersOnly);
    }
    let description = body
        .pointer("/data/episodeUnionV2/htmlDescription")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|html| {
            strip_html(
                &html
                    .replace("<br />", "\n")
                    .replace("<br>", "\n")
                    .replace("</p>", "\n"),
            )
        })
        .unwrap_or(ep.description);
    if !description.trim().is_empty() {
        rows.push(Row::Description(description.clone()));
    }
    let times: Vec<_> = markers
        .and_then(|v| v.pointer("/contents/items"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(start)
        .filter(|&ms| ms < ep.duration_ms)
        .map(|ms| label(&description, ms))
        .collect();
    if !times.is_empty() {
        rows.push(Row::Chapters(times));
    }
    rows.push(Row::More(View::RelatedEpisodes(ep.uri)));
    Ok(Sheet {
        title: ep.name,
        rows,
        ..Sheet::default()
    })
}

pub async fn read(reader: &Reader, uri: &str) -> ApiResult<Sheet> {
    let (body, markers) = tokio::join!(
        reader.query(&free_podcasts::episode_query(uri)),
        reader.query(&json!({"podcastChapters":uri}))
    );
    parse(&answer(body)?, answer(markers).ok().as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chapter_times_belong_to_the_episode_not_a_book() {
        let data: Value =
            serde_json::from_str(include_str!("testdata/free/episode-detail.json")).unwrap();
        let page = parse(&data, Some(&data["markers"])).unwrap();
        assert!(matches!(
            &page.rows[0],
            Row::Link {
                page: Page::Show(_),
                ..
            }
        ));
        assert!(matches!(&page.rows[1],Row::Description(s) if s.starts_with("Summary.\n")));
        let Row::Chapters(times) = &page.rows[2] else {
            panic!()
        };
        assert_eq!(times, &["0:00  ·  Intro", "3:04  ·  Part 2"]);
        assert_eq!(label("", 3_601_000), "1:00:01");
        assert!(
            parse(&data, None)
                .unwrap()
                .rows
                .iter()
                .all(|r| !matches!(r, Row::Chapters(_)))
        );
        assert!(start(&json!({"uri":"spotify:chapter:book"})).is_none());
        assert!(matches!(
            related(&data).unwrap().rows[0],
            Row::Link {
                page: Page::Details(View::Episode(_)),
                ..
            }
        ));
        assert_eq!(
            related_query("e")["variables"],
            json!({"uri":"e","includeEpisodeContentRatingsV2":true})
        );
        assert_eq!(
            free_podcasts::episode_query("e")["extensions"]["persistedQuery"]["sha256Hash"],
            "ba44ed60ac53e1dee63e6a9afd961ed14ecfd222fe5a1c0d8864172be1508266"
        );
        assert!(parse(&json!({}), None).is_err());
        assert!(
            related(&json!({"data":{"seoRecommendedEpisode":{"items":[]}}}))
                .unwrap()
                .rows
                .is_empty()
        );
    }
}
