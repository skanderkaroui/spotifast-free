//! Single-item recommendation feedback is separate from library membership.
pub fn supported(uri: &str) -> bool {
    uri.strip_prefix("spotify:playlist:")
        .or_else(|| uri.strip_prefix("spotify:track:"))
        .is_some_and(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}
#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::{api::ApiError, free_controls::Status, free_reads::answer, web_player::Reader};
    use serde_json::{Value, json};
    fn failed() -> ApiError {
        ApiError::Decode("Unexpected taste profile answer".into())
    }
    fn query(account: &str, uri: &str, target: Option<bool>) -> Value {
        let mut args = json!({"username":account,"uri":uri});
        if let Some(exclude) = target {
            args["exclude"] = json!(exclude);
        }
        json!({"taste":args})
    }
    fn contains(v: &Value) -> Result<bool, ApiError> {
        let [found] = v["found"].as_array().ok_or_else(failed)?.as_slice() else {
            return Err(failed());
        };
        found.as_bool().ok_or_else(failed)
    }
    pub async fn handle(
        reader: &Reader,
        account: &str,
        uri: &str,
        target: Option<bool>,
    ) -> Result<Status, ApiError> {
        if !supported(uri) {
            return Ok(Status::Unavailable);
        }
        if target.is_some() {
            answer(reader.query(&query(account, uri, target)).await)?;
        }
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            }
            let current = contains(&answer(reader.query(&query(account, uri, None)).await)?)?;
            if target.is_none_or(|desired| current == desired) {
                return Ok(Status::Ready(current));
            }
        }
        Err(failed())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn only_one_playlist_or_track_and_no_write_field_on_read() {
            let uri = "spotify:playlist:playlist00000000000001";
            assert!(supported(uri));
            assert!(supported("spotify:track:track00000000000000001"));
            assert!(!supported("spotify:album:album00000000000000001"));
            assert!(!supported("spotify:local:file"));
            assert_eq!(
                query("listener", uri, None),
                json!({"taste":{"username":"listener","uri":uri}})
            );
            for target in [true, false] {
                assert_eq!(
                    query("listener", uri, Some(target))["taste"]["exclude"],
                    target
                );
            }
            let v =
                serde_json::from_str(include_str!("testdata/free/taste-contains.json")).unwrap();
            assert!(!contains(&v).unwrap());
            assert!(contains(&json!({"found":[true]})).unwrap());
            for bad in [
                json!({}),
                json!({"found":[]}),
                json!({"found":[true,false]}),
            ] {
                assert!(contains(&bad).is_err());
            }
        }
    }
}
#[cfg(free_helper)]
pub use wire::handle;
