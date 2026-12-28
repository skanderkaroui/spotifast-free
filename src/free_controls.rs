//! Account switches. No write can start before the corresponding read or
//! while another write for this exact key is awaiting confirmation.
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Person(String),
    Taste(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Reading,
    Ready(bool),
    Saving(bool),
    Failed,
    Unavailable,
}

#[derive(Default)]
pub struct Controls(HashMap<Key, Status>);
impl Controls {
    pub fn status(&self, key: &Key) -> Option<Status> {
        self.0.get(key).copied()
    }
    pub fn begin(&mut self, key: &Key, target: Option<bool>) -> bool {
        let next = match (self.status(key), target) {
            (None | Some(Status::Failed), None) => Status::Reading,
            (Some(Status::Ready(old)), Some(new)) if old != new => Status::Saving(new),
            _ => return false,
        };
        self.0.insert(key.clone(), next);
        true
    }
    pub fn finish(&mut self, key: Key, target: Option<bool>, answer: Option<Status>) -> bool {
        let Some(status) = self.status(&key) else {
            return false;
        };
        let next = match (status, target) {
            (Status::Reading, None) => answer.unwrap_or(Status::Failed),
            (Status::Saving(new), Some(wanted)) if new == wanted => {
                if answer != Some(Status::Ready(new)) {
                    self.0.insert(key, Status::Ready(!new));
                    return true;
                }
                Status::Ready(new)
            }
            _ => return false,
        };
        self.0.insert(key, next);
        false
    }
}

pub use crate::free_profiles::valid_user as valid_person;

#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::{
        api::ApiError,
        free_reads::{answer, persisted},
        web_player::Reader,
    };
    use serde_json::{Value, json};
    fn failed() -> ApiError {
        ApiError::Decode("Unexpected account response".into())
    }
    pub(crate) fn attributes() -> Value {
        persisted(
            "accountAttributes",
            "01805c22bd969e0b50158df8de742772f9f6b8c8dc8fd3ba874431f153acec0c",
            json!({}),
        )
    }
    pub(crate) fn allowed(v: &Value) -> bool {
        v.pointer("/data/me/account/attributes/shouldAssureAgeSocial")
            .and_then(Value::as_bool)
            == Some(false)
    }
    fn person(user: &str, target: Option<bool>) -> Value {
        let (op, vars) = match target {
            None => (
                "isFollowingUsers",
                json!({"uris":[format!("spotify:user:{user}")]}),
            ),
            Some(follow) => (
                if follow {
                    "followUsers"
                } else {
                    "unfollowUsers"
                },
                json!({"usernames":[user]}),
            ),
        };
        persisted(
            op,
            "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596",
            vars,
        )
    }
    fn following(v: &Value, user: &str, target: Option<bool>) -> Result<Status, ApiError> {
        if v["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            return Err(failed());
        }
        let data = &v["data"];
        if let Some(follow) = target {
            let (op, kind) = if follow {
                ("followUsers", "FollowUserResult")
            } else {
                ("unfollowUsers", "UnfollowUserResult")
            };
            let row = &data[op]["responses"][0];
            if row["__typename"] == kind && row["username"] == user && row["result"] == true {
                return Ok(Status::Ready(follow));
            }
        } else {
            let row = &data["users"][0];
            if row["__typename"] == "NotFound" {
                return Ok(Status::Unavailable);
            }
            if row["__typename"] == "User"
                && row["uri"] == format!("spotify:user:{user}")
                && let Some(value) = row["following"].as_bool()
            {
                return Ok(Status::Ready(value));
            }
        }
        Err(failed())
    }
    pub async fn handle(
        reader: &Reader,
        account: &str,
        key: &Key,
        target: Option<bool>,
    ) -> Result<Status, ApiError> {
        match key {
            Key::Taste(uri) => crate::free_taste::handle(reader, account, uri, target).await,
            Key::Person(user) => {
                if !valid_person(user)
                    || user == account
                    || !allowed(&answer(reader.query(&attributes()).await)?)
                {
                    return Ok(Status::Unavailable);
                }
                following(
                    &answer(reader.query(&person(user, target)).await)?,
                    user,
                    target,
                )
            }
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn person_state_requires_the_right_account_and_social_access() {
            let v: Value =
                serde_json::from_str(include_str!("testdata/free/person-follow.json")).unwrap();
            assert!(allowed(&v["access"]));
            assert!(!allowed(&json!({})));
            assert_eq!(
                following(&v["following"], "person", None).unwrap(),
                Status::Ready(false)
            );
            assert!(following(&v["following"], "other", None).is_err());
            assert!(following(&json!({"data":{"users":[]}}), "person", None).is_err());
            assert_eq!(
                person("person", None)["variables"],
                json!({"uris":["spotify:user:person"]})
            );
            for follow in [false, true] {
                let q = person("person", Some(follow));
                assert_eq!(q["variables"], json!({"usernames":["person"]}));
                assert_eq!(
                    q["operationName"],
                    if follow {
                        "followUsers"
                    } else {
                        "unfollowUsers"
                    }
                );
            }
            let result = json!({"data":{"followUsers":{"responses":[{"__typename":"FollowUserResult","username":"person","result":true}]}}});
            assert_eq!(
                following(&result, "person", Some(true)).unwrap(),
                Status::Ready(true)
            );
            assert!(following(&result, "other", Some(true)).is_err());
        }
        #[test]
        fn a_late_read_cannot_undo_a_press_and_a_refusal_rolls_back() {
            let mut c = Controls::default();
            let key = Key::Person("person".into());
            assert!(!c.begin(&key, Some(true)));
            assert!(c.begin(&key, None));
            c.finish(key.clone(), None, Some(Status::Ready(false)));
            assert!(c.begin(&key, Some(true)));
            assert!(!c.begin(&key, Some(false)));
            c.finish(key.clone(), None, Some(Status::Ready(false)));
            assert_eq!(c.status(&key), Some(Status::Saving(true)));
            assert!(c.finish(key.clone(), Some(true), None));
            assert_eq!(c.status(&key), Some(Status::Ready(false)));
        }
    }
}
#[cfg(free_helper)]
pub use wire::handle;
#[cfg(free_helper)]
pub(crate) use wire::{allowed, attributes};
