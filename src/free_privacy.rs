//! Profile visibility is account state, not a local preference. A write
//! carries exactly one field mask, never the profile's follow permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Follows,
    Playlists,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change(pub Field, pub bool);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Values {
    pub follows: bool,
    pub playlists: bool,
    pub locked: bool,
}
impl Values {
    pub fn get(self, field: Field) -> bool {
        match field {
            Field::Follows => self.follows,
            Field::Playlists => self.playlists,
        }
    }
}
#[derive(Default)]
pub struct State {
    pub values: Option<Values>,
    pub pending: Option<Change>,
    pub loading: bool,
    pub failed: bool,
}
impl State {
    pub fn begin(&mut self, change: Option<Change>) -> bool {
        if self.loading {
            return false;
        }
        if let Some(Change(field, value)) = change {
            if self
                .values
                .is_none_or(|v| v.locked || v.get(field) == value)
            {
                return false;
            }
        } else if self.values.is_some() {
            return false;
        }
        self.pending = change;
        self.loading = true;
        self.failed = false;
        true
    }
    pub fn finish(&mut self, values: Option<Values>) {
        self.loading = false;
        self.pending = None;
        if let Some(values) = values {
            self.values = Some(values);
        } else {
            self.failed = self.values.is_none();
        }
    }
}
#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::{api::ApiError, free_reads::answer, web_player::Reader};
    use serde_json::{Value, json};
    fn failed() -> ApiError {
        ApiError::Decode("Missing profile privacy settings".into())
    }
    fn query(username: &str, change: Option<Change>) -> Value {
        let mut args = json!({"username":username});
        if let Some(Change(field, value)) = change {
            args["field"] = json!(match field {
                Field::Follows => "show_follows",
                Field::Playlists => "show_published_playlists",
            });
            args["enabled"] = json!(value);
        }
        json!({"profilePrivacy":args})
    }
    fn locked(v: &Value) -> bool {
        !crate::free_controls::allowed(v)
            || !matches!(
                v.pointer("/data/me/account/attributes/lockProfileActivityVisibilityDisabled"),
                Some(Value::Null | Value::Bool(false))
            )
    }
    fn parse(v: &Value, locked: bool) -> Result<Values, ApiError> {
        let bytes = v["bytes"].as_array().ok_or_else(failed)?;
        let mut values = Values {
            follows: false,
            playlists: false,
            locked,
        };
        // The three scalar bool fields default to false when omitted.
        // Refuse unknown shapes instead of showing invented preferences.
        for pair in bytes.chunks(2) {
            let [tag, value] = pair else {
                return Err(failed());
            };
            let value = match value.as_u64() {
                Some(0) => false,
                Some(1) => true,
                _ => return Err(failed()),
            };
            match tag.as_u64() {
                Some(24) => {}
                Some(32) => values.follows = value,
                Some(40) => values.playlists = value,
                _ => return Err(failed()),
            }
        }
        Ok(values)
    }
    pub async fn handle(
        reader: &Reader,
        account: &str,
        change: Option<Change>,
    ) -> Result<Values, ApiError> {
        let locked = locked(&answer(
            reader.query(&crate::free_controls::attributes()).await,
        )?);
        if change.is_some() {
            if locked {
                return Err(failed());
            }
            answer(reader.query(&query(account, change)).await)?;
        }
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            }
            let v = parse(&answer(reader.query(&query(account, None)).await)?, locked)?;
            if change.is_none_or(|Change(field, value)| v.get(field) == value) {
                return Ok(v);
            }
        }
        Err(failed())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn profile_locks_and_masks_are_independent() {
            let mut v: Value =
                serde_json::from_str(include_str!("testdata/free/person-follow.json")).unwrap();
            assert!(!locked(&v["access"]));
            v["access"]["data"]["me"]["account"]["attributes"]["lockProfileActivityVisibilityDisabled"] =
                json!(true);
            assert!(locked(&v["access"]));
            assert!(locked(&json!({})));
            assert_eq!(
                query("user", None),
                json!({"profilePrivacy":{"username":"user"}})
            );
            assert_eq!(
                query("user", Some(Change(Field::Follows, false)))["profilePrivacy"],
                json!({"username":"user","field":"show_follows","enabled":false})
            );
            let values = parse(&json!({"bytes":[24,1,40,1]}), true).unwrap();
            assert!(!values.follows && values.playlists);
            let mut state = State::default();
            state.finish(Some(values));
            assert!(!state.begin(Some(Change(Field::Playlists, false))));
            assert!(parse(&json!({"bytes":[32]}), false).is_err());
            assert!(parse(&json!({}), false).is_err());
            assert!(!parse(&json!({"bytes":[]}), false).unwrap().playlists);
        }
    }
}
#[cfg(free_helper)]
pub use wire::handle;
