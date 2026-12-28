//! Credits from the Free web player's View credits dialog. The contributors
//! are ordered by Spotify, and can appear again under a different role.

#[derive(Clone, Debug, PartialEq)]
pub struct Credits {
    pub groups: Vec<(String, Vec<Contributor>)>,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Contributor {
    pub name: String,
    pub role: String,
    pub artist_id: Option<String>,
}

#[cfg(free_helper)]
pub(crate) fn query(uri: &str) -> serde_json::Value {
    crate::free_reads::persisted(
        "queryTrackCreditsGroupedModal",
        "c5ac6204bd7548b8c191923166af82bd119ae3ac6d775354d56ed0dbe54bba3d",
        serde_json::json!({"trackUri":uri,"contributorsLimit":100,"contributorsOffset":0,"enableAiDisclosure":false}),
    )
}

#[cfg(free_helper)]
pub(crate) fn parse(body: &serde_json::Value) -> Result<Credits, crate::api::ApiError> {
    use serde_json::Value;
    let credits = body.pointer("/data/trackUnion/creditsTrait");
    let rows = credits
        .and_then(|v| v.pointer("/contributors/items"))
        .and_then(Value::as_array)
        .ok_or_else(|| crate::api::ApiError::Decode("missing credit contributors".into()))?;
    let mut groups: Vec<(String, Vec<Contributor>)> = Vec::new();
    for row in rows {
        let Some(name) = row["name"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let group = row
            .pointer("/roleGroup/name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let contributor = Contributor {
            name: name.into(),
            role: row["role"].as_str().unwrap_or_default().into(),
            artist_id: row["uri"]
                .as_str()
                .and_then(|s| s.strip_prefix("spotify:artist:"))
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        };
        if let Some((_, people)) = groups.iter_mut().find(|(g, _)| g == group) {
            people.push(contributor)
        } else {
            groups.push((group.into(), vec![contributor]))
        }
    }
    Ok(Credits {
        groups,
        sources: credits
            .and_then(|v| v.pointer("/sources/items"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| r["name"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

#[cfg(all(test, free_helper))]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn modal_request_matches_the_song_menu() {
        let q = query("spotify:track:test");
        assert_eq!(q["operationName"], "queryTrackCreditsGroupedModal");
        assert_eq!(
            q["variables"],
            json!({"trackUri":"spotify:track:test","contributorsLimit":100,"contributorsOffset":0,"enableAiDisclosure":false})
        );
        assert_eq!(
            q["extensions"]["persistedQuery"]["sha256Hash"],
            "c5ac6204bd7548b8c191923166af82bd119ae3ac6d775354d56ed0dbe54bba3d"
        );
    }
    #[test]
    fn grouped_modal_preserves_roles_and_source() {
        let body = serde_json::from_str(include_str!("testdata/free/track-credits.json")).unwrap();
        let credits = parse(&body).unwrap();
        assert_eq!(credits.groups.len(), 3);
        assert_eq!(credits.groups[1].0, "Composition and lyrics");
        assert_eq!(
            credits.groups[1].1[0].artist_id,
            credits.groups[2].1[0].artist_id
        );
        assert_eq!(credits.groups[2].1[0].role, "Producer");
        assert_eq!(credits.sources, ["Label 1"]);
    }
    #[test]
    fn empty_credits_are_not_a_failed_request() {
        assert!(
            parse(&json!({"data":{"trackUnion":{"creditsTrait":{"contributors":{"items":[]}}}}}))
                .unwrap()
                .groups
                .is_empty()
        );
        assert!(parse(&json!({"errors":[{}]})).is_err());
    }
}
